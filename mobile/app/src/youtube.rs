use crate::catalog::Song;
use crate::desktop::{Collection, LibraryKind};
use serde_json::{Value, json};
use sora_mobile_core::queue::Track;
use std::{
    collections::HashSet,
    io::{self, BufRead, BufReader, Read},
    sync::LazyLock,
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

#[allow(dead_code)]
pub fn is_external(_track: &Track) -> bool {
    false
}

pub fn upgrade_thumb_url(url: &str, size: u32) -> String {
    if url.is_empty() {
        return String::new();
    }
    if url.contains("i.ytimg.com/vi/") {
        return url.split('?').next().unwrap_or(url).to_owned();
    }
    if url.contains("googleusercontent.com") || url.contains("ggpht.com") {
        if let Some(pos) = url.rfind("=w") {
            let suffix = &url[pos + 2..];
            if suffix.contains("-h") {
                return format!("{}=w{size}-h{size}-l90-rj", &url[..pos]);
            }
        }
        if let Some(pos) = url.rfind("=s") {
            let digits = url[pos + 2..].chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 {
                return format!("{}=w{size}-h{size}-l90-rj", &url[..pos]);
            }
        }
    }
    url.to_owned()
}

fn web_remix_context() -> Value {
    json!({
        "client": {
            "clientName": "WEB_REMIX",
            "clientVersion": "1.20241126.01.00",
            "hl": "vi",
            "gl": "VN"
        },
        "user": {}
    })
}

fn post_music(endpoint: &str, body: &Value) -> Result<Value, Box<dyn std::error::Error>> {
    let origin = "https://music.youtube.com";
    let url = format!("{origin}/youtubei/v1/{endpoint}?prettyPrint=false");
    let mut req = agent()
        .post(url.as_str())
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .header("Origin", origin)
        .header("Referer", format!("{origin}/"))
        .header("X-YouTube-Client-Name", "67")
        .header("X-YouTube-Client-Version", "1.20241126.01.00");
    if let Some((cookie, auth)) = crate::ytm_auth::auth_headers() {
        req = req
            .header("Cookie", &cookie)
            .header("Authorization", &auth)
            .header("X-Goog-AuthUser", "0")
            .header("X-Origin", origin);
    }
    let data: Value = req
        .send_json(body)?
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_json()?;
    Ok(data)
}

pub fn fetch_account_info() -> Result<(String, String), String> {
    if !crate::ytm_auth::is_authenticated() {
        return Err("Chưa có phiên đăng nhập YouTube Music".into());
    }
    let body = json!({ "context": web_remix_context() });
    let data = post_music("account/account_menu", &body)
        .map_err(|err| format!("Không kiểm tra được tài khoản Google: {err}"))?;
    let mut found = (String::new(), String::new());
    find_active_account(&data, &mut found);
    if found.0.is_empty() {
        if data.pointer("/actions/0/openPopupAction").is_none()
            && data.get("responseContext").is_none()
        {
            return Err("Phiên Google đã hết hạn hoặc không hợp lệ".into());
        }
        return Ok(("Tài khoản YouTube Music".into(), String::new()));
    }
    Ok(found)
}

fn find_active_account(value: &Value, out: &mut (String, String)) {
    if !out.0.is_empty() {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                find_active_account(item, out);
            }
        }
        Value::Object(map) => {
            if let Some(hdr) = map.get("activeAccountHeaderRenderer") {
                let name = text(&hdr["accountName"]);
                let handle = text(&hdr["channelHandle"]);
                let email = text(&hdr["email"]);
                if !name.is_empty() {
                    out.0 = name;
                    out.1 = if !handle.is_empty() { handle } else { email };
                    return;
                }
            }
            for child in map.values() {
                find_active_account(child, out);
            }
        }
        _ => {}
    }
}

pub fn fetch_liked_songs() -> Result<Vec<Song>, Box<dyn std::error::Error>> {
    let body = json!({
        "context": web_remix_context(),
        "browseId": "FEmusic_liked_videos"
    });
    let data = post_music("browse", &body)?;
    let mut songs = Vec::new();
    let mut seen = HashSet::new();
    collect_browse_tracks(&data, "", "", &mut seen, &mut songs);
    Ok(songs)
}

