use serde_json::{Value, json};
use sora_mobile_core::downloads::AudioFormat;
use std::{
    collections::HashMap,
    io::Read,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
    time::Instant,
};
use url::Url;

const STREAM_TTL: Duration = Duration::from_secs(7200);
const BAD_STREAM_TTL: Duration = Duration::from_secs(1800);
const VISITOR_TTL: Duration = Duration::from_secs(1800);
const GVS_WALL_PROBE_OFFSET: u64 = 1_048_576;
static LAST_GOOD_CLIENT: AtomicUsize = AtomicUsize::new(0);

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
        name: "VISIONOS",
        version: "0.1",
        user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15",
        sdk_version: None,
        device_make: Some("Apple"),
        device_model: Some("RealityDevice14,1"),
        os_name: Some("visionOS"),
        os_version: Some("1.3.21O771"),
        client_screen: None,
        embed_url: None,
    },
    InnerTubeClient {
        name: "ANDROID_VR",
        version: "1.65.10",
        user_agent: "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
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
        version: "8.12.53",
        user_agent: "com.google.android.apps.youtube.music/8.12.53 (Linux; U; Android 13; en_US) gzip",
        sdk_version: Some(33),
        device_make: None,
        device_model: None,
        os_name: Some("Android"),
        os_version: Some("13"),
        client_screen: None,
        embed_url: None,
    },
    InnerTubeClient {
        name: "MWEB",
        version: "2.20250115.01.00",
        user_agent: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_2 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.2 Mobile/15E148 Safari/604.1",
        sdk_version: None,
        device_make: Some("Apple"),
        device_model: Some("iPhone"),
        os_name: Some("iOS"),
        os_version: Some("18.2"),
        client_screen: None,
        embed_url: None,
    },
    InnerTubeClient {
        name: "TVHTML5",
        version: "7.20250115.10.00",
        user_agent: "Mozilla/5.0 (SMART-TV; Linux; Tizen 6.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/94.0.4606.81 TV Safari/537.36",
        sdk_version: None,
        device_make: None,
        device_model: None,
        os_name: None,
        os_version: None,
        client_screen: None,
        embed_url: None,
    },
];

static CACHE: LazyLock<Mutex<HashMap<String, (Instant, ResolvedStream)>>> =
    LazyLock::new(Mutex::default);
static BAD_CACHE: LazyLock<Mutex<HashMap<String, Instant>>> =
    LazyLock::new(Mutex::default);
static VISITOR_DATA: LazyLock<Mutex<HashMap<&'static str, (Instant, String)>>> =
    LazyLock::new(Mutex::default);

pub fn mark_bad(video_id: &str) {
    if let Ok(mut guard) = BAD_CACHE.lock() {
        if guard.len() > 256 {
            let now = Instant::now();
            guard.retain(|_, ts| now.duration_since(*ts) < BAD_STREAM_TTL);
        }
        guard.insert(video_id.to_owned(), Instant::now());
    }
}

pub fn clear_bad(video_id: &str) {
    if let Ok(mut guard) = BAD_CACHE.lock() {
        guard.remove(video_id);
    }
}

pub fn bad_video_ids() -> std::collections::HashSet<String> {
    let Ok(mut guard) = BAD_CACHE.lock() else {
        return std::collections::HashSet::new();
    };
    let now = Instant::now();
    guard.retain(|_, ts| now.duration_since(*ts) < BAD_STREAM_TTL);
    guard.keys().cloned().collect()
}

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

fn probe_agent() -> &'static ureq::Agent {
    static PROBE: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(4)))
            .timeout_per_read(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(6)))
            .max_redirects(4)
            .build()
            .into()
    });
    &PROBE
}

pub fn invalidate(video_id: &str) {
    if let Ok(mut guard) = CACHE.lock() {
        guard.remove(video_id);
    }
}

