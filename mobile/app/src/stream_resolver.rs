use serde_json::{Value, json};
use sora_mobile_core::downloads::AudioFormat;
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};
use url::Url;

const STREAM_TTL: Duration = Duration::from_secs(7200);

#[derive(Clone, Debug)]
pub struct ResolvedStream {
    pub url: Url,
    pub format: AudioFormat,
    #[allow(dead_code)]
    pub mime: String,
    pub user_agent: Option<String>,
    #[allow(dead_code)]
    pub duration_ms: u32,
    pub content_length: Option<u64>,
}

#[derive(Clone, Copy)]
struct InnerTubeClient {
    name: &'static str,
    version: &'static str,
    user_agent: &'static str,
    sdk_version: Option<u32>,
    device_make: Option<&'static str>,
    device_model: Option<&'static str>,
    os_name: Option<&'static str>,
    os_version: Option<&'static str>,
    client_screen: Option<&'static str>,
    embed_url: Option<&'static str>,
}

const CLIENTS: &[InnerTubeClient] = &[
    InnerTubeClient {
        name: "ANDROID_VR",
        version: "1.60.19",
        user_agent: "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
        sdk_version: Some(32),
        device_make: Some("Oculus"),
        device_model: Some("Quest 3"),
        os_name: Some("Android"),
        os_version: Some("12L"),
        client_screen: None,
        embed_url: None,
    },
    InnerTubeClient {
        name: "IOS",
        version: "20.10.4",
        user_agent: "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
        sdk_version: None,
        device_make: Some("Apple"),
        device_model: Some("iPhone16,2"),
        os_name: Some("iPhone"),
        os_version: Some("18.3.2.22D82"),
        client_screen: None,
        embed_url: None,
    },
    InnerTubeClient {
        name: "ANDROID_MUSIC",
        version: "7.27.52",
        user_agent: "com.google.android.apps.youtube.music/7.27.52 (Linux; U; Android 13; en_US) gzip",
        sdk_version: Some(33),
        device_make: None,
        device_model: None,
        os_name: Some("Android"),
        os_version: Some("13"),
        client_screen: None,
        embed_url: None,
    },
    InnerTubeClient {
        name: "TVHTML5_SIMPLY_EMBEDDED_PLAYER",
        version: "2.0",
        user_agent: "Mozilla/5.0 (SMART-TV; Linux; Tizen 6.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/94.0.4606.81 TV Safari/537.36",
        sdk_version: None,
        device_make: None,
        device_model: None,
        os_name: None,
        os_version: None,
        client_screen: Some("EMBED"),
        embed_url: Some("https://www.youtube.com/"),
    },
];

static CACHE: LazyLock<Mutex<HashMap<String, (Instant, ResolvedStream)>>> =
    LazyLock::new(Mutex::default);
static INFLIGHT: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);

fn agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(8)))
            .max_redirects(2)
            .build()
            .into()
    });
    &AGENT
}

pub fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn cached(video_id: &str) -> Option<ResolvedStream> {
    let mut guard = CACHE.lock().ok()?;
    let (resolved_at, stream) = guard.get(video_id)?;
    if resolved_at.elapsed() < STREAM_TTL {
        Some(stream.clone())
    } else {
        guard.remove(video_id);
        None
    }
}

pub fn prewarm(video_id: &str) -> bool {
    if !valid_video_id(video_id) {
        return false;
    }
    if cached(video_id).is_some() {
        return true;
    }
    if let Ok(mut inflight) = INFLIGHT.lock()
        && !inflight.insert(video_id.to_owned())
    {
        return false;
    }
    let result = resolve(video_id, false).is_ok();
    if let Ok(mut inflight) = INFLIGHT.lock() {
        inflight.remove(video_id);
    }
    result
}