pub fn fetch_library_collections(
    kind: LibraryKind,
) -> Result<Vec<Collection>, Box<dyn std::error::Error>> {
    let browse_id = match kind {
        LibraryKind::Playlists => "FEmusic_liked_playlists",
        LibraryKind::Albums => "FEmusic_liked_albums",
        LibraryKind::Artists => "FEmusic_library_corpus_track_artists",
        LibraryKind::Liked => return Ok(Vec::new()),
    };
    let body = json!({
        "context": web_remix_context(),
        "browseId": browse_id
    });
    let data = post_music("browse", &body)?;
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    collect_library_collections(&data, kind, &mut seen, &mut items);
    Ok(items)
}

pub fn rate_track(video_id: &str, like: bool) -> Result<(), Box<dyn std::error::Error>> {
    if !valid_id(video_id) {
        return Err(io::Error::other("ID bài hát không hợp lệ").into());
    }
    let endpoint = if like { "like/like" } else { "like/removelike" };
    let body = json!({
        "context": web_remix_context(),
        "target": { "videoId": video_id }
    });
    post_music(endpoint, &body)?;
    Ok(())
}

pub fn search(
    query: &str,
    scope: SearchScope,
    cancelled: &(impl Fn() -> bool + Sync),
    _preview: impl FnOnce(Vec<Song>),
) -> Result<Vec<Song>, Box<dyn std::error::Error>> {
    if cancelled() || scope == SearchScope::Local || query.trim().is_empty() {
        return Ok(Vec::new());
    }
    if let Some((id, link_scope)) = link_id(query) {
        return Ok(if music_category(&id) == Some(true) {
            vec![link_song(&id, link_scope)]
        } else {
            Vec::new()
        });
    }
    let body = json!({
        "context": web_remix_context(),
        "query": query,
        "params": if scope == SearchScope::Music {
            "EgWKAQIIAWoMEA4QChADEAQQCRAF"
        } else {
            // Music Videos filter on YouTube Music: fast (<350ms), zero non-music spam!
            "EgWKAQIQAWoMEA4QChADEAQQCRAF"
        }
    });
    let data = post_music("search", &body)?;
    if cancelled() {
        return Ok(Vec::new());
    }
    let contents = data
        .get("contents")
        .ok_or_else(|| io::Error::other("Nguồn tìm kiếm trả dữ liệu chưa hỗ trợ"))?;
    Ok(parse_results(contents, scope))
}

pub fn search_collections(
    query: &str,
    kind: LibraryKind,
) -> Result<Vec<Collection>, Box<dyn std::error::Error>> {
    let params = match kind {
        LibraryKind::Albums => "EgWKAQIYAWoMEA4QChADEAQQCRAF",
        LibraryKind::Artists => "EgWKAQIgAWoMEA4QChADEAQQCRAF",
        LibraryKind::Playlists => "EgWKAQIoAWoMEA4QChADEAQQCRAF",
        LibraryKind::Liked => return Ok(Vec::new()),
    };
    let body = json!({
        "context": web_remix_context(),
        "query": query,
        "params": params
    });
    let data = post_music("search", &body)?;
    let contents = data
        .get("contents")
        .ok_or_else(|| io::Error::other("Không đọc được danh sách bộ sưu tập"))?;
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    collect_collections(contents, kind, &mut seen, &mut items);
    Ok(items)
}

#[derive(Default)]
pub struct HomeFeed {
    pub quick_picks: Vec<Song>,
    pub featured: Vec<Collection>,
}

pub fn home_feed() -> Result<HomeFeed, Box<dyn std::error::Error>> {
    let mut feed = HomeFeed::default();
    let mut seen_songs = HashSet::new();
    let mut seen_cols = HashSet::new();
    for browse_id in ["FEmusic_home", "FEmusic_explore"] {
        let body = json!({
            "context": web_remix_context(),
            "browseId": browse_id
        });
        if let Ok(data) = post_music("browse", &body)
            && let Some(contents) = data.get("contents")
        {
            collect_home(
                contents,
                &mut seen_songs,
                &mut seen_cols,
                &mut feed.quick_picks,
                &mut feed.featured,
            );
        }
        if feed.quick_picks.len() >= 10 && !feed.featured.is_empty() {
            break;
        }
    }
    Ok(feed)
}

pub struct CollectionDetail {
    pub title: String,
    pub subtitle: String,
    pub songs: Vec<Song>,
}