fn probe_range(stream: &mut ResolvedStream, start: u64, end: u64) -> bool {
    if end < start {
        return false;
    }
    let range = format!("bytes={start}-{end}");
    let mut req = probe_agent()
        .get(stream.url.as_str())
        .header("Range", &range);
    if let Some(ua) = &stream.user_agent {
        req = req.header("User-Agent", ua);
    }
    let Ok(mut resp) = req.call() else {
        return false;
    };
    let status = resp.status().as_u16();
    let status_ok = status == 206 || (start == 0 && status == 200);
    if !status_ok {
        return false;
    }
    if stream.content_length.is_none() {
        if let Some(cr) = resp.headers().get("content-range").and_then(|v| v.to_str().ok())
            && let Some(total) = crate::stream_proxy::parse_content_range_total(cr)
            && total > 0
        {
            stream.content_length = Some(total);
        } else if status == 200
            && let Some(cl) = resp
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
            && cl > 0
        {
            stream.content_length = Some(cl);
        }
    }
    let mut sniff = [0u8; 16];
    matches!(resp.body_mut().as_reader().read(&mut sniff), Ok(n) if n > 0)
}

fn probe_stream_readable(stream: &mut ResolvedStream) -> bool {
    // YouTube enforces a 1 MB (1,048,576 B) GVS PO-Token wall on some clients:
    // bytes 0..1MB return 206, then byte 1,048,576 fails with HTTP 403. Probing at
    // GVS_WALL_PROBE_OFFSET validates both reachability and full-track streaming in 1 RTT.
    if let Some(len) = stream.content_length {
        if len == 0 {
            return false;
        }
        if len > GVS_WALL_PROBE_OFFSET {
            let probe_end = (GVS_WALL_PROBE_OFFSET + 1023).min(len - 1);
            return probe_range(stream, GVS_WALL_PROBE_OFFSET, probe_end);
        }
        return probe_range(stream, 0, 1023.min(len - 1));
    }

    if !probe_range(stream, 0, 1023) {
        return false;
    }
    if let Some(len) = stream.content_length
        && len > GVS_WALL_PROBE_OFFSET
    {
        let probe_end = (GVS_WALL_PROBE_OFFSET + 1023).min(len - 1);
        return probe_range(stream, GVS_WALL_PROBE_OFFSET, probe_end);
    }
    true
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

fn cache_resolved(video_id: &str, idx: usize, stream: &ResolvedStream) {
    LAST_GOOD_CLIENT.store(idx, Ordering::Relaxed);
    if let Ok(mut guard) = CACHE.lock() {
        if guard.len() > 128 {
            let cutoff = Instant::now();
            guard.retain(|_, (ts, _)| cutoff.duration_since(*ts) < STREAM_TTL);
        }
        guard.insert(video_id.to_owned(), (Instant::now(), stream.clone()));
    }
}

pub fn resolve(video_id: &str, force_refresh: bool) -> Result<ResolvedStream, String> {
    if !valid_video_id(video_id) {
        return Err("ID bài hát YouTube không hợp lệ".into());
    }
    if force_refresh {
        invalidate(video_id);
    } else if let Some(hit) = cached(video_id) {
        return Ok(hit);
    }

    let count = CLIENTS.len();
    let base = LAST_GOOD_CLIENT.load(Ordering::Relaxed) % count;
    let start_idx = if force_refresh { (base + 1) % count } else { base };
    let mut last_error = String::from("Không tìm thấy luồng phát trực tiếp");

    for step in 0..count {
        let idx = (start_idx + step) % count;
        let client = &CLIENTS[idx];
        match resolve_with_client(video_id, client, force_refresh) {
            Ok(candidates) => {
                for mut stream in candidates {
                    if probe_stream_readable(&mut stream) {
                        clear_bad(video_id);
                        cache_resolved(video_id, idx, &stream);
                        return Ok(stream);
                    }
                }
                last_error = format!("Luồng từ {} từ chối truy cập (403/timeout)", client.name);
            }
            Err(error) => {
                last_error = error;
            }
        }
    }
    mark_bad(video_id);
    Err(last_error)
}

/// Multi-tier Mobile resolver:
/// 1) InnerTube clients (anon + authenticated headers on MUSIC/MWEB when signed in)
/// 2) Alternate official audio upload matching title/artist/duration
/// 3) Paired PC Bridge `/api/stream/{id}` fallback (unlocks tracks via PC yt-dlp + cookies + node)
pub fn resolve_with_fallback(
    video_id: &str,
    title: &str,
    artist: &str,
    duration: u32,
    force_refresh: bool,
    desktop_stream_url: Option<Url>,
) -> Result<ResolvedStream, String> {
    let first_err = match resolve(video_id, force_refresh) {
        Ok(stream) => return Ok(stream),
        Err(err) => err,
    };

    if !title.trim().is_empty() {
        let bad = bad_video_ids();
        let alternates = crate::youtube::find_playable_alternates(
            video_id, title, artist, duration, &bad, 3,
        );
        for alt in alternates {
            if let Ok(stream) = resolve(&alt.id, false) {
                return Ok(stream);
            }
        }
    }

    if let Some(mut pc_url) = desktop_stream_url {
        {
            let mut qp = pc_url.query_pairs_mut();
            if force_refresh {
                qp.append_pair("refresh", "1");
            }
            if !title.trim().is_empty() {
                qp.append_pair("title", title.trim());
            }
            if !artist.trim().is_empty() {
                qp.append_pair("artist", artist.trim());
            }
            if duration > 0 {
                qp.append_pair("duration", &duration.to_string());
            }
        }
        return Ok(ResolvedStream {
            url: pc_url,
            format: AudioFormat::M4a,
            mime: "audio/mp4".into(),
            user_agent: Some("SoraMobile/0.8".into()),
            duration_ms: duration.saturating_mul(1000),
            content_length: None,
        });
    }

    Err(first_err)
}

pub fn resolve_matching_length(video_id: &str, expected_len: u64) -> Result<ResolvedStream, String> {
    if !valid_video_id(video_id) {
        return Err("ID bài hát YouTube không hợp lệ".into());
    }
    invalidate(video_id);

    let count = CLIENTS.len();
    let base = LAST_GOOD_CLIENT.load(Ordering::Relaxed) % count;
    let start_idx = (base + 1) % count;
    let mut last_error: Option<String> = None;

    for step in 0..count {
        let idx = (start_idx + step) % count;
        let client = &CLIENTS[idx];
        match resolve_with_client(video_id, client, true) {
            Ok(candidates) => {
                for mut stream in candidates {
                    if stream.content_length.is_some_and(|n| n != expected_len) {
                        continue;
                    }
                    if probe_stream_readable(&mut stream) && stream.content_length == Some(expected_len) {
                        cache_resolved(video_id, idx, &stream);
                        return Ok(stream);
                    }
                }
            }
            Err(error) => {
                last_error = Some(error);
            }
        }
    }
    Err(last_error.unwrap_or_else(|| "Luồng phát đã đổi định dạng".to_owned()))
}

fn client_origin(name: &str) -> &'static str {
    if matches!(name, "ANDROID_MUSIC" | "IOS_MUSIC") {
        "https://music.youtube.com"
    } else {
        "https://www.youtube.com"
    }
}

