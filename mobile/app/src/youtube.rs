use crate::catalog::Song;
use serde_json::{Value, json};
use sora_mobile_core::queue::Track;
use std::{
    collections::{HashMap, HashSet},
    io::{self, BufRead, BufReader, Read},
    sync::{LazyLock, Mutex},
    time::Duration,
};
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchScope {
    Music,
    Videos,
    Local,
}

impl SearchScope {
    pub fn from_ui(index: i32) -> Self {
        match index {
            1 => Self::Videos,
            2 => Self::Local,
            _ => Self::Music,
        }
    }

    fn origin(self) -> &'static str {
        if self == Self::Music {
            "https://music.youtube.com"
        } else {
            "https://www.youtube.com"
        }
    }

    pub fn label(self) -> &'static str {
        if self == Self::Music {
            "YouTube Music"
        } else {
            "YouTube"
        }
    }
}

pub fn is_external(track: &Track) -> bool {
    matches!(track.source.as_str(), "youtube-music-web" | "youtube-web")
}

pub fn open(song: &Song) -> io::Result<()> {
    #[cfg(target_os = "android")]
    if open_android(&song.track.id, &song.track.title).is_ok() {
        return Ok(());
    }
    #[cfg(target_os = "ios")]
    if open_ios(song.stream_url.as_str()).is_ok() {
        return Ok(());
    }
    webbrowser::open(song.stream_url.as_str())
}

#[cfg(target_os = "ios")]
#[link(name = "SafariServices", kind = "framework")]
unsafe extern "C" {}

#[cfg(target_os = "ios")]
fn open_ios(url: &str) -> io::Result<()> {
    use objc2::{
        MainThreadMarker, class, msg_send,
        rc::Retained,
        runtime::{AnyObject, Bool},
    };
    use objc2_foundation::{NSString, NSURL};

    let _main = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("Cần mở trình phát trên luồng chính"))?;
    let url = NSURL::URLWithString(&NSString::from_str(url))
        .ok_or_else(|| io::Error::other("Địa chỉ YouTube không hợp lệ"))?;
    // These UIKit and SafariServices selectors use the current application's key window.
    unsafe {
        let application: Retained<AnyObject> = msg_send![class!(UIApplication), sharedApplication];
        let window: Option<Retained<AnyObject>> = msg_send![&*application, keyWindow];
        let window = window.ok_or_else(|| io::Error::other("Không tìm thấy cửa sổ Sora"))?;
        let controller: Option<Retained<AnyObject>> = msg_send![&*window, rootViewController];
        let mut controller =
            controller.ok_or_else(|| io::Error::other("Không tìm thấy màn hình Sora"))?;
        while let Some(presented) = {
            let presented: Option<Retained<AnyObject>> =
                msg_send![&*controller, presentedViewController];
            presented
        } {
            controller = presented;
        }
        let safari = objc2::runtime::AnyClass::get(c"SFSafariViewController")
            .ok_or_else(|| io::Error::other("Thiết bị không hỗ trợ trình phát Safari"))?;
        let allocated: objc2::rc::Allocated<AnyObject> = msg_send![safari, alloc];
        let browser: Retained<AnyObject> = msg_send![allocated, initWithURL: &*url];
        let _: () = msg_send![&*controller, presentViewController: &*browser, animated: Bool::YES,
            completion: std::ptr::null::<core::ffi::c_void>()];
    }
    Ok(())
}