pub fn browse_collection(
    kind: LibraryKind,
    id: &str,
) -> Result<CollectionDetail, Box<dyn std::error::Error>> {
    let browse_id = match kind {
        LibraryKind::Playlists if !id.starts_with("VL") && !id.starts_with("MPRE") && !id.starts_with("UC") => {
            format!("VL{id}")
        }
        _ => id.to_owned(),
    };
    let body = json!({
        "context": web_remix_context(),
        "browseId": browse_id
    });
    let data = post_music("browse", &body)?;
    let (title, subtitle, cover) = extract_header_meta(&data);
    let mut songs = Vec::new();
    let mut seen = HashSet::new();
    collect_browse_tracks(&data, &title, &cover, &mut seen, &mut songs);
    let final_title = if title.is_empty() {
        kind.title().to_owned()
    } else {
        title
    };
    let final_subtitle = if subtitle.is_empty() && !songs.is_empty() {
        format!("{} bài hát", songs.len())
    } else {
        subtitle
    };
    Ok(CollectionDetail {
        title: final_title,
        subtitle: final_subtitle,
        songs,
    })
}

pub fn radio_next(video_id: &str, limit: usize) -> Result<Vec<Track>, Box<dyn std::error::Error>> {
    if !valid_id(video_id) {
        return Ok(Vec::new());
    }
    let body = json!({
        "context": web_remix_context(),
        "videoId": video_id,
        "playlistId": format!("RDAMVM{video_id}"),
        "isAudioOnly": true
    });
    let data = post_music("next", &body)?;
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(video_id.to_owned());
    collect_radio_tracks(&data, limit, &mut seen, &mut tracks);
    Ok(tracks)
}

pub fn find_playable_alternates(
    video_id: &str,
    title: &str,
    artist: &str,
    duration: u32,
    bad_ids: &HashSet<String>,
    limit: usize,
) -> Vec<Track> {
    let seed_key = sora_mobile_core::mood_flow::normalize_radio_title_key(title);
    if seed_key.is_empty() {
        return Vec::new();
    }
    let primary_art = artist
        .split([',', '&', '×', '/'])
        .next()
        .unwrap_or("")
        .trim();
    let query = if primary_art.is_empty() {
        title.trim().to_owned()
    } else {
        format!("{} {}", title.trim(), primary_art)
    };
    let never_cancel = || false;
    let Ok(songs) = search(&query, SearchScope::Music, &never_cancel, |_| {}) else {
        return Vec::new();
    };
    let seed_tokens: HashSet<&str> = seed_key.split_whitespace().collect();
    let art_tokens: HashSet<String> = primary_art
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 2)
        .map(str::to_owned)
        .collect();

    let mut scored: Vec<(i32, Track)> = Vec::new();
    for song in songs {
        let tr = song.track;
        if tr.id == video_id || bad_ids.contains(&tr.id) || !valid_id(&tr.id) {
            continue;
        }
        if sora_mobile_core::mood_flow::is_junk_radio_track(&tr, title, duration) {
            continue;
        }
        let cand_key = sora_mobile_core::mood_flow::normalize_radio_title_key(&tr.title);
        if cand_key.is_empty() {
            continue;
        }
        let cand_tokens: HashSet<&str> = cand_key.split_whitespace().collect();
        let inter = seed_tokens.intersection(&cand_tokens).count();
        let min_len = seed_tokens.len().min(cand_tokens.len()).max(1);
        if inter * 100 / min_len < 72 {
            continue;
        }
        let mut score = 10i32;
        if !art_tokens.is_empty() {
            let ca = tr.artist.to_lowercase();
            let hits = art_tokens.iter().filter(|a| ca.contains(a.as_str())).count();
            if hits > 0 {
                score += (hits as i32 * 4).min(8);
            } else {
                score -= 5;
            }
        }
        if duration > 0 && tr.duration > 0 {
            let diff = duration.abs_diff(tr.duration);
            if diff <= 5 {
                score += 8;
            } else if diff <= 12 {
                score += 4;
            } else if diff > 25 {
                continue;
            }
        }
        if score >= 12 {
            scored.push((score, tr));
        }
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().take(limit).map(|(_, t)| t).collect()
}

