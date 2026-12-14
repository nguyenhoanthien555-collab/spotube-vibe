#![allow(dead_code)]

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sora_mobile_core::{
    library::OnDeviceLibrary,
    listening::History,
    queue::Track,
    settings::Settings,
    sync::{
        CloudHistoryDoc, CloudLibraryDoc, CloudSettingsDoc, SCHEMA_VERSION, merge_history,
        merge_library, merge_settings, snapshot_history, snapshot_library, snapshot_settings,
    },
};
use std::{
    fs::{self, File},
    io,
    path::Path,
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

pub const DEFAULT_PROJECT_ID: &str = "sora-vibe-cloud";
pub const DEFAULT_API_KEY: &str = "AIzaSyCftqFqnVSWz99zExXDiXA_lP___ezAk6A";
pub const DEFAULT_ANDROID_OAUTH_CLIENT_ID: &str =
    "254750877725-3ku2fs1uooku9o35cqbe7miiuf9bdh08.apps.googleusercontent.com";

const IDENTITY_BASE: &str = "https://identitytoolkit.googleapis.com/v1";
const SECURE_TOKEN_URL: &str = "https://securetoken.googleapis.com/v1/token";
const MAX_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_DISPLAY_NAME_CHARS: usize = 80;

fn agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .max_redirects(2)
            .build()
            .into()
    });
    &AGENT
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoraCloudConfig {
    pub project_id: String,
    pub api_key: String,
    pub android_oauth_client_id: String,
}

impl Default for SoraCloudConfig {
    fn default() -> Self {
        Self {
            project_id: option_env!("SORA_FIREBASE_PROJECT_ID")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_PROJECT_ID)
                .to_owned(),
            api_key: option_env!("SORA_FIREBASE_API_KEY")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_API_KEY)
                .to_owned(),
            android_oauth_client_id: option_env!("SORA_GOOGLE_ANDROID_CLIENT_ID")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_ANDROID_OAUTH_CLIENT_ID)
                .to_owned(),
        }
    }
}

impl SoraCloudConfig {
    pub fn firestore_base_url(&self) -> String {
        format!(
            "https://firestore.googleapis.com/v1/projects/{}/databases/(default)/documents",
            self.project_id.trim()
        )
    }

    fn identity_url(&self, action: &str) -> Result<String, String> {
        let key = self.api_key.trim();
        if key.is_empty() {
            return Err("Thiếu cấu hình Firebase API Key.".into());
        }
        let mut url = Url::parse(&format!("{IDENTITY_BASE}/{action}"))
            .map_err(|e| format!("URL xác thực không hợp lệ: {e}"))?;
        url.query_pairs_mut().append_pair("key", key);
        Ok(url.into())
    }