#[cfg(target_os = "android")]
fn open_android(id: &str, title: &str) -> jni::errors::Result<()> {
    use jni::objects::{JObject, JValue};

    let context = ndk_context::android_context();
    // android-activity supplies a process-owned JVM and a global Context reference.
    let vm = unsafe { jni::JavaVM::from_raw(context.vm().cast()) }?;
    let mut env = vm.attach_current_thread()?;
    let context = unsafe { JObject::from_raw(context.context().cast()) };
    let result = (|| {
        let intent = env.new_object("android/content/Intent", "()V", &[])?;
        let class = env.new_string("app.soravibe.mobile.YouTubeActivity")?;
        env.call_method(
            &intent,
            "setClassName",
            "(Landroid/content/Context;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&context), JValue::Object(&class)],
        )?;
        for (key, value) in [("videoId", id), ("title", title)] {
            let key = env.new_string(key)?;
            let value = env.new_string(value)?;
            env.call_method(
                &intent,
                "putExtra",
                "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&key), JValue::Object(&value)],
            )?;
        }
        if !env.is_instance_of(&context, "android/app/Activity")? {
            env.call_method(
                &intent,
                "addFlags",
                "(I)Landroid/content/Intent;",
                &[JValue::Int(0x10000000)],
            )?;
        }
        env.call_method(
            &context,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    })();
    if result.is_err() && env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    result
}

pub fn search(query: &str, scope: SearchScope) -> Result<Vec<Song>, Box<dyn std::error::Error>> {
    if scope == SearchScope::Local || query.trim().is_empty() {
        return Ok(Vec::new());
    }
    if let Some((id, scope)) = link_id(query) {
        return Ok(if music_category(&id) == Some(true) {
            vec![link_song(&id, scope)]
        } else {
            Vec::new()
        });
    }
    let origin = scope.origin();
    let music = scope == SearchScope::Music;
    let mut body = json!({
        "context": { "client": {
            "clientName": if music { "WEB_REMIX" } else { "WEB" },
            "clientVersion": if music { "1.20241126.01.00" } else { "2.20241126.01.00" },
            "hl": "vi", "gl": "VN"
        }, "user": {} },
        "query": query
    });
    if music {
        body["params"] = "EgWKAQIIAWoMEA4QChADEAQQCRAF".into();
    }
    let endpoint = format!("{origin}/youtubei/v1/search?prettyPrint=false");
    let data: Value = agent()
        .post(endpoint.as_str())
        .header("User-Agent", "Mozilla/5.0")
        .header("Origin", origin)
        .header("Referer", format!("{origin}/"))
        .send_json(&body)?
        .body_mut()
        .with_config()
        .limit(3 * 1024 * 1024)
        .read_json()?;
    let contents = data
        .get("contents")
        .ok_or_else(|| io::Error::other("Nguồn tìm kiếm trả dữ liệu chưa hỗ trợ"))?;
    let songs = parse_results(contents, scope);
    Ok(if scope == SearchScope::Videos {
        only_music_videos(songs)
    } else {
        songs
    })
}

pub fn is_watch_link(query: &str) -> bool {
    link_id(query).is_some()
}

fn only_music_videos(mut candidates: Vec<Song>) -> Vec<Song> {
    candidates.truncate(24);
    let keep = std::thread::scope(|scope| {
        let count = candidates.len();
        let candidates = &candidates;
        let checks = (0..count.min(8))
            .map(|worker| {
                scope.spawn(move || {
                    (worker..count)
                        .step_by(8)
                        .filter(|&index| music_category(&candidates[index].track.id) == Some(true))
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        checks
            .into_iter()
            .flat_map(|check| check.join().unwrap_or_default())
            .collect::<HashSet<_>>()
    });
    candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, song)| keep.contains(&index).then_some(song))
        .collect()
}

fn music_category(id: &str) -> Option<bool> {
    static CATEGORIES: LazyLock<Mutex<HashMap<String, bool>>> = LazyLock::new(Mutex::default);
    if let Some(value) = CATEGORIES.lock().ok()?.get(id).copied() {
        return Some(value);
    }
    let mut response = agent()
        .get(watch_url(id, SearchScope::Videos).as_str())
        .header("User-Agent", "Mozilla/5.0")
        .header("Accept-Language", "en-US,en;q=0.9")
        .call()
        .ok()?;
    let category = read_watch_category(BufReader::new(
        response.body_mut().as_reader().take(1200 * 1024),
    ))?;
    let mut cache = CATEGORIES.lock().ok()?;
    if cache.len() >= 512 {
        cache.clear();
    }
    cache.insert(id.to_owned(), category);
    Some(category)
}

fn read_watch_category(mut page: impl BufRead) -> Option<bool> {
    // Check the watch page's own genre, separate from titles and related-video metadata.
    const GENRE: &[u8] = b"<meta itemprop=\"genre\" content=\"";
    let mut tag = Vec::new();
    loop {
        tag.clear();
        if page.read_until(b'>', &mut tag).ok()? == 0 {
            return None;
        }
        if let Some(start) = tag.windows(GENRE.len()).position(|bytes| bytes == GENRE) {
            let value = &tag[start + GENRE.len()..];
            let end = value.iter().position(|&byte| byte == b'"')?;
            return Some(value[..end].eq_ignore_ascii_case(b"Music"));
        }
        if tag.ends_with(b"</head>") {
            return None;
        }
    }
}

fn agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(10)))
            .max_redirects(0)
            .build()
            .into()
    });
    &AGENT
}

fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn link_id(input: &str) -> Option<(String, SearchScope)> {
    let url = Url::parse(input.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    let scope = match host {
        "music.youtube.com" => SearchScope::Music,
        "www.youtube.com" | "youtube.com" | "m.youtube.com" | "youtu.be" => SearchScope::Videos,
        _ => return None,
    };
    let id = if host == "youtu.be" {
        url.path_segments()?.next()?.to_owned()
    } else if let Some(id) = url.path().strip_prefix("/shorts/") {
        id.to_owned()
    } else if url.path() == "/watch" {
        url.query_pairs()
            .find(|(name, _)| name == "v")?
            .1
            .into_owned()
    } else {
        return None;
    };
    valid_id(&id).then_some((id, scope))
}

fn link_song(id: &str, scope: SearchScope) -> Song {
    let mut url = Url::parse("https://www.youtube.com/oembed?format=json").expect("static URL");
    url.query_pairs_mut()
        .append_pair("url", watch_url(id, SearchScope::Videos).as_str());
    let data = agent()
        .get(url.as_str())
        .call()
        .ok()
        .and_then(|mut response| {
            response
                .body_mut()
                .with_config()
                .limit(64 * 1024)
                .read_json::<Value>()
                .ok()
        });
    let title = data
        .as_ref()
        .and_then(|data| data["title"].as_str())
        .unwrap_or("Video YouTube");
    let artist = data
        .as_ref()
        .and_then(|data| data["author_name"].as_str())
        .unwrap_or(scope.label());
    external_song(id, title, artist, 0, "", scope)
}

fn watch_url(id: &str, scope: SearchScope) -> Url {
    let mut url = Url::parse(scope.origin()).expect("static YouTube origin");
    url.set_path("/watch");
    url.query_pairs_mut().append_pair("v", id);
    url
}

fn external_song(
    id: &str,
    title: &str,
    artist: &str,
    duration: u32,
    thumbnail: &str,
    scope: SearchScope,
) -> Song {
    Song {
        track: Track {
            id: id.to_owned(),
            title: title.to_owned(),
            artist: artist.to_owned(),
            album: String::new(),
            duration,
            thumbnail: if thumbnail.starts_with("https://") {
                thumbnail.to_owned()
            } else {
                format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")
            },
            source: if scope == SearchScope::Music {
                "youtube-music-web"
            } else {
                "youtube-web"
            }
            .into(),
            path: None,
            lyrics: None,
        },
        stream_url: watch_url(id, scope),
        download_url: None,
        format: None,
    }
}

fn parse_results(contents: &Value, scope: SearchScope) -> Vec<Song> {
    let mut songs = Vec::new();
    let mut seen = HashSet::new();
    let renderer = if scope == SearchScope::Music {
        "musicResponsiveListItemRenderer"
    } else {
        "videoRenderer"
    };
    collect_results(contents, renderer, scope, &mut seen, &mut songs);
    songs
}

fn collect_results(
    value: &Value,
    renderer: &str,
    scope: SearchScope,
    seen: &mut HashSet<String>,
    songs: &mut Vec<Song>,
) {
    if songs.len() >= 30 {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                collect_results(item, renderer, scope, seen, songs);
            }
        }
        Value::Object(object) => {
            if let Some(item) = object.get(renderer) {
                let song = if scope == SearchScope::Music {
                    music_result(item)
                } else {
                    video_result(item)
                };
                if let Some(song) = song.filter(|song| seen.insert(song.track.id.clone())) {
                    songs.push(song);
                }
            } else {
                for item in object.values() {
                    collect_results(item, renderer, scope, seen, songs);
                }
            }
        }
        _ => {}
    }
}