pub fn personalized_home_feed(seed_ids: &[String], target_songs: usize) -> Vec<Song> {
    let mut seeds = Vec::new();
    let mut seen_seeds = HashSet::new();
    for raw in seed_ids {
        let id = raw.trim();
        if valid_id(id) && seen_seeds.insert(id.to_owned()) {
            seeds.push(id.to_owned());
            if seeds.len() >= 3 {
                break;
            }
        }
    }
    if seeds.is_empty() || target_songs == 0 {
        return Vec::new();
    }
    let mut buckets: Vec<Vec<Track>> = Vec::new();
    for seed in seeds {
        if let Ok(tracks) = radio_next(&seed, 10)
            && !tracks.is_empty()
        {
            buckets.push(tracks);
        }
    }
    let mut out = Vec::new();
    let mut seen = seen_seeds;
    let max_len = buckets.iter().map(Vec::len).max().unwrap_or(0);
    for idx in 0..max_len {
        for bucket in &buckets {
            if out.len() >= target_songs {
                return out;
            }
            if let Some(track) = bucket.get(idx)
                && valid_id(&track.id)
                && seen.insert(track.id.clone())
            {
                out.push(external_song(
                    &track.id,
                    &track.title,
                    &track.artist,
                    track.duration,
                    &track.thumbnail,
                    SearchScope::Music,
                ));
            }
        }
    }
    out
}

pub fn is_watch_link(query: &str) -> bool {
    link_id(query).is_some()
}

fn music_category(id: &str) -> Option<bool> {
    let mut response = agent()
        .get(watch_url(id, SearchScope::Videos).as_str())
        .header("User-Agent", "Mozilla/5.0")
        .header("Accept-Language", "en-US,en;q=0.9")
        .call()
        .ok()?;
    read_watch_category(BufReader::new(
        response.body_mut().as_reader().take(1200 * 1024),
    ))
}

fn read_watch_category(mut page: impl BufRead) -> Option<bool> {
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

pub fn valid_id(id: &str) -> bool {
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
    let watch = watch_url(id, scope);
    let thumb = if thumbnail.starts_with("https://") {
        upgrade_thumb_url(thumbnail, 544)
    } else {
        format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")
    };
    Song {
        track: Track {
            id: id.to_owned(),
            title: title.to_owned(),
            artist: artist.to_owned(),
            album: String::new(),
            duration,
            thumbnail: thumb,
            source: "ytm-direct".into(),
            path: None,
            lyrics: None,
        },
        download_url: Some(watch.clone()),
        stream_url: watch,
        format: None,
    }
}

fn parse_results(contents: &Value, scope: SearchScope) -> Vec<Song> {
    let mut songs = Vec::new();
    let mut seen = HashSet::new();
    if scope == SearchScope::Videos {
        collect_results(contents, "musicResponsiveListItemRenderer", scope, &mut seen, &mut songs);
        if songs.is_empty() {
            collect_results(contents, "videoRenderer", scope, &mut seen, &mut songs);
        }
    } else {
        collect_results(contents, "musicResponsiveListItemRenderer", scope, &mut seen, &mut songs);
    }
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
                let song = if renderer == "videoRenderer" {
                    video_result(item)
                } else {
                    music_result_with_fallback(item, "", "", scope)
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

fn collect_collections(
    value: &Value,
    kind: LibraryKind,
    seen: &mut HashSet<String>,
    out: &mut Vec<Collection>,
) {
    if out.len() >= 25 {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                collect_collections(item, kind, seen, out);
            }
        }
        Value::Object(object) => {
            if let Some(item) = object.get("musicResponsiveListItemRenderer") {
                if let Some(col) = collection_from_responsive(item, kind)
                    && seen.insert(col.id.clone())
                {
                    out.push(col);
                }
            } else {
                for child in object.values() {
                    collect_collections(child, kind, seen, out);
                }
            }
        }
        _ => {}
    }
}

fn collect_library_collections(
    value: &Value,
    kind: LibraryKind,
    seen: &mut HashSet<String>,
    out: &mut Vec<Collection>,
) {
    if out.len() >= 50 {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                collect_library_collections(item, kind, seen, out);
            }
        }
        Value::Object(object) => {
            if let Some(item) = object.get("musicTwoRowItemRenderer") {
                if let Some(col) = collection_from_two_row(item, kind)
                    && seen.insert(col.id.clone())
                {
                    out.push(col);
                }
            } else if let Some(item) = object.get("musicResponsiveListItemRenderer") {
                if let Some(col) = collection_from_responsive(item, kind)
                    && seen.insert(col.id.clone())
                {
                    out.push(col);
                }
            } else {
                for child in object.values() {
                    collect_library_collections(child, kind, seen, out);
                }
            }
        }
        _ => {}
    }
}