    fn secure_token_url(&self) -> Result<String, String> {
        let key = self.api_key.trim();
        if key.is_empty() {
            return Err("Thiếu cấu hình Firebase API Key.".into());
        }
        let mut url = Url::parse(SECURE_TOKEN_URL)
            .map_err(|e| format!("URL gia hạn phiên không hợp lệ: {e}"))?;
        url.query_pairs_mut().append_pair("key", key);
        Ok(url.into())
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountProvider {
    #[default]
    Password,
    Google,
}

impl AccountProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Google => "google",
        }
    }

    fn from_str_lossy(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("google") {
            Self::Google
        } else {
            Self::Password
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct SoraAccountSession {
    pub uid: String,
    pub email: String,
    pub display_name: String,
    pub provider: AccountProvider,
    pub id_token: String,
    pub refresh_token: String,
    pub expires_at_unix: u64,
}

impl SoraAccountSession {
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        match File::open(path) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(path: &Path, session: Option<&Self>) -> io::Result<()> {
        let directory = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(file.as_file_mut(), &session)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub fn is_expired(&self) -> bool {
        self.id_token.trim().is_empty()
            || now_unix_secs().saturating_add(60) >= self.expires_at_unix
    }

    pub fn initial(&self) -> String {
        let source = if !self.display_name.trim().is_empty() {
            self.display_name.trim()
        } else if !self.email.trim().is_empty() {
            self.email.trim()
        } else {
            "S"
        };
        source
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_else(|| "S".into())
    }
}

#[derive(Clone, Debug)]
pub struct SyncResult {
    pub library: CloudLibraryDoc,
    pub history: CloudHistoryDoc,
    pub settings: CloudSettingsDoc,
    pub synced_at_unix: i64,
}

pub fn translate_firebase_error(raw: &str) -> String {
    let upper = raw.trim().to_ascii_uppercase();
    if upper.contains("EMAIL_EXISTS") {
        "Email này đã được đăng ký tài khoản Sora.".into()
    } else if upper.contains("INVALID_LOGIN_CREDENTIALS") {
        "Email hoặc mật khẩu không đúng.".into()
    } else if upper.contains("INVALID_PASSWORD") {
        "Mật khẩu không chính xác.".into()
    } else if upper.contains("EMAIL_NOT_FOUND") {
        "Không tìm thấy tài khoản nào ứng với email này.".into()
    } else if upper.contains("INVALID_EMAIL") {
        "Địa chỉ email không hợp lệ.".into()
    } else if upper.contains("WEAK_PASSWORD") {
        "Mật khẩu quá yếu (cần ít nhất 6 ký tự).".into()
    } else if upper.contains("TOO_MANY_ATTEMPTS_TRY_LATER") {
        "Bạn thử lại quá nhiều lần. Vui lòng đợi ít phút rồi thử lại.".into()
    } else if upper.contains("USER_DISABLED") {
        "Tài khoản này đã bị vô hiệu hóa.".into()
    } else if upper.contains("CREDENTIAL_TOO_OLD_LOGIN_AGAIN") {
        "Phiên đăng nhập đã cũ. Hãy đăng nhập lại trước khi thực hiện thao tác này.".into()
    } else if upper.contains("MISSING_EMAIL") {
        "Vui lòng nhập địa chỉ email.".into()
    } else if upper.contains("MISSING_PASSWORD") {
        "Vui lòng nhập mật khẩu.".into()
    } else if upper.contains("TOKEN_EXPIRED")
        || upper.contains("INVALID_ID_TOKEN")
        || upper.contains("INVALID_REFRESH_TOKEN")
        || upper.contains("INVALID_GRANT")
        || upper.contains("UNAUTHENTICATED")
    {
        "Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại.".into()
    } else if upper.contains("USER_NOT_FOUND") {
        "Tài khoản không tồn tại.".into()
    } else if upper.contains("INVALID_IDP_RESPONSE") {
        "Xác thực Google chưa được chấp nhận hoặc đã hết hạn.".into()
    } else if upper.contains("OPERATION_NOT_ALLOWED") {
        "Phương thức đăng nhập này chưa được bật.".into()
    } else if upper.contains("PERMISSION_DENIED") {
        "Không đủ quyền truy cập dữ liệu Sora Cloud.".into()
    } else {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            "Đã xảy ra lỗi không xác định từ Sora Cloud.".into()
        } else {
            format!("Lỗi Sora Cloud: {trimmed}")
        }
    }
}

pub fn parse_firebase_error(status: u16, body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body) {
        let code = value["error"]["message"]
            .as_str()
            .or_else(|| value["error_description"].as_str())
            .or_else(|| value["error"].as_str())
            .or_else(|| value["error"]["status"].as_str());
        if let Some(msg) = code.filter(|s| !s.trim().is_empty()) {
            return translate_firebase_error(msg);
        }
    }
    let trimmed = body.trim();
    if !trimmed.is_empty() && trimmed.len() <= 240 {
        return translate_firebase_error(trimmed);
    }
    format!("Máy chủ Sora Cloud trả mã lỗi HTTP {status}.")
}

fn read_body_string(mut resp: ureq::http::Response<ureq::Body>) -> Result<(u16, String), String> {
    let status = resp.status().as_u16();
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_to_vec()
        .map_err(|e| format!("Không đọc được phản hồi từ Sora Cloud: {e}"))?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

fn post_json_raw(url: &str, body: &Value) -> Result<(u16, String), String> {
    let resp = agent()
        .post(url)
        .send_json(body)
        .map_err(|e| format!("Không kết nối được tới Sora Cloud: {e}"))?;
    read_body_string(resp)
}

fn post_json(url: &str, body: &Value) -> Result<Value, String> {
    let (status, raw) = post_json_raw(url, body)?;
    if !(200..300).contains(&status) {
        return Err(parse_firebase_error(status, &raw));
    }
    serde_json::from_str(&raw).map_err(|e| format!("Phản hồi JSON từ Sora Cloud không hợp lệ: {e}"))
}

fn post_form(url: &str, pairs: &[(&str, &str)]) -> Result<Value, String> {
    let resp = agent()
        .post(url)
        .send_form(pairs.iter().copied())
        .map_err(|e| format!("Không kết nối được tới máy chủ xác thực: {e}"))?;
    let (status, raw) = read_body_string(resp)?;
    if !(200..300).contains(&status) {
        return Err(parse_firebase_error(status, &raw));
    }
    serde_json::from_str(&raw).map_err(|e| format!("Phản hồi gia hạn phiên không hợp lệ: {e}"))
}

fn validate_email(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_whitespace)
        || !trimmed
            .split_once('@')
            .is_some_and(|(local, domain)| !local.is_empty() && !domain.is_empty())
    {
        return Err("Địa chỉ email không hợp lệ.".into());
    }
    Ok(trimmed.to_owned())
}

fn validate_uid(uid: &str) -> Result<&str, String> {
    let clean = uid.trim();
    if clean.is_empty()
        || clean.len() > 128
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("Mã người dùng không hợp lệ.".into());
    }
    Ok(clean)
}

