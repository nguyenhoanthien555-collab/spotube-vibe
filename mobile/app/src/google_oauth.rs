#![allow(dead_code)]

use crate::catalog::Song;
use crate::desktop::Collection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sora_mobile_core::queue::Track;
use std::{
    fs::File,
    io,
    path::Path,
    sync::{LazyLock, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const YOUTUBE_API_BASE: &str = "https://www.googleapis.com/youtube/v3";
const OAUTH_SCOPES: &str =
    "https://www.googleapis.com/auth/youtube https://www.googleapis.com/auth/userinfo.profile";
pub const DEFAULT_ANDROID_CLIENT_ID: &str =
    "254750877725-3ku2fs1uooku9o35cqbe7miiuf9bdh08.apps.googleusercontent.com";
pub const FIREBASE_GOOGLE_SCOPES: &str = "openid email profile";
const REDIRECT_PATH: &str = "/oauth2redirect";

fn agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(6)))
            .timeout_global(Some(Duration::from_secs(15)))
            .max_redirects(3)
            .build()
            .into()
    });
    &AGENT
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthConfig {
    pub client_id: String,
}

impl OAuthConfig {
    pub fn from_env() -> Option<Self> {
        option_env!("SORA_GOOGLE_ANDROID_CLIENT_ID").and_then(Self::new)
    }

    pub fn firebase_default() -> Self {
        Self::from_env().unwrap_or_else(|| Self {
            client_id: DEFAULT_ANDROID_CLIENT_ID.to_owned(),
        })
    }

    pub fn new(raw_client_id: &str) -> Option<Self> {
        let trimmed = raw_client_id.trim();
        let prefix = trimmed.strip_suffix(".apps.googleusercontent.com")?;
        if prefix.is_empty()
            || !prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return None;
        }
        Some(Self {
            client_id: trimmed.to_owned(),
        })
    }

    pub fn redirect_scheme(&self) -> Option<String> {
        let prefix = self.client_id.strip_suffix(".apps.googleusercontent.com")?;
        if prefix.is_empty() {
            return None;
        }
        Some(format!("com.googleusercontent.apps.{prefix}"))
    }

    pub fn redirect_uri(&self) -> Option<String> {
        let scheme = self.redirect_scheme()?;
        Some(format!("{scheme}:{REDIRECT_PATH}"))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OAuthSession {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub expires_at_unix: u64,
    #[serde(default)]
    pub display_name: String,
}

impl OAuthSession {
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        match File::open(path) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(path: &Path, session: Option<&Self>) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        serde_json::to_writer(file.as_file_mut(), &session)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub fn is_expired(&self) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.access_token.is_empty() || now + 60 >= self.expires_at_unix
    }
}

pub fn base64url_no_pad(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        }
    }
    out
}

pub fn generate_verifier() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~";
    (0..64)
        .map(|_| ALPHABET[fastrand::usize(..ALPHABET.len())] as char)
        .collect()
}

pub fn code_challenge_s256(verifier: &str) -> String {
    let digest = sora_mobile_core::updater::sha256_digest(verifier.as_bytes());
    base64url_no_pad(&digest)
}

pub fn generate_state() -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    (0..32)
        .map(|_| HEX[fastrand::usize(..16)] as char)
        .collect()
}

pub fn build_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> Result<Url, String> {
    let mut url = Url::parse(GOOGLE_AUTH_URL).map_err(|e| format!("URL OAuth không hợp lệ: {e}"))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", OAUTH_SCOPES)
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent");
    Ok(url)
}