pub fn resolve(video_id: &str, force_refresh: bool) -> Result<ResolvedStream, String> {
    if !valid_video_id(video_id) {
        return Err("ID bài hát YouTube không hợp lệ".into());
    }
    if !force_refresh && let Some(hit) = cached(video_id) {
        return Ok(hit);
    }

    let mut last_error = String::from("Không tìm thấy luồng phát trực tiếp");
    for client in CLIENTS {
        match resolve_with_client(video_id, client) {
            Ok(stream) => {
                if let Ok(mut guard) = CACHE.lock() {
                    if guard.len() > 128 {
                        let cutoff = Instant::now();
                        guard.retain(|_, (ts, _)| cutoff.duration_since(*ts) < STREAM_TTL);
                    }
                    guard.insert(video_id.to_owned(), (Instant::now(), stream.clone()));
                }
                return Ok(stream);
            }
            Err(error) => {
                last_error = error;
            }
        }
    }
    Err(last_error)
}

fn resolve_with_client(video_id: &str, client: &InnerTubeClient) -> Result<ResolvedStream, String> {
    let mut client_json = json!({
        "clientName": client.name,
        "clientVersion": client.version,
        "hl": "vi",
        "gl": "VN",
    });
    if let Some(sdk) = client.sdk_version {
        client_json["androidSdkVersion"] = sdk.into();
    }
    if let Some(make) = client.device_make {
        client_json["deviceMake"] = make.into();
    }
    if let Some(model) = client.device_model {
        client_json["deviceModel"] = model.into();
    }
    if let Some(os) = client.os_name {
        client_json["osName"] = os.into();
    }
    if let Some(os_ver) = client.os_version {
        client_json["osVersion"] = os_ver.into();
    }
    if let Some(screen) = client.client_screen {
        client_json["clientScreen"] = screen.into();
    }

    let mut context = json!({ "client": client_json });
    if let Some(embed) = client.embed_url {
        context["thirdParty"] = json!({ "embedUrl": embed });
    }

    let body = json!({
        "context": context,
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true,
    });

    let origin = if client.name == "ANDROID_MUSIC" {
        "https://music.youtube.com"
    } else {
        "https://www.youtube.com"
    };
    let endpoint = format!("{origin}/youtubei/v1/player?prettyPrint=false");
    let data: Value = agent()
        .post(endpoint.as_str())
        .header("User-Agent", client.user_agent)
        .header("Origin", origin)
        .header("Referer", format!("{origin}/"))
        .header("X-YouTube-Client-Name", client_name_header(client.name))
        .header("X-YouTube-Client-Version", client.version)
        .send_json(&body)
        .map_err(|error| format!("Lỗi mạng {}: {error}", client.name))?
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_json()
        .map_err(|error| format!("Dữ liệu phát không hợp lệ: {error}"))?;

    parse_player_response(&data, Some(client.user_agent.to_owned()), cfg!(target_os = "ios"))
}

fn client_name_header(name: &str) -> &'static str {
    match name {
        "ANDROID_VR" => "28",
        "IOS" => "5",
        "ANDROID_MUSIC" => "21",
        "TVHTML5_SIMPLY_EMBEDDED_PLAYER" => "85",
        _ => "1",
    }
}