fn validate_section(section: &str) -> Result<&str, String> {
    match section {
        "library" | "history" | "settings" => Ok(section),
        _ => Err(format!("Mục đồng bộ không hợp lệ: {section}")),
    }
}

fn parse_expires_in(value: &Value) -> u64 {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        .filter(|&secs| secs > 0)
        .unwrap_or(3600)
}

fn parse_integer_field(field: &Value) -> Option<i64> {
    field["integerValue"]
        .as_str()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .or_else(|| field["integerValue"].as_i64())
}

fn fallback_display_name(email: &str, provider: AccountProvider) -> String {
    let prefix = email.split('@').next().unwrap_or("").trim();
    if !prefix.is_empty() {
        prefix.to_owned()
    } else if provider == AccountProvider::Google {
        "Tài khoản Google".into()
    } else {
        "Thành viên Sora".into()
    }
}

fn user_doc_url(cfg: &SoraCloudConfig, uid: &str) -> Result<String, String> {
    let uid = validate_uid(uid)?;
    Ok(format!("{}/users/{uid}", cfg.firestore_base_url()))
}

fn sync_doc_url(cfg: &SoraCloudConfig, uid: &str, section: &str) -> Result<String, String> {
    let uid = validate_uid(uid)?;
    let section = validate_section(section)?;
    Ok(format!(
        "{}/users/{uid}/sync/{section}",
        cfg.firestore_base_url()
    ))
}

fn firestore_get_raw(url: &str, id_token: &str) -> Result<Option<Value>, String> {
    let resp = agent()
        .get(url)
        .header("Authorization", &format!("Bearer {id_token}"))
        .call()
        .map_err(|e| format!("Không tải được dữ liệu từ Sora Cloud: {e}"))?;
    let (status, raw) = read_body_string(resp)?;
    if status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(parse_firebase_error(status, &raw));
    }
    let value = serde_json::from_str(&raw)
        .map_err(|e| format!("Dữ liệu Firestore không hợp lệ: {e}"))?;
    Ok(Some(value))
}

fn firestore_patch_raw(
    url: &str,
    id_token: &str,
    field_paths: &[&str],
    body: &Value,
) -> Result<(), String> {
    let mut parsed = Url::parse(url).map_err(|e| format!("URL Firestore không hợp lệ: {e}"))?;
    {
        let mut query = parsed.query_pairs_mut();
        for field in field_paths {
            query.append_pair("updateMask.fieldPaths", field);
        }
    }
    let resp = agent()
        .patch(parsed.as_str())
        .header("Authorization", &format!("Bearer {id_token}"))
        .send_json(body)
        .map_err(|e| format!("Không lưu được dữ liệu lên Sora Cloud: {e}"))?;
    let (status, raw) = read_body_string(resp)?;
    if !(200..300).contains(&status) {
        return Err(parse_firebase_error(status, &raw));
    }
    Ok(())
}

fn firestore_delete_ignore_404(url: &str, id_token: &str) -> Result<(), String> {
    let resp = agent()
        .delete(url)
        .header("Authorization", &format!("Bearer {id_token}"))
        .call()
        .map_err(|e| format!("Không xóa được dữ liệu Sora Cloud: {e}"))?;
    let (status, raw) = read_body_string(resp)?;
    if status == 404 || (200..300).contains(&status) {
        return Ok(());
    }
    Err(parse_firebase_error(status, &raw))
}

fn upsert_user_profile(cfg: &SoraCloudConfig, session: &SoraAccountSession) -> Result<(), String> {
    let url = user_doc_url(cfg, &session.uid)?;
    let updated_at = now_unix_secs().to_string();
    let body = json!({
        "fields": {
            "displayName": { "stringValue": session.display_name },
            "email": { "stringValue": session.email },
            "provider": { "stringValue": session.provider.as_str() },
            "updatedAt": { "integerValue": updated_at },
        }
    });
    firestore_patch_raw(
        &url,
        &session.id_token,
        &["displayName", "email", "provider", "updatedAt"],
        &body,
    )
}