fn collection_from_two_row(item: &Value, kind: LibraryKind) -> Option<Collection> {
    let raw_id = item
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)?;
    let id = raw_id.strip_prefix("VL").unwrap_or(raw_id);
    if id.is_empty() || id.len() > 160 || matches!(id, "LM" | "SE") {
        return None;
    }
    let matches_kind = match kind {
        LibraryKind::Albums => id.starts_with("MPRE") || id.starts_with("OLAK"),
        LibraryKind::Artists => id.starts_with("UC") || id.starts_with("MPLA"),
        LibraryKind::Playlists => {
            id.starts_with("PL") || id.starts_with("RD") || raw_id.starts_with("VL")
        }
        LibraryKind::Liked => false,
    };
    if !matches_kind {
        return None;
    }
    let title = text(&item["title"]);
    if title.is_empty() {
        return None;
    }
    let subtitle = text(&item["subtitle"]);
    let thumb = best_thumbnail(
        item.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails"),
    );
    Some(Collection {
        id: id.to_owned(),
        title,
        subtitle,
        thumbnail: upgrade_thumb_url(&thumb, 544),
    })
}

fn collection_from_responsive(item: &Value, kind: LibraryKind) -> Option<Collection> {
    let raw_id = item
        .pointer("/navigationEndpoint/browseEndpoint/browseId")
        .and_then(Value::as_str)
        .or_else(|| {
            item.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchPlaylistEndpoint/playlistId")
                .and_then(Value::as_str)
        })?;
    let id = raw_id.strip_prefix("VL").unwrap_or(raw_id);
    if id.is_empty() || id.len() > 160 || matches!(id, "LM" | "SE") {
        return None;
    }
    let matches_kind = match kind {
        LibraryKind::Albums => id.starts_with("MPRE") || id.starts_with("OLAK"),
        LibraryKind::Artists => id.starts_with("UC") || id.starts_with("MPLA"),
        LibraryKind::Playlists => id.starts_with("PL") || id.starts_with("RD") || raw_id.starts_with("VL"),
        LibraryKind::Liked => false,
    };
    if !matches_kind {
        return None;
    }
    let columns = &item["flexColumns"];
    let title = text(&columns[0]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
    if title.is_empty() {
        return None;
    }
    let subtitle = text(&columns[1]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
    let thumb = best_thumbnail(item.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails"));
    Some(Collection {
        id: id.to_owned(),
        title,
        subtitle,
        thumbnail: upgrade_thumb_url(&thumb, 544),
    })
}

fn collect_home(
    value: &Value,
    seen_songs: &mut HashSet<String>,
    seen_cols: &mut HashSet<String>,
    songs: &mut Vec<Song>,
    cols: &mut Vec<Collection>,
) {
    if songs.len() >= 24 && cols.len() >= 12 {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                collect_home(item, seen_songs, seen_cols, songs, cols);
            }
        }
        Value::Object(object) => {
            if let Some(item) = object.get("musicResponsiveListItemRenderer") {
                if songs.len() < 24
                    && let Some(song) = music_result_with_fallback(item, "", "", SearchScope::Music)
                    && seen_songs.insert(song.track.id.clone())
                {
                    songs.push(song);
                }
            } else if let Some(item) = object.get("musicTwoRowItemRenderer") {
                if let Some(vid) = item
                    .pointer("/navigationEndpoint/watchEndpoint/videoId")
                    .and_then(Value::as_str)
                    .filter(|id| valid_id(id))
                {
                    if songs.len() < 24 && seen_songs.insert(vid.to_owned()) {
                        let title = text(&item["title"]);
                        let subtitle = text(&item["subtitle"]);
                        let artist = subtitle
                            .split('•')
                            .next_back()
                            .unwrap_or(&subtitle)
                            .trim()
                            .to_owned();
                        let thumb = best_thumbnail(
                            item.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails"),
                        );
                        if !title.is_empty() {
                            songs.push(external_song(vid, &title, &artist, 0, &thumb, SearchScope::Music));
                        }
                    }
                } else if cols.len() < 12
                    && let Some(raw_id) = item
                        .pointer("/navigationEndpoint/browseEndpoint/browseId")
                        .and_then(Value::as_str)
                {
                    let id = raw_id.strip_prefix("VL").unwrap_or(raw_id);
                    if !id.is_empty()
                        && (id.starts_with("MPRE") || id.starts_with("PL") || id.starts_with("RD") || raw_id.starts_with("VL"))
                        && seen_cols.insert(id.to_owned())
                    {
                        let title = text(&item["title"]);
                        let raw_sub = text(&item["subtitle"]);
                        let mut parts = Vec::new();
                        for part in raw_sub.split('•').map(str::trim).filter(|p| !p.is_empty()) {
                            if !parts.iter().any(|existing: &&str| *existing == part) {
                                parts.push(part);
                            }
                        }
                        let subtitle = parts.join(" • ");
                        let thumb = best_thumbnail(
                            item.pointer("/thumbnailRenderer/musicThumbnailRenderer/thumbnail/thumbnails"),
                        );
                        if !title.is_empty() {
                            cols.push(Collection {
                                id: id.to_owned(),
                                title,
                                subtitle,
                                thumbnail: upgrade_thumb_url(&thumb, 544),
                            });
                        }
                    }
                }
            } else {
                for child in object.values() {
                    collect_home(child, seen_songs, seen_cols, songs, cols);
                }
            }
        }
        _ => {}
    }
}

fn extract_header_meta(data: &Value) -> (String, String, String) {
    for ptr in [
        "/header/musicResponsiveHeaderRenderer",
        "/header/musicDetailHeaderRenderer",
        "/header/musicImmersiveHeaderRenderer",
        "/header/musicVisualHeaderRenderer",
    ] {
        if let Some(hdr) = data.pointer(ptr).filter(|v| v.is_object()) {
            let title = text(&hdr["title"]);
            let subtitle = text(&hdr["subtitle"]);
            let thumb = best_thumbnail(
                hdr.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                    .or_else(|| hdr.pointer("/thumbnail/croppedSquareThumbnailRenderer/thumbnail/thumbnails"))
                    .or_else(|| hdr.pointer("/foregroundThumbnail/musicThumbnailRenderer/thumbnail/thumbnails")),
            );
            return (title, subtitle, upgrade_thumb_url(&thumb, 544));
        }
    }
    let mut found = (String::new(), String::new(), String::new());
    find_header_meta(data, &mut found);
    found
}

fn find_header_meta(value: &Value, out: &mut (String, String, String)) {
    if !out.0.is_empty() {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                find_header_meta(item, out);
            }
        }
        Value::Object(map) => {
            for key in ["musicResponsiveHeaderRenderer", "musicDetailHeaderRenderer", "musicImmersiveHeaderRenderer"] {
                if let Some(hdr) = map.get(key) {
                    let title = text(&hdr["title"]);
                    let subtitle = text(&hdr["subtitle"]);
                    let thumb = best_thumbnail(
                        hdr.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails")
                            .or_else(|| hdr.pointer("/thumbnail/croppedSquareThumbnailRenderer/thumbnail/thumbnails")),
                    );
                    if !title.is_empty() {
                        *out = (title, subtitle, upgrade_thumb_url(&thumb, 544));
                        return;
                    }
                }
            }
            for v in map.values() {
                find_header_meta(v, out);
            }
        }
        _ => {}
    }
}