pub fn parse_player_response(
    data: &Value,
    user_agent: Option<String>,
    prefer_m4a_only: bool,
) -> Result<ResolvedStream, String> {
    let status = data
        .pointer("/playabilityStatus/status")
        .and_then(Value::as_str)
        .unwrap_or("");
    if status != "OK" {
        let reason = data
            .pointer("/playabilityStatus/reason")
            .and_then(Value::as_str)
            .unwrap_or("Không thể phát nguồn nhạc này");
        return Err(reason.to_owned());
    }

    let streaming = &data["streamingData"];
    let mut best_m4a: Option<(u64, ResolvedStream)> = None;
    let mut best_webm: Option<(u64, ResolvedStream)> = None;
    let mut best_fallback_mp4: Option<(u64, ResolvedStream)> = None;

    for format in streaming["adaptiveFormats"].as_array().into_iter().flatten() {
        let Some(raw_url) = format["url"].as_str() else {
            continue;
        };
        let Ok(url) = Url::parse(raw_url) else {
            continue;
        };
        if url.scheme() != "https" {
            continue;
        }
        let mime_full = format["mimeType"].as_str().unwrap_or("");
        let mime = mime_full.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        let bitrate = format["averageBitrate"]
            .as_u64()
            .or_else(|| format["bitrate"].as_u64())
            .unwrap_or(0);
        let duration_ms = format["approxDurationMs"]
            .as_str()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let content_length = format["contentLength"]
            .as_str()
            .and_then(|s| s.parse::<u64>().ok());

        if mime == "audio/mp4" || mime == "audio/m4a" || mime == "audio/x-m4a" {
            let candidate = ResolvedStream {
                url,
                format: AudioFormat::M4a,
                mime: "audio/mp4".into(),
                user_agent: user_agent.clone(),
                duration_ms,
                content_length,
            };
            if best_m4a.as_ref().is_none_or(|(b, _)| bitrate > *b) {
                best_m4a = Some((bitrate, candidate));
            }
        } else if !prefer_m4a_only && (mime == "audio/webm" || mime == "audio/opus") {
            let candidate = ResolvedStream {
                url,
                format: AudioFormat::Webm,
                mime: "audio/webm".into(),
                user_agent: user_agent.clone(),
                duration_ms,
                content_length,
            };
            if best_webm.as_ref().is_none_or(|(b, _)| bitrate > *b) {
                best_webm = Some((bitrate, candidate));
            }
        }
    }

    if let Some((_, stream)) = best_m4a {
        return Ok(stream);
    }
    if let Some((_, stream)) = best_webm {
        return Ok(stream);
    }

    for format in streaming["formats"].as_array().into_iter().flatten() {
        let Some(raw_url) = format["url"].as_str() else {
            continue;
        };
        let Ok(url) = Url::parse(raw_url) else {
            continue;
        };
        if url.scheme() != "https" {
            continue;
        }
        let mime_full = format["mimeType"].as_str().unwrap_or("");
        let mime = mime_full.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
        if mime == "video/mp4" || mime == "audio/mp4" {
            let bitrate = format["bitrate"].as_u64().unwrap_or(0);
            let duration_ms = format["approxDurationMs"]
                .as_str()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let content_length = format["contentLength"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok());
            let candidate = ResolvedStream {
                url,
                format: AudioFormat::M4a,
                mime: "audio/mp4".into(),
                user_agent: user_agent.clone(),
                duration_ms,
                content_length,
            };
            if best_fallback_mp4.as_ref().is_none_or(|(b, _)| bitrate > *b) {
                best_fallback_mp4 = Some((bitrate, candidate));
            }
        }
    }

    best_fallback_mp4
        .map(|(_, stream)| stream)
        .ok_or_else(|| "Không có định dạng âm thanh tương thích trực tiếp".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_highest_bitrate_m4a_and_ignores_ciphered_streams() {
        let payload = json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "signatureCipher": "s=encrypted",
                        "bitrate": 256000
                    },
                    {
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "url": "https://rr1.googlevideo.com/videoplayback?itag=251",
                        "bitrate": 160000,
                        "approxDurationMs": "215000",
                        "contentLength": "4200000"
                    },
                    {
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "url": "https://rr1.googlevideo.com/videoplayback?itag=140",
                        "bitrate": 129000,
                        "approxDurationMs": "215000",
                        "contentLength": "3450000"
                    }
                ]
            }
        });
        let stream = parse_player_response(&payload, Some("TestAgent".into()), false).unwrap();
        assert!(matches!(stream.format, AudioFormat::M4a));
        assert_eq!(stream.duration_ms, 215_000);
        assert_eq!(stream.content_length, Some(3_450_000));
        assert!(stream.url.as_str().contains("itag=140"));
    }

    #[test]
    fn falls_back_to_webm_on_android_when_no_m4a_and_rejects_on_ios() {
        let payload = json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "url": "https://rr1.googlevideo.com/videoplayback?itag=251",
                        "bitrate": 160000
                    }
                ]
            }
        });
        let android = parse_player_response(&payload, None, false).unwrap();
        assert!(matches!(android.format, AudioFormat::Webm));
        assert!(parse_player_response(&payload, None, true).is_err());
    }

    #[test]
    fn reports_unplayable_status_reason() {
        let payload = json!({
            "playabilityStatus": { "status": "LOGIN_REQUIRED", "reason": "Sign in to confirm you're not a bot" }
        });
        let err = parse_player_response(&payload, None, false).unwrap_err();
        assert!(err.contains("Sign in"));
    }
}