pub fn build_firebase_google_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> Result<Url, String> {
    let mut url = Url::parse(GOOGLE_AUTH_URL).map_err(|e| format!("URL OAuth không hợp lệ: {e}"))?;
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", FIREBASE_GOOGLE_SCOPES)
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        .append_pair("prompt", "select_account");
    Ok(url)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoogleIdTokens {
    pub id_token: String,
    pub access_token: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoogleRedirectPayload {
    pub client_id: String,
    pub code: String,
    pub code_verifier: String,
    pub redirect_uri: String,
}

#[derive(Clone, Debug)]
struct PendingOAuthFlow {
    client_id: String,
    redirect_scheme: String,
    redirect_uri: String,
    state: String,
    code_verifier: String,
}

static PENDING_OAUTH: Mutex<Option<PendingOAuthFlow>> = Mutex::new(None);
static OAUTH_EVENT: Mutex<Option<Result<GoogleRedirectPayload, String>>> = Mutex::new(None);
static WAKE_HANDLER: Mutex<Option<fn()>> = Mutex::new(None);

pub fn register_wake_handler(handler: fn()) {
    if let Ok(mut guard) = WAKE_HANDLER.lock() {
        *guard = Some(handler);
    }
}

fn notify_wake() {
    let handler = WAKE_HANDLER.lock().ok().and_then(|guard| *guard);
    if let Some(wake) = handler {
        wake();
    }
}

pub fn start_chrome_google_login(client_id: &str) -> Result<(), String> {
    let config = OAuthConfig::new(client_id)
        .ok_or_else(|| "Google OAuth client_id không hợp lệ".to_owned())?;
    let redirect_scheme = config
        .redirect_scheme()
        .ok_or_else(|| "Không tạo được redirect scheme Google OAuth".to_owned())?;
    let redirect_uri = config
        .redirect_uri()
        .ok_or_else(|| "Không tạo được redirect URI Google OAuth".to_owned())?;

    let code_verifier = generate_verifier();
    let code_challenge = code_challenge_s256(&code_verifier);
    let state = generate_state();
    let auth_url = build_firebase_google_authorize_url(
        &config.client_id,
        &redirect_uri,
        &state,
        &code_challenge,
    )?;

    let _ = take_oauth_event();
    if let Ok(mut guard) = PENDING_OAUTH.lock() {
        *guard = Some(PendingOAuthFlow {
            client_id: config.client_id,
            redirect_scheme,
            redirect_uri,
            state,
            code_verifier,
        });
    } else {
        return Err("Không khởi tạo được trạng thái đăng nhập Google".into());
    }

    if let Err(err) = launch_chrome_oauth_url(auth_url.as_str()) {
        if let Ok(mut guard) = PENDING_OAUTH.lock() {
            guard.take();
        }
        return Err(err);
    }
    Ok(())
}

pub fn complete_pending_redirect(raw_url: &str) -> Result<GoogleRedirectPayload, String> {
    let pending = PENDING_OAUTH
        .lock()
        .map_err(|_| "Trạng thái đăng nhập Google đang bận".to_owned())?
        .take()
        .ok_or_else(|| "Không có phiên đăng nhập Google đang chờ".to_owned())?;
    let code = parse_redirect_callback(raw_url, &pending.redirect_scheme, &pending.state)?;
    Ok(GoogleRedirectPayload {
        client_id: pending.client_id,
        code,
        code_verifier: pending.code_verifier,
        redirect_uri: pending.redirect_uri,
    })
}

pub fn take_oauth_event() -> Option<Result<GoogleRedirectPayload, String>> {
    OAUTH_EVENT.lock().ok()?.take()
}

pub fn exchange_code_for_google_tokens(
    client_id: &str,
    code: &str,
    code_verifier: &str,
    redirect_uri: &str,
) -> Result<GoogleIdTokens, String> {
    if client_id.trim().is_empty() || code.trim().is_empty() || code_verifier.trim().is_empty() {
        return Err("Thiếu thông tin xác thực để đổi token Google".into());
    }
    let data: Value = agent()
        .post(GOOGLE_TOKEN_URL)
        .send_form([
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", code_verifier),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect_uri),
        ])
        .map_err(|e| format!("Không đổi được token Google: {e}"))?
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_json()
        .map_err(|e| format!("Phản hồi token Google không hợp lệ: {e}"))?;

    let id_token = data["id_token"].as_str().unwrap_or("").trim().to_owned();
    let access_token = data["access_token"].as_str().unwrap_or("").trim().to_owned();
    if id_token.is_empty() && access_token.is_empty() {
        return Err("Google không cấp id_token hoặc access_token".into());
    }
    Ok(GoogleIdTokens {
        id_token,
        access_token,
    })
}

#[cfg(target_os = "android")]
pub fn launch_chrome_oauth_url(auth_url: &str) -> Result<(), String> {
    use jni::{
        JavaVM,
        objects::{JObject, JValue},
    };

    let context = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }
        .map_err(|e| format!("Không truy cập được Android JVM: {e}"))?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| format!("Không gắn được luồng JNI: {e}"))?;
    let application = unsafe { JObject::from_raw(context.context().cast()) };
    if application.is_null() {
        return Err("Android Context không khả dụng".into());
    }

    let result = (|| -> jni::errors::Result<()> {
        let intent = env.new_object("android/content/Intent", "()V", &[])?;
        let package = env.new_string("app.soravibe.mobile")?;
        let activity = env.new_string("app.soravibe.mobile.GoogleOAuthActivity")?;
        env.call_method(
            &intent,
            "setClassName",
            "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&package), JValue::Object(&activity)],
        )?;
        let extra_key = env.new_string("auth_url")?;
        let extra_val = env.new_string(auth_url)?;
        env.call_method(
            &intent,
            "putExtra",
            "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&extra_key), JValue::Object(&extra_val)],
        )?;
        let flag = env
            .get_static_field("android/content/Intent", "FLAG_ACTIVITY_NEW_TASK", "I")?
            .i()?;
        env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(flag)],
        )?;
        env.call_method(
            &application,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    })();

    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return Err("Không mở được màn hình đăng nhập Google trên Android".into());
    }
    result.map_err(|e| format!("Không mở được trình duyệt đăng nhập Google: {e}"))
}