fn collect_browse_tracks(
    value: &Value,
    fallback_album: &str,
    fallback_thumb: &str,
    seen: &mut HashSet<String>,
    songs: &mut Vec<Song>,
) {
    if songs.len() >= 100 {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                collect_browse_tracks(item, fallback_album, fallback_thumb, seen, songs);
            }
        }
        Value::Object(object) => {
            if let Some(item) = object.get("musicResponsiveListItemRenderer") {
                if let Some(song) =
                    music_result_with_fallback(item, fallback_album, fallback_thumb, SearchScope::Music)
                    && seen.insert(song.track.id.clone())
                {
                    songs.push(song);
                }
            } else {
                for child in object.values() {
                    collect_browse_tracks(child, fallback_album, fallback_thumb, seen, songs);
                }
            }
        }
        _ => {}
    }
}

fn collect_radio_tracks(
    value: &Value,
    limit: usize,
    seen: &mut HashSet<String>,
    tracks: &mut Vec<Track>,
) {
    if tracks.len() >= limit {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                collect_radio_tracks(item, limit, seen, tracks);
            }
        }
        Value::Object(object) => {
            if let Some(item) = object.get("playlistPanelVideoRenderer") {
                if let Some(id) = item["videoId"].as_str().filter(|id| valid_id(id))
                    && seen.insert(id.to_owned())
                {
                    let title = text(&item["title"]);
                    let artist = text(&item["longBylineText"]);
                    let artist = artist.split('•').next().unwrap_or(&artist).trim();
                    let dur = duration(&text(&item["lengthText"])).unwrap_or(0);
                    let thumb = best_thumbnail(item.pointer("/thumbnail/thumbnails"));
                    if !title.is_empty() {
                        tracks.push(external_song(id, &title, artist, dur, &thumb, SearchScope::Music).track);
                    }
                }
            } else {
                for child in object.values() {
                    collect_radio_tracks(child, limit, seen, tracks);
                }
            }
        }
        _ => {}
    }
}