fn text(value: &Value) -> String {
    if let Some(text) = value["simpleText"].as_str() {
        return text.to_owned();
    }
    value["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|run| run["text"].as_str())
        .collect()
}

fn duration(value: &str) -> Option<u32> {
    if !value.contains(':') {
        return None;
    }
    value.trim().split(':').try_fold(0_u32, |acc, val| {
        acc.checked_mul(60)?.checked_add(val.parse().ok()?)
    })
}

fn video_result(item: &Value) -> Option<Song> {
    let id = item["videoId"].as_str().filter(|id| valid_id(id))?;
    let title = text(&item["title"]);
    if title.is_empty() {
        return None;
    }
    let artist = text(&item["ownerText"]);
    let duration = duration(&text(&item["lengthText"])).unwrap_or(0);
    let thumbnail = item["thumbnail"]["thumbnails"][0]["url"]
        .as_str()
        .unwrap_or("");
    Some(external_song(
        id,
        &title,
        &artist,
        duration,
        thumbnail,
        SearchScope::Videos,
    ))
}

fn music_result(item: &Value) -> Option<Song> {
    let id = item["playlistItemData"]["videoId"]
        .as_str()
        .filter(|id| valid_id(id))?;
    let columns = &item["flexColumns"];
    let title = text(&columns[0]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
    if title.is_empty() {
        return None;
    }
    let metadata =
        columns[1]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array();
    let (mut artists, mut album, mut seconds) = (Vec::new(), "", 0);
    let mut fallback = "";
    for run in metadata.into_iter().flatten() {
        let label = run["text"].as_str().unwrap_or("").trim();
        let page_type = run.pointer("/navigationEndpoint/browseEndpoint/browseEndpointContextSupportedConfigs/browseEndpointContextMusicConfig/pageType").and_then(Value::as_str);
        match page_type {
            Some("MUSIC_PAGE_TYPE_ARTIST") => artists.push(label),
            Some("MUSIC_PAGE_TYPE_ALBUM") => album = label,
            _ => {
                if let Some(value) = duration(label) {
                    seconds = value;
                } else if fallback.is_empty() && !label.is_empty() && label != "•" {
                    fallback = label;
                }
            }
        }
    }
    if artists.is_empty() {
        artists.push(fallback);
    }
    let thumbnail = item
        .pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails/0/url")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut song = external_song(
        id,
        &title,
        &artists.join(", "),
        seconds,
        thumbnail,
        SearchScope::Music,
    );
    song.track.album = album.to_owned();
    Some(song)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_video_and_music_rows_and_ignores_missing_ids() {
        let videos = json!([{ "videoRenderer": { "videoId": "BpPEoZW5IiY", "title": {"runs":[{"text":"Learn Rust"}]}, "lengthText":{"simpleText":"13:59:10"} } }, { "videoRenderer": {"title":{"simpleText":"No ID"}} }]);
        let songs = parse_results(&videos, SearchScope::Videos);
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].track.duration, 50350);
        assert_eq!(songs[0].stream_url.host_str(), Some("www.youtube.com"));
        let music = json!([{ "musicResponsiveListItemRenderer": {
            "playlistItemData":{"videoId":"Ei8UnOPJX7w"},
            "flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Hello"}]}}},{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Adele"},{"text":"4:56"}]}}}]
        } }]);
        let songs = parse_results(&music, SearchScope::Music);
        assert_eq!(songs[0].track.artist, "Adele");
        assert_eq!(songs[0].track.duration, 296);
        assert_eq!(songs[0].stream_url.host_str(), Some("music.youtube.com"));
    }

    #[test]
    fn recognises_watch_and_short_links_only_on_youtube() {
        assert_eq!(
            link_id("https://music.youtube.com/watch?v=Ei8UnOPJX7w"),
            Some(("Ei8UnOPJX7w".into(), SearchScope::Music))
        );
        assert_eq!(
            link_id("https://youtu.be/BpPEoZW5IiY"),
            Some(("BpPEoZW5IiY".into(), SearchScope::Videos))
        );
        assert!(link_id("https://youtube.com.example.net/watch?v=Ei8UnOPJX7w").is_none());
    }

    #[test]
    fn only_accepts_explicit_music_genre_in_watch_metadata() {
        assert_eq!(
            read_watch_category(&b"<head><meta itemprop=\"genre\" content=\"Music\"></head>"[..]),
            Some(true)
        );
        assert_eq!(read_watch_category(&b"<head><title>Music tutorial</title><meta itemprop=\"genre\" content=\"Education\"></head>"[..]), Some(false));
        assert_eq!(
            read_watch_category(
                &b"<head></head><body><meta itemprop=\"genre\" content=\"Music\">"[..]
            ),
            None
        );
    }
}