#[cfg(not(target_os = "android"))]
pub fn launch_chrome_oauth_url(auth_url: &str) -> Result<(), String> {
    let _ = auth_url;
    Err("Đăng nhập Google qua Chrome chỉ hỗ trợ trên Android".into())
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_GoogleOAuthActivity_onOAuthRedirect(
    mut env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    redirect_url: jni::objects::JString<'_>,
) {
    let raw_url = if redirect_url.is_null() {
        Err("Google không trả về địa chỉ chuyển hướng".to_owned())
    } else {
        match env.get_string(&redirect_url) {
            Ok(text) => Ok(String::from(text)),
            Err(_) => {
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_clear();
                }
                Err("Không đọc được địa chỉ chuyển hướng từ Google".to_owned())
            }
        }
    };
    let outcome = match raw_url {
        Ok(url) => complete_pending_redirect(&url),
        Err(err) => {
            if let Ok(mut guard) = PENDING_OAUTH.lock() {
                guard.take();
            }
            Err(err)
        }
    };
    if let Ok(mut event) = OAUTH_EVENT.lock() {
        *event = Some(outcome);
    }
    notify_wake();
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_GoogleOAuthActivity_onOAuthCancelled(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
) {
    let had_pending = PENDING_OAUTH
        .lock()
        .ok()
        .and_then(|mut guard| guard.take())
        .is_some();
    if had_pending {
        if let Ok(mut event) = OAUTH_EVENT.lock() {
            *event = Some(Err("Bạn đã hủy đăng nhập Google".to_owned()));
        }
        notify_wake();
    }
}

pub fn parse_redirect_callback(
    raw_url: &str,
    expected_scheme: &str,
    expected_state: &str,
) -> Result<String, String> {
    let url = Url::parse(raw_url).map_err(|_| "Phản hồi đăng nhập Google không hợp lệ".to_owned())?;
    if !url.scheme().eq_ignore_ascii_case(expected_scheme) || url.path() != REDIRECT_PATH {
        return Err("Địa chỉ chuyển hướng không khớp ứng dụng Sora".into());
    }
    let mut state: Option<String> = None;
    let mut code: Option<String> = None;
    let mut oauth_error: Option<String> = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "state" => state = Some(v.into_owned()),
            "code" => code = Some(v.into_owned()),
            "error" => oauth_error = Some(v.into_owned()),
            _ => {}
        }
    }
    if let Some(err) = oauth_error {
        return Err(if err == "access_denied" {
            "Bạn đã hủy cấp quyền đăng nhập Google".into()
        } else {
            format!("Google từ chối đăng nhập: {err}")
        });
    }
    let received_state = state.ok_or("Thiếu tham số xác minh state từ Google")?;
    if received_state != expected_state {
        return Err("Mã state OAuth không khớp".into());
    }
    code.filter(|c| !c.trim().is_empty())
        .ok_or_else(|| "Google không trả về mã xác thực".to_owned())
}