fn best_thumbnail(arr: Option<&Value>) -> String {
    arr.and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .max_by_key(|t| t["width"].as_u64().unwrap_or(0))
                .and_then(|t| t["url"].as_str())
        })
        .unwrap_or("")
        .to_owned()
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
    let thumbnail = best_thumbnail(item.pointer("/thumbnail/thumbnails"));
    Some(external_song(
        id,
        &title,
        &artist,
        duration,
        &thumbnail,
        SearchScope::Videos,
    ))
}

fn music_result_with_fallback(
    item: &Value,
    fallback_album: &str,
    fallback_thumb: &str,
    scope: SearchScope,
) -> Option<Song> {
    let id = item["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| item.pointer("/overlay/musicItemThumbnailOverlayRenderer/content/musicPlayButtonRenderer/playNavigationEndpoint/watchEndpoint/videoId").and_then(Value::as_str))
        .filter(|id| valid_id(id))?;
    let columns = &item["flexColumns"];
    let title = text(&columns[0]["musicResponsiveListItemFlexColumnRenderer"]["text"]);
    if title.is_empty() {
        return None;
    }
    let metadata =
        columns[1]["musicResponsiveListItemFlexColumnRenderer"]["text"]["runs"].as_array();
    let (mut artists, mut album, mut seconds) = (Vec::new(), fallback_album, 0);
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
    if seconds == 0
        && let Some(fixed) = item.pointer("/fixedColumns/0/musicResponsiveListItemFixedColumnRenderer/text")
        && let Some(value) = duration(&text(fixed))
    {
        seconds = value;
    }
    if artists.is_empty() && !fallback.is_empty() {
        artists.push(fallback);
    }
    let mut thumbnail = best_thumbnail(item.pointer("/thumbnail/musicThumbnailRenderer/thumbnail/thumbnails"));
    if thumbnail.is_empty() {
        thumbnail = fallback_thumb.to_owned();
    }
    let mut song = external_song(
        id,
        &title,
        &artists.join(", "),
        seconds,
        &thumbnail,
        scope,
    );
    song.track.album = album.to_owned();
    Some(song)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_superseded_search_returns_before_contacting_the_provider() {
        let results = search(
            "https://www.youtube.com/watch?v=abcdefghijk",
            SearchScope::Videos,
            &|| true,
            |_| panic!("A superseded search should not publish results"),
        )
        .unwrap();
        assert!(results.is_empty());
    }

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
        assert_eq!(songs[0].track.source, "ytm-direct");
        assert!(songs[0].download_url.is_some());
    }

    #[test]
    fn parses_album_artist_and_playlist_collection_search_results() {
        let albums = json!([{ "musicResponsiveListItemRenderer": {
            "navigationEndpoint": { "browseEndpoint": { "browseId": "MPREb_abc123" } },
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Who Really Cares"}]}}},
                {"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"TV Girl • 2016"}]}}}
            ],
            "thumbnail": { "musicThumbnailRenderer": { "thumbnail": { "thumbnails": [
                {"url": "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj", "width": 120}
            ] } } }
        } }]);
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        collect_collections(&albums, LibraryKind::Albums, &mut seen, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "MPREb_abc123");
        assert!(out[0].thumbnail.contains("=w544-h544-l90-rj"));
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