fn build_client_json(client: &InnerTubeClient, visitor_data: Option<&str>) -> Value {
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
    if let Some(vd) = visitor_data.filter(|s| !s.is_empty()) {
        client_json["visitorData"] = vd.into();
    }
    client_json
}

fn get_visitor_data(client: &InnerTubeClient, force_refresh: bool) -> Option<String> {
    if !force_refresh
        && let Ok(mut guard) = VISITOR_DATA.lock()
        && let Some((fetched_at, vd)) = guard.get(client.name)
    {
        if fetched_at.elapsed() < VISITOR_TTL && !vd.is_empty() {
            return Some(vd.clone());
        }
        guard.remove(client.name);
    }

    let origin = client_origin(client.name);
    let endpoint = format!("{origin}/youtubei/v1/visitor_id?prettyPrint=false");
    let body = json!({
        "context": {
            "client": build_client_json(client, None),
        }
    });
    let mut resp = agent()
        .post(endpoint.as_str())
        .header("User-Agent", client.user_agent)
        .header("Origin", origin)
        .header("Referer", format!("{origin}/"))
        .header("X-YouTube-Client-Name", client_name_header(client.name))
        .header("X-YouTube-Client-Version", client.version)
        .send_json(&body)
        .ok()?;
    let data: Value = resp.body_mut().with_config().limit(512 * 1024).read_json().ok()?;
    let vd = data
        .pointer("/responseContext/visitorData")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    if let Ok(mut guard) = VISITOR_DATA.lock() {
        guard.insert(client.name, (Instant::now(), vd.clone()));
    }
    Some(vd)
}