pub fn exchange_code(
    client_id: &str,
    redirect_uri: &str,
    code: &str,
    code_verifier: &str,
) -> Result<OAuthSession, String> {
    let data: Value = agent()
        .post(GOOGLE_TOKEN_URL)
        .send_form([
            ("client_id", client_id),
            ("code", code),
            ("code_verifier", code_verifier),
            ("grant_type", "authorization_code"),
            ("redirect_uri", redirect_uri),
        ])
        .map_err(|e| format!("Không đổi được token Google: {e}"))?
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_json()
        .map_err(|e| format!("Phản hồi token Google không hợp lệ: {e}"))?;

    let access_token = data["access_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Google không cấp access_token")?
        .to_owned();
    let refresh_token = data["refresh_token"].as_str().unwrap_or("").to_owned();
    let expires_in = data["expires_in"].as_u64().unwrap_or(3600);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let display_name = fetch_channel_name(&access_token).unwrap_or_else(|_| "Tài khoản Google".into());
    Ok(OAuthSession {
        access_token,
        refresh_token,
        expires_at_unix: now + expires_in,
        display_name,
    })
}

pub fn refresh_access_token(client_id: &str, refresh_token: &str) -> Result<(String, u64), String> {
    if refresh_token.is_empty() {
        return Err("Phiên đăng nhập không có refresh_token".into());
    }
    let data: Value = agent()
        .post(GOOGLE_TOKEN_URL)
        .send_form([
            ("client_id", client_id),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ])
        .map_err(|e| format!("Không gia hạn được phiên Google: {e}"))?
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_json()
        .map_err(|e| format!("Phản hồi gia hạn token không hợp lệ: {e}"))?;

    let access_token = data["access_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Google không cấp access_token mới")?
        .to_owned();
    let expires_in = data["expires_in"].as_u64().unwrap_or(3600);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Ok((access_token, now + expires_in))
}

fn api_get(access_token: &str, path: &str, params: &[(&str, &str)]) -> Result<Value, String> {
    let mut url = Url::parse(&format!("{YOUTUBE_API_BASE}/{path}"))
        .map_err(|e| format!("URL YouTube API không hợp lệ: {e}"))?;
    {
        let mut pairs = url.query_pairs_mut();
        for (k, v) in params {
            pairs.append_pair(k, v);
        }
    }
    agent()
        .get(url.as_str())
        .header("Authorization", &format!("Bearer {access_token}"))
        .call()
        .map_err(|e| format!("Lỗi gọi YouTube Data API: {e}"))?
        .body_mut()
        .with_config()
        .limit(4 * 1024 * 1024)
        .read_json()
        .map_err(|e| format!("Dữ liệu YouTube API không hợp lệ: {e}"))
}

pub fn fetch_channel_name(access_token: &str) -> Result<String, String> {
    let data = api_get(access_token, "channels", &[("part", "snippet"), ("mine", "true")])?;
    data["items"]
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|item| item["snippet"]["title"].as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .ok_or_else(|| "Không tìm thấy tên kênh YouTube".to_owned())
}