fn sync_user_profile_on_sign_in(
    cfg: &SoraCloudConfig,
    session: &mut SoraAccountSession,
) -> Result<(), String> {
    let url = user_doc_url(cfg, &session.uid)?;
    match firestore_get_raw(&url, &session.id_token)? {
        Some(doc) => {
            if let Some(name) = doc["fields"]["displayName"]["stringValue"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                session.display_name = name.to_owned();
            }
            if session.email.is_empty()
                && let Some(email) = doc["fields"]["email"]["stringValue"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            {
                session.email = email.to_owned();
            }
            Ok(())
        }
        None => upsert_user_profile(cfg, session),
    }
}

pub fn sign_up_email(
    cfg: &SoraCloudConfig,
    email: &str,
    password: &str,
    display_name: &str,
) -> Result<SoraAccountSession, String> {
    let email = validate_email(email)?;
    if password.chars().count() < 6 {
        return Err("Mật khẩu phải có ít nhất 6 ký tự.".into());
    }
    let clean_name = display_name.trim();
    if clean_name.is_empty() {
        return Err("Vui lòng nhập tên hiển thị.".into());
    }
    if clean_name.chars().count() > MAX_DISPLAY_NAME_CHARS {
        return Err(format!(
            "Tên hiển thị tối đa {MAX_DISPLAY_NAME_CHARS} ký tự."
        ));
    }

    let sign_up_url = cfg.identity_url("accounts:signUp")?;
    let data = post_json(
        &sign_up_url,
        &json!({
            "email": email,
            "password": password,
            "returnSecureToken": true,
        }),
    )?;

    let uid = data["localId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Firebase không trả về mã người dùng.")?
        .to_owned();
    let mut id_token = data["idToken"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Firebase không trả về idToken.")?
        .to_owned();
    let mut refresh_token = data["refreshToken"].as_str().unwrap_or("").to_owned();
    let mut expires_in = parse_expires_in(&data["expiresIn"]);
    let resolved_email = data["email"].as_str().unwrap_or(&email).to_owned();

    let update_url = cfg.identity_url("accounts:update")?;
    let updated = post_json(
        &update_url,
        &json!({
            "idToken": id_token,
            "displayName": clean_name,
            "returnSecureToken": true,
        }),
    )?;
    if let Some(new_id) = updated["idToken"].as_str().filter(|s| !s.is_empty()) {
        id_token = new_id.to_owned();
    }
    if let Some(new_ref) = updated["refreshToken"].as_str().filter(|s| !s.is_empty()) {
        refresh_token = new_ref.to_owned();
    }
    if !updated["expiresIn"].is_null() {
        expires_in = parse_expires_in(&updated["expiresIn"]);
    }

    let session = SoraAccountSession {
        uid,
        email: resolved_email,
        display_name: clean_name.to_owned(),
        provider: AccountProvider::Password,
        id_token,
        refresh_token,
        expires_at_unix: now_unix_secs().saturating_add(expires_in),
    };
    upsert_user_profile(cfg, &session)?;
    Ok(session)
}

pub fn sign_in_email(
    cfg: &SoraCloudConfig,
    email: &str,
    password: &str,
) -> Result<SoraAccountSession, String> {
    let email = validate_email(email)?;
    if password.is_empty() {
        return Err("Vui lòng nhập mật khẩu.".into());
    }

    let url = cfg.identity_url("accounts:signInWithPassword")?;
    let data = post_json(
        &url,
        &json!({
            "email": email,
            "password": password,
            "returnSecureToken": true,
        }),
    )?;

    let uid = data["localId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Firebase không trả về mã người dùng.")?
        .to_owned();
    let id_token = data["idToken"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Firebase không trả về idToken.")?
        .to_owned();
    let refresh_token = data["refreshToken"].as_str().unwrap_or("").to_owned();
    let expires_in = parse_expires_in(&data["expiresIn"]);
    let resolved_email = data["email"].as_str().unwrap_or(&email).to_owned();
    let display_name = data["displayName"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| fallback_display_name(&resolved_email, AccountProvider::Password));

    let mut session = SoraAccountSession {
        uid,
        email: resolved_email,
        display_name,
        provider: AccountProvider::Password,
        id_token,
        refresh_token,
        expires_at_unix: now_unix_secs().saturating_add(expires_in),
    };
    sync_user_profile_on_sign_in(cfg, &mut session)?;
    Ok(session)
}

fn call_sign_in_with_idp(
    cfg: &SoraCloudConfig,
    token_field: &str,
    token_value: &str,
) -> Result<(u16, String), String> {
    let url = cfg.identity_url("accounts:signInWithIdp")?;
    let post_body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair(token_field, token_value)
        .append_pair("providerId", "google.com")
        .finish();
    post_json_raw(
        &url,
        &json!({
            "postBody": post_body,
            "requestUri": "http://localhost",
            "returnIdpCredential": true,
            "returnSecureToken": true,
        }),
    )
}

pub fn sign_in_google_tokens(
    cfg: &SoraCloudConfig,
    id_token: Option<&str>,
    access_token: Option<&str>,
) -> Result<SoraAccountSession, String> {
    let id_token = id_token.map(str::trim).filter(|s| !s.is_empty());
    let access_token = access_token.map(str::trim).filter(|s| !s.is_empty());
    if id_token.is_none() && access_token.is_none() {
        return Err("Thiếu token xác thực Google.".into());
    }

    let (status, raw) = match (id_token, access_token) {
        (Some(id_tok), Some(acc_tok)) => {
            let first = call_sign_in_with_idp(cfg, "id_token", id_tok)?;
            if (200..300).contains(&first.0) {
                first
            } else if first.1.contains("USER_DISABLED") || first.1.contains("TOO_MANY_ATTEMPTS") {
                first
            } else {
                // Retry with Google access_token if Firebase rejects the OAuth id_token audience.
                let fallback = call_sign_in_with_idp(cfg, "access_token", acc_tok)?;
                if (200..300).contains(&fallback.0) {
                    fallback
                } else {
                    first
                }
            }
        }
        (Some(id_tok), None) => call_sign_in_with_idp(cfg, "id_token", id_tok)?,
        (None, Some(acc_tok)) => call_sign_in_with_idp(cfg, "access_token", acc_tok)?,
        (None, None) => unreachable!(),
    };

    if !(200..300).contains(&status) {
        return Err(parse_firebase_error(status, &raw));
    }
    let data: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("Phản hồi đăng nhập Google không hợp lệ: {e}"))?;

    let uid = data["localId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Firebase không trả về mã người dùng Google.")?
        .to_owned();
    let fb_id_token = data["idToken"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Firebase không trả về phiên Sora.")?
        .to_owned();
    let refresh_token = data["refreshToken"].as_str().unwrap_or("").to_owned();
    let expires_in = parse_expires_in(&data["expiresIn"]);
    let email = data["email"].as_str().unwrap_or("").to_owned();
    let display_name = data["displayName"]
        .as_str()
        .or_else(|| data["fullName"].as_str())
        .or_else(|| data["firstName"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| fallback_display_name(&email, AccountProvider::Google));

    let mut session = SoraAccountSession {
        uid,
        email,
        display_name,
        provider: AccountProvider::Google,
        id_token: fb_id_token,
        refresh_token,
        expires_at_unix: now_unix_secs().saturating_add(expires_in),
    };
    sync_user_profile_on_sign_in(cfg, &mut session)?;
    Ok(session)
}

pub fn refresh_session(
    cfg: &SoraCloudConfig,
    session: &SoraAccountSession,
) -> Result<SoraAccountSession, String> {
    let refresh_tok = session.refresh_token.trim();
    if refresh_tok.is_empty() {
        return Err("Phiên đăng nhập thiếu refresh_token, vui lòng đăng nhập lại.".into());
    }
    let url = cfg.secure_token_url()?;
    let data = post_form(
        &url,
        &[("grant_type", "refresh_token"), ("refresh_token", refresh_tok)],
    )?;
    let new_id_token = data["id_token"]
        .as_str()
        .or_else(|| data["access_token"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or("Không nhận được id_token mới khi gia hạn phiên.")?
        .to_owned();
    let new_refresh_token = data["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(refresh_tok)
        .to_owned();
    let expires_in = parse_expires_in(&data["expires_in"]);

    let mut next = session.clone();
    if let Some(uid) = data["user_id"].as_str().filter(|s| !s.is_empty())
        && next.uid.is_empty()
    {
        next.uid = uid.to_owned();
    }
    next.id_token = new_id_token;
    next.refresh_token = new_refresh_token;
    next.expires_at_unix = now_unix_secs().saturating_add(expires_in);
    Ok(next)
}

pub fn send_password_reset(cfg: &SoraCloudConfig, email: &str) -> Result<(), String> {
    let email = validate_email(email)?;
    let url = cfg.identity_url("accounts:sendOobCode")?;
    let _ = post_json(
        &url,
        &json!({
            "requestType": "PASSWORD_RESET",
            "email": email,
        }),
    )?;
    Ok(())
}

pub fn update_display_name(
    cfg: &SoraCloudConfig,
    session: &mut SoraAccountSession,
    new_name: &str,
) -> Result<(), String> {
    let clean = new_name.trim();
    if clean.is_empty() {
        return Err("Tên hiển thị không được để trống.".into());
    }
    if clean.chars().count() > MAX_DISPLAY_NAME_CHARS {
        return Err(format!(
            "Tên hiển thị tối đa {MAX_DISPLAY_NAME_CHARS} ký tự."
        ));
    }
    if session.is_expired() && !session.refresh_token.trim().is_empty() {
        *session = refresh_session(cfg, session)?;
    }

    let url = cfg.identity_url("accounts:update")?;
    let data = post_json(
        &url,
        &json!({
            "idToken": session.id_token,
            "displayName": clean,
            "returnSecureToken": true,
        }),
    )?;
    if let Some(new_id) = data["idToken"].as_str().filter(|s| !s.is_empty()) {
        session.id_token = new_id.to_owned();
    }
    if let Some(new_ref) = data["refreshToken"].as_str().filter(|s| !s.is_empty()) {
        session.refresh_token = new_ref.to_owned();
    }
    if !data["expiresIn"].is_null() {
        let expires_in = parse_expires_in(&data["expiresIn"]);
        session.expires_at_unix = now_unix_secs().saturating_add(expires_in);
    }
    session.display_name = clean.to_owned();

    upsert_user_profile(cfg, session)?;
    Ok(())
}

pub fn delete_account(cfg: &SoraCloudConfig, session: &SoraAccountSession) -> Result<(), String> {
    let mut active = session.clone();
    if active.is_expired() && !active.refresh_token.trim().is_empty() {
        active = refresh_session(cfg, &active)?;
    }
    for section in ["library", "history", "settings"] {
        let url = sync_doc_url(cfg, &active.uid, section)?;
        firestore_delete_ignore_404(&url, &active.id_token)?;
    }
    let profile_url = user_doc_url(cfg, &active.uid)?;
    firestore_delete_ignore_404(&profile_url, &active.id_token)?;

    let delete_url = cfg.identity_url("accounts:delete")?;
    let _ = post_json(
        &delete_url,
        &json!({
            "idToken": active.id_token,
        }),
    )?;
    Ok(())
}

pub fn encode_sync_document<T: Serialize>(updated_at: i64, doc: &T) -> Result<Value, String> {
    let payload = serde_json::to_string(doc)
        .map_err(|e| format!("Không mã hóa được dữ liệu đồng bộ: {e}"))?;
    Ok(json!({
        "fields": {
            "schemaVersion": { "integerValue": SCHEMA_VERSION.to_string() },
            "updatedAt": { "integerValue": updated_at.to_string() },
            "payload": { "stringValue": payload },
        }
    }))
}

pub fn decode_sync_document<T: DeserializeOwned>(body: &Value) -> Result<(i64, T), String> {
    let fields = body
        .get("fields")
        .filter(|v| v.is_object())
        .ok_or("Tài liệu Firestore thiếu trường fields.")?;
    if let Some(version) = parse_integer_field(&fields["schemaVersion"])
        && version > i64::from(SCHEMA_VERSION)
    {
        return Err(
            "Dữ liệu Sora Cloud thuộc phiên bản mới hơn, hãy cập nhật ứng dụng Sora.".into(),
        );
    }
    let updated_at = parse_integer_field(&fields["updatedAt"]).unwrap_or(0);
    let payload = fields["payload"]["stringValue"]
        .as_str()
        .ok_or("Tài liệu đồng bộ thiếu payload.")?;
    let parsed = serde_json::from_str::<T>(payload)
        .map_err(|e| format!("Không giải mã được payload đồng bộ: {e}"))?;
    Ok((updated_at, parsed))
}

pub fn pull_sync_section<T: DeserializeOwned>(
    cfg: &SoraCloudConfig,
    id_token: &str,
    uid: &str,
    section: &str,
) -> Result<Option<(i64, T)>, String> {
    let url = sync_doc_url(cfg, uid, section)?;
    let Some(doc) = firestore_get_raw(&url, id_token)? else {
        return Ok(None);
    };
    decode_sync_document(&doc).map(Some)
}

pub fn push_sync_section<T: Serialize>(
    cfg: &SoraCloudConfig,
    id_token: &str,
    uid: &str,
    section: &str,
    updated_at: i64,
    doc: &T,
) -> Result<(), String> {
    let url = sync_doc_url(cfg, uid, section)?;
    let body = encode_sync_document(updated_at, doc)?;
    firestore_patch_raw(
        &url,
        id_token,
        &["schemaVersion", "updatedAt", "payload"],
        &body,
    )
}

fn library_content_eq(a: &CloudLibraryDoc, b: &CloudLibraryDoc) -> bool {
    a.liked == b.liked
        && a.playlists == b.playlists
        && a.saved_albums == b.saved_albums
        && a.saved_artists == b.saved_artists
        && a.home_picks == b.home_picks
        && a.home_featured == b.home_featured
        && a.home_updated_at == b.home_updated_at
}

fn history_content_eq(a: &CloudHistoryDoc, b: &CloudHistoryDoc) -> bool {
    a.recent == b.recent && a.sessions == b.sessions
}

pub fn sync_account_data(
    cfg: &SoraCloudConfig,
    session: &mut SoraAccountSession,
    local_library: &mut OnDeviceLibrary,
    local_recent: &mut Vec<Track>,
    local_history: &mut History,
    local_settings: &mut Settings,
    local_endless: &mut bool,
    local_updated_at: i64,
) -> Result<SyncResult, String> {
    if session.is_expired() && !session.refresh_token.trim().is_empty() {
        *session = refresh_session(cfg, session)?;
    }

    let now = now_unix_secs() as i64;
    let id_token = session.id_token.clone();
    let uid = session.uid.clone();

    let remote_lib: Option<(i64, CloudLibraryDoc)> =
        pull_sync_section(cfg, &id_token, &uid, "library")?;
    let merged_lib = match remote_lib {
        Some((remote_ts, mut remote_doc)) => {
            if remote_doc.updated_at == 0 {
                remote_doc.updated_at = remote_ts;
            }
            let merged = merge_library(local_library, local_updated_at, &remote_doc);
            if !library_content_eq(&merged, &remote_doc) {
                let mut push_doc = merged.clone();
                push_doc.updated_at = now.max(merged.updated_at);
                push_sync_section(cfg, &id_token, &uid, "library", push_doc.updated_at, &push_doc)?;
                push_doc
            } else {
                merged
            }
        }
        None => {
            let snap = snapshot_library(local_library, now.max(local_updated_at));
            push_sync_section(cfg, &id_token, &uid, "library", snap.updated_at, &snap)?;
            snap
        }
    };

    let remote_hist: Option<(i64, CloudHistoryDoc)> =
        pull_sync_section(cfg, &id_token, &uid, "history")?;
    let merged_hist = match remote_hist {
        Some((remote_ts, mut remote_doc)) => {
            if remote_doc.updated_at == 0 {
                remote_doc.updated_at = remote_ts;
            }
            let merged = merge_history(local_recent, local_history, local_updated_at, &remote_doc);
            if !history_content_eq(&merged, &remote_doc) {
                let mut push_doc = merged.clone();
                push_doc.updated_at = now.max(merged.updated_at);
                push_sync_section(cfg, &id_token, &uid, "history", push_doc.updated_at, &push_doc)?;
                push_doc
            } else {
                merged
            }
        }
        None => {
            let snap = snapshot_history(local_recent, local_history, now.max(local_updated_at));
            push_sync_section(cfg, &id_token, &uid, "history", snap.updated_at, &snap)?;
            snap
        }
    };

    let remote_settings: Option<(i64, CloudSettingsDoc)> =
        pull_sync_section(cfg, &id_token, &uid, "settings")?;
    let merged_settings = match remote_settings {
        Some((remote_ts, mut remote_doc)) => {
            if remote_doc.updated_at == 0 {
                remote_doc.updated_at = remote_ts;
            }
            let merged =
                merge_settings(local_settings, local_endless, local_updated_at, &remote_doc);
            if local_updated_at > remote_doc.updated_at {
                push_sync_section(
                    cfg,
                    &id_token,
                    &uid,
                    "settings",
                    merged.updated_at,
                    &merged,
                )?;
            }
            merged
        }
        None => {
            let snap = snapshot_settings(local_settings, *local_endless, now.max(local_updated_at));
            push_sync_section(cfg, &id_token, &uid, "settings", snap.updated_at, &snap)?;
            snap
        }
    };

    Ok(SyncResult {
        library: merged_lib,
        history: merged_hist,
        settings: merged_settings,
        synced_at_unix: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sora_mobile_core::library::{LocalPlaylist, SavedCollection};
    use sora_mobile_core::lyrics::TranslationMode;

    #[test]
    fn default_config_uses_sora_vibe_cloud_constants() {
        let cfg = SoraCloudConfig::default();
        assert_eq!(cfg.project_id, DEFAULT_PROJECT_ID);
        assert_eq!(cfg.api_key, DEFAULT_API_KEY);
        assert_eq!(cfg.android_oauth_client_id, DEFAULT_ANDROID_OAUTH_CLIENT_ID);
        assert!(
            cfg.firestore_base_url()
                .contains("/projects/sora-vibe-cloud/databases/(default)/documents")
        );
    }

    #[test]
    fn translates_known_firebase_errors_to_vietnamese() {
        assert!(translate_firebase_error("EMAIL_EXISTS").contains("đăng ký"));
        assert!(translate_firebase_error("INVALID_LOGIN_CREDENTIALS").contains("không đúng"));
        assert!(translate_firebase_error("INVALID_PASSWORD").contains("không chính xác"));
        assert!(translate_firebase_error("EMAIL_NOT_FOUND").contains("Không tìm thấy"));
        assert!(translate_firebase_error("INVALID_EMAIL").contains("không hợp lệ"));
        assert!(
            translate_firebase_error("WEAK_PASSWORD : Password should be at least 6 characters")
                .contains("6 ký tự")
        );
        assert!(translate_firebase_error("TOO_MANY_ATTEMPTS_TRY_LATER").contains("quá nhiều lần"));
        assert!(translate_firebase_error("USER_DISABLED").contains("vô hiệu hóa"));
        assert!(translate_firebase_error("CREDENTIAL_TOO_OLD_LOGIN_AGAIN").contains("đăng nhập lại"));

        let parsed = parse_firebase_error(
            400,
            r#"{"error":{"code":400,"message":"EMAIL_EXISTS","errors":[]}}"#,
        );
        assert!(parsed.contains("đăng ký"));
    }

    #[test]
    fn account_session_persists_atomically_and_checks_expiration() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sora_account.json");
        assert_eq!(SoraAccountSession::read(&path).unwrap(), None);

        let now = now_unix_secs();
        let session = SoraAccountSession {
            uid: "uid_abc123".into(),
            email: "user@example.com".into(),
            display_name: "Sora Listener".into(),
            provider: AccountProvider::Google,
            id_token: "id_tok_xyz".into(),
            refresh_token: "ref_tok_xyz".into(),
            expires_at_unix: now + 3600,
        };
        assert!(!session.is_expired());
        assert_eq!(session.initial(), "S");
        assert_eq!(serde_json::to_value(session.provider).unwrap(), "google");
        assert_eq!(
            serde_json::to_value(AccountProvider::Password).unwrap(),
            "password"
        );

        SoraAccountSession::save(&path, Some(&session)).unwrap();
        let restored = SoraAccountSession::read(&path).unwrap().unwrap();
        assert_eq!(restored, session);

        let expiring_soon = SoraAccountSession {
            expires_at_unix: now + 30,
            ..session.clone()
        };
        assert!(expiring_soon.is_expired());

        SoraAccountSession::save(&path, None).unwrap();
        assert_eq!(SoraAccountSession::read(&path).unwrap(), None);
    }

    #[test]
    fn firestore_sync_document_roundtrip_preserves_schema_and_payload() {
        let lib_doc = CloudLibraryDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 1_734_100_123,
            liked: vec![Track {
                id: "dQw4w9WgXcQ".into(),
                title: "Never Gonna Give You Up".into(),
                artist: "Rick Astley".into(),
                album: "Whenever You Need Somebody".into(),
                duration: 213,
                thumbnail: "https://example.com/art.jpg".into(),
                source: "ytm-direct".into(),
                path: None,
                lyrics: None,
            }],
            playlists: vec![LocalPlaylist {
                id: "mobpl_01".into(),
                title: "Late Night".into(),
                tracks: vec![],
            }],
            saved_albums: vec![SavedCollection {
                id: "MPREb_1".into(),
                title: "Album".into(),
                subtitle: "Artist".into(),
                thumbnail: String::new(),
            }],
            saved_artists: vec![],
            ..Default::default()
        };

        let encoded = encode_sync_document(lib_doc.updated_at, &lib_doc).unwrap();
        assert_eq!(encoded["fields"]["schemaVersion"]["integerValue"], "1");
        assert_eq!(
            encoded["fields"]["updatedAt"]["integerValue"],
            "1734100123"
        );
        assert!(encoded["fields"]["payload"]["stringValue"].is_string());

        let (ts, decoded): (i64, CloudLibraryDoc) = decode_sync_document(&encoded).unwrap();
        assert_eq!(ts, 1_734_100_123);
        assert_eq!(decoded, lib_doc);

        let settings_doc = CloudSettingsDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 555,
            theme: "sakura".into(),
            lyrics_translation: TranslationMode::Vi,
            endless: false,
            ..Default::default()
        };
        let encoded_settings = encode_sync_document(555, &settings_doc).unwrap();
        let (ts_s, decoded_settings): (i64, CloudSettingsDoc) =
            decode_sync_document(&encoded_settings).unwrap();
        assert_eq!(ts_s, 555);
        assert_eq!(decoded_settings, settings_doc);

        let future_doc = json!({
            "fields": {
                "schemaVersion": { "integerValue": "99" },
                "updatedAt": { "integerValue": "1" },
                "payload": { "stringValue": "{}" }
            }
        });
        assert!(decode_sync_document::<CloudLibraryDoc>(&future_doc).is_err());
    }
}