fn resolve_with_client(
    video_id: &str,
    client: &InnerTubeClient,
    force_refresh: bool,
) -> Result<Vec<ResolvedStream>, String> {
    let visitor_data = get_visitor_data(client, force_refresh);
    let client_json = build_client_json(client, visitor_data.as_deref());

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

    let origin = client_origin(client.name);
    let endpoint = format!("{origin}/youtubei/v1/player?prettyPrint=false");
    let mut req = agent()
        .post(endpoint.as_str())
        .header("User-Agent", client.user_agent)
        .header("Origin", origin)
        .header("Referer", format!("{origin}/"))
        .header("X-YouTube-Client-Name", client_name_header(client.name))
        .header("X-YouTube-Client-Version", client.version);
    if let Some(vd) = &visitor_data {
        req = req.header("X-Goog-Visitor-Id", vd);
    }
    if matches!(client.name, "ANDROID_MUSIC" | "MWEB" | "TVHTML5")
        && let Some((cookie, auth)) = crate::ytm_auth::auth_headers()
    {
        req = req
            .header("Cookie", &cookie)
            .header("Authorization", &auth)
            .header("X-Goog-AuthUser", "0")
            .header("X-Origin", origin);
    }
    let data: Value = req
        .send_json(&body)
        .map_err(|error| format!("Lỗi mạng {}: {error}", client.name))?
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_json()
        .map_err(|error| format!("Dữ liệu phát không hợp lệ: {error}"))?;

    parse_player_candidates(&data, Some(client.user_agent.to_owned()), cfg!(target_os = "ios"))
}

fn client_name_header(name: &str) -> &'static str {
    match name {
        "VISIONOS" => "101",
        "ANDROID_VR" => "28",
        "IOS" => "5",
        "ANDROID_MUSIC" => "21",
        "MWEB" => "2",
        "TVHTML5" => "7",
        "TVHTML5_SIMPLY_EMBEDDED_PLAYER" => "85",
        _ => "1",
    }
}

#[allow(dead_code)]
pub fn parse_player_response(
    data: &Value,
    user_agent: Option<String>,
    prefer_m4a_only: bool,
) -> Result<ResolvedStream, String> {
    parse_player_candidates(data, user_agent, prefer_m4a_only).map(|mut list| list.remove(0))
}

pub fn parse_player_candidates(
    data: &Value,
    user_agent: Option<String>,
    prefer_m4a_only: bool,
) -> Result<Vec<ResolvedStream>, String> {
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

    let mut out = Vec::new();
    if let Some((_, stream)) = best_m4a {
        out.push(stream);
    }
    if let Some((_, stream)) = best_webm {
        out.push(stream);
    }
    if let Some((_, stream)) = best_fallback_mp4 {
        out.push(stream);
    }
    if out.is_empty() {
        Err("Không có định dạng âm thanh tương thích trực tiếp".into())
    } else {
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visionos_is_primary_client_with_header_101() {
        assert_eq!(CLIENTS[0].name, "VISIONOS");
        assert_eq!(client_name_header(CLIENTS[0].name), "101");
    }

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

    #[test]
    fn parse_player_candidates_returns_ordered_fallbacks_and_invalidate_clears_cache() {
        let payload = json!({
            "playabilityStatus": { "status": "OK" },
            "streamingData": {
                "adaptiveFormats": [
                    {
                        "mimeType": "audio/webm; codecs=\"opus\"",
                        "url": "https://rr1.googlevideo.com/videoplayback?itag=251",
                        "bitrate": 160000
                    },
                    {
                        "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
                        "url": "https://rr1.googlevideo.com/videoplayback?itag=140",
                        "bitrate": 128000
                    }
                ],
                "formats": [
                    {
                        "mimeType": "video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"",
                        "url": "https://rr1.googlevideo.com/videoplayback?itag=18",
                        "bitrate": 512000
                    }
                ]
            }
        });
        let candidates = parse_player_candidates(&payload, None, false).unwrap();
        assert_eq!(candidates.len(), 3);
        assert!(matches!(candidates[0].format, AudioFormat::M4a));
        assert!(candidates[0].url.as_str().contains("itag=140"));
        assert!(matches!(candidates[1].format, AudioFormat::Webm));
        assert!(candidates[1].url.as_str().contains("itag=251"));
        assert!(matches!(candidates[2].format, AudioFormat::M4a));
        assert!(candidates[2].url.as_str().contains("itag=18"));

        let test_id = "dQw4w9WgXcQ";
        if let Ok(mut guard) = CACHE.lock() {
            guard.insert(test_id.to_owned(), (Instant::now(), candidates[0].clone()));
        }
        assert!(cached(test_id).is_some());
        invalidate(test_id);
        assert!(cached(test_id).is_none());
    }
}