pub fn fetch_playlists(access_token: &str) -> Result<Vec<Collection>, String> {
    let data = api_get(
        access_token,
        "playlists",
        &[("part", "snippet,contentDetails"), ("mine", "true"), ("maxResults", "50")],
    )?;
    let out = data["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["id"].as_str()?.to_owned();
            let title = item["snippet"]["title"].as_str()?.to_owned();
            let count = item["contentDetails"]["itemCount"].as_u64().unwrap_or(0);
            let thumb = item["snippet"]["thumbnails"]["medium"]["url"]
                .as_str()
                .or_else(|| item["snippet"]["thumbnails"]["default"]["url"].as_str())
                .unwrap_or("")
                .to_owned();
            Some(Collection {
                id,
                title,
                subtitle: format!("{count} bài hát"),
                thumbnail: thumb,
            })
        })
        .collect();
    Ok(out)
}

fn song_from_yt_api_item(id: String, snippet: &Value) -> Option<Song> {
    if !crate::stream_resolver::valid_video_id(&id) {
        return None;
    }
    let title = snippet["title"].as_str()?.to_owned();
    let artist = snippet["videoOwnerChannelTitle"]
        .as_str()
        .or_else(|| snippet["channelTitle"].as_str())
        .unwrap_or("YouTube Music")
        .trim_end_matches(" - Topic")
        .to_owned();
    let thumb = snippet["thumbnails"]["medium"]["url"]
        .as_str()
        .or_else(|| snippet["thumbnails"]["default"]["url"].as_str())
        .unwrap_or("")
        .to_owned();
    let watch = Url::parse(&format!("https://music.youtube.com/watch?v={id}")).ok()?;
    Some(Song {
        track: Track {
            id,
            title,
            artist,
            album: String::new(),
            duration: 0,
            thumbnail: thumb,
            source: "ytm-direct".into(),
            path: None,
            lyrics: None,
        },
        stream_url: watch.clone(),
        download_url: Some(watch),
        format: None,
    })
}

pub fn fetch_liked_songs(access_token: &str) -> Result<Vec<Song>, String> {
    let data = api_get(
        access_token,
        "videos",
        &[("part", "snippet"), ("myRating", "like"), ("maxResults", "50")],
    )?;
    let out = data["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["id"].as_str()?.to_owned();
            song_from_yt_api_item(id, &item["snippet"])
        })
        .collect();
    Ok(out)
}

pub fn fetch_playlist_items(access_token: &str, playlist_id: &str) -> Result<Vec<Song>, String> {
    let data = api_get(
        access_token,
        "playlistItems",
        &[
            ("part", "snippet,contentDetails"),
            ("playlistId", playlist_id),
            ("maxResults", "50"),
        ],
    )?;
    let out = data["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["contentDetails"]["videoId"].as_str()?.to_owned();
            song_from_yt_api_item(id, &item["snippet"])
        })
        .collect();
    Ok(out)
}

pub fn rate_video(access_token: &str, video_id: &str, like: bool) -> Result<(), String> {
    let mut url = Url::parse(&format!("{YOUTUBE_API_BASE}/videos/rate"))
        .map_err(|e| format!("URL rate không hợp lệ: {e}"))?;
    url.query_pairs_mut()
        .append_pair("id", video_id)
        .append_pair("rating", if like { "like" } else { "none" });
    agent()
        .post(url.as_str())
        .header("Authorization", &format!("Bearer {access_token}"))
        .send_empty()
        .map_err(|e| format!("Không đồng bộ được lượt thích: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_s256_matches_rfc7636_test_vector() {
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            code_challenge_s256(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn reverse_client_id_scheme_and_redirect_parsing() {
        let cfg = OAuthConfig::new("1234567890-abcdefg.apps.googleusercontent.com").unwrap();
        assert_eq!(
            cfg.redirect_scheme().as_deref(),
            Some("com.googleusercontent.apps.1234567890-abcdefg")
        );
        assert_eq!(
            cfg.redirect_uri().as_deref(),
            Some("com.googleusercontent.apps.1234567890-abcdefg:/oauth2redirect")
        );
        assert!(OAuthConfig::new("invalid-id").is_none());

        let auth_url = build_authorize_url(
            &cfg.client_id,
            cfg.redirect_uri().as_deref().unwrap(),
            "state123",
            "challenge_abc",
        )
        .unwrap();
        assert!(auth_url.as_str().starts_with(GOOGLE_AUTH_URL));
        assert!(auth_url.as_str().contains("code_challenge_method=S256"));

        let ok = parse_redirect_callback(
            "com.googleusercontent.apps.1234567890-abcdefg:/oauth2redirect?state=state123&code=4/0AcodeXYZ",
            "com.googleusercontent.apps.1234567890-abcdefg",
            "state123",
        )
        .unwrap();
        assert_eq!(ok, "4/0AcodeXYZ");

        assert!(parse_redirect_callback(
            "com.googleusercontent.apps.1234567890-abcdefg:/oauth2redirect?state=wrong&code=abc",
            "com.googleusercontent.apps.1234567890-abcdefg",
            "state123",
        ).is_err());

        assert!(parse_redirect_callback(
            "com.googleusercontent.apps.1234567890-abcdefg:/oauth2redirect?error=access_denied",
            "com.googleusercontent.apps.1234567890-abcdefg",
            "state123",
        ).is_err());
    }

    #[test]
    fn firebase_default_uses_expected_scheme_and_scopes() {
        let cfg = OAuthConfig::firebase_default();
        assert_eq!(cfg.client_id, DEFAULT_ANDROID_CLIENT_ID);
        assert_eq!(
            cfg.redirect_scheme().as_deref(),
            Some("com.googleusercontent.apps.254750877725-3ku2fs1uooku9o35cqbe7miiuf9bdh08")
        );
        assert_eq!(
            cfg.redirect_uri().as_deref(),
            Some("com.googleusercontent.apps.254750877725-3ku2fs1uooku9o35cqbe7miiuf9bdh08:/oauth2redirect")
        );

        let url = build_firebase_google_authorize_url(
            &cfg.client_id,
            cfg.redirect_uri().as_deref().unwrap(),
            "state_firebase_1",
            "challenge_firebase_1",
        )
        .unwrap();
        let scope_param = url
            .query_pairs()
            .find_map(|(k, v)| (k == "scope").then(|| v.into_owned()));
        assert_eq!(scope_param.as_deref(), Some(FIREBASE_GOOGLE_SCOPES));
        assert_eq!(FIREBASE_GOOGLE_SCOPES, "openid email profile");
        assert!(!url.as_str().contains("youtube"));
    }

    #[test]
    fn pending_redirect_roundtrip_and_event_slot() {
        let _ = take_oauth_event();
        if let Ok(mut g) = PENDING_OAUTH.lock() {
            g.take();
        }
        assert!(complete_pending_redirect(
            "com.googleusercontent.apps.254750877725-3ku2fs1uooku9o35cqbe7miiuf9bdh08:/oauth2redirect?state=s&code=c"
        )
        .is_err());

        let cfg = OAuthConfig::firebase_default();
        let redirect_scheme = cfg.redirect_scheme().unwrap();
        let redirect_uri = cfg.redirect_uri().unwrap();
        if let Ok(mut g) = PENDING_OAUTH.lock() {
            *g = Some(PendingOAuthFlow {
                client_id: cfg.client_id.clone(),
                redirect_scheme: redirect_scheme.clone(),
                redirect_uri: redirect_uri.clone(),
                state: "expected_state_42".into(),
                code_verifier: "verifier_secret_42".into(),
            });
        }

        let payload = complete_pending_redirect(&format!(
            "{redirect_scheme}:/oauth2redirect?state=expected_state_42&code=4/0AuthCode42"
        ))
        .unwrap();
        assert_eq!(
            payload,
            GoogleRedirectPayload {
                client_id: cfg.client_id,
                code: "4/0AuthCode42".into(),
                code_verifier: "verifier_secret_42".into(),
                redirect_uri,
            }
        );

        if let Ok(mut ev) = OAUTH_EVENT.lock() {
            *ev = Some(Ok(payload.clone()));
        }
        assert_eq!(take_oauth_event(), Some(Ok(payload)));
        assert_eq!(take_oauth_event(), None);
    }
}
