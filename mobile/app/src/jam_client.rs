#![allow(dead_code)]

//! Firebase REST Keep-Alive client for Sora Jam (no login required).
//!
//! Uses project `sora-vibe-cloud` and matches deployed `firestore.rules`:
//! - `/jam_meta/guest_counter` (atomic `nextSeq` +1 transform -> `User-00000`)
//! - `/jam_rooms/{roomCode}`
//! - `/jam_rooms/{roomCode}/members/{memberUid}`

use crate::sora_cloud::{DEFAULT_API_KEY, DEFAULT_PROJECT_ID, parse_firebase_error};
use serde_json::{Value, json};
use sora_mobile_core::jam::{
    ClockSync, GuestSession, JamMember, JamPermissions, JamReaction, JamRole, JamRoom, JamState,
    MAX_STATE_JSON_BYTES, clamp_display_name, clamp_room_name, format_guest_name,
    generate_room_code, is_valid_room_code, make_reaction_id, normalize_room_code,
};
use std::{
    path::Path,
    sync::LazyLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use url::Url;

const IDENTITY_BASE: &str = "https://identitytoolkit.googleapis.com/v1";
const SECURE_TOKEN_URL: &str = "https://securetoken.googleapis.com/v1/token";
const FIRESTORE_ORIGIN: &str = "https://firestore.googleapis.com";
const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const GUEST_FILE_NAME: &str = "jam_guest.json";
const COUNTER_DOC_SUBPATH: &str = "jam_meta/guest_counter";
const PLATFORM_MOBILE: &str = "mobile";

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

pub fn local_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

fn local_now_secs() -> i64 {
    local_now_ms() / 1000
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JamConfig {
    pub project_id: String,
    pub api_key: String,
}

impl Default for JamConfig {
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
        }
    }
}

impl JamConfig {
    pub fn firestore_base_url(&self) -> String {
        format!(
            "{FIRESTORE_ORIGIN}/v1/projects/{}/databases/(default)/documents",
            self.project_id.trim()
        )
    }

    fn firestore_batch_get_url(&self) -> String {
        format!("{}:batchGet", self.firestore_base_url())
    }

    fn firestore_commit_url(&self) -> String {
        format!("{}:commit", self.firestore_base_url())
    }

    fn doc_full_name(&self, doc_subpath: &str) -> String {
        format!(
            "projects/{}/databases/(default)/documents/{doc_subpath}",
            self.project_id.trim()
        )
    }

    fn counter_doc_name(&self) -> String {
        format!(
            "projects/{}/databases/(default)/documents/{COUNTER_DOC_SUBPATH}",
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

/// Active caller identity (either a signed-in Sora Cloud user or an anonymous guest).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JamIdentity {
    pub uid: String,
    pub id_token: String,
    pub display_name: String,
    pub avatar: String,
}

struct HttpReply {
    status: u16,
    body: String,
    date_header: Option<String>,
}

fn read_reply(mut resp: ureq::http::Response<ureq::Body>) -> Result<HttpReply, String> {
    let status = resp.status().as_u16();
    let date_header = resp
        .headers()
        .get("date")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = resp
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_to_vec()
        .map_err(|e| format!("Không đọc được phản hồi Sora Jam: {e}"))?;
    Ok(HttpReply {
        status,
        body: String::from_utf8_lossy(&bytes).into_owned(),
        date_header,
    })
}

fn parse_expires_in(value: &Value) -> i64 {
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        .filter(|&secs| secs > 0)
        .unwrap_or(3600)
}

fn parse_int_field(field: &Value) -> i64 {
    field["integerValue"]
        .as_str()
        .and_then(|s| s.trim().parse::<i64>().ok())
        .or_else(|| field["integerValue"].as_i64())
        .unwrap_or(0)
}

fn parse_u64_field(field: &Value, fallback: u64) -> u64 {
    field["integerValue"]
        .as_str()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .or_else(|| field["integerValue"].as_u64())
        .unwrap_or(fallback)
}

fn validate_room_code(code: &str) -> Result<String, String> {
    let normalized = normalize_room_code(code);
    if !is_valid_room_code(&normalized) {
        return Err("Mã phòng phải gồm 6 ký tự chữ in hoa hoặc số (không có 0/O/1/I).".into());
    }
    Ok(normalized)
}

fn validate_uid(uid: &str) -> Result<&str, String> {
    let clean = uid.trim();
    if clean.is_empty()
        || clean.len() > 128
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("Mã thành viên không hợp lệ.".into());
    }
    Ok(clean)
}

fn room_doc_url(cfg: &JamConfig, room_code: &str) -> String {
    format!("{}/jam_rooms/{room_code}", cfg.firestore_base_url())
}

fn members_col_url(cfg: &JamConfig, room_code: &str) -> String {
    format!("{}/jam_rooms/{room_code}/members", cfg.firestore_base_url())
}

fn member_doc_url(cfg: &JamConfig, room_code: &str, uid: &str) -> Result<String, String> {
    let clean = validate_uid(uid)?;
    Ok(format!("{}/{clean}", members_col_url(cfg, room_code)))
}

fn patch_fields(
    url: &str,
    id_token: &str,
    field_paths: &[&str],
    body: &Value,
) -> Result<HttpReply, String> {
    patch_fields_if_update_time(url, id_token, field_paths, None, body)
}

fn patch_fields_if_update_time(
    url: &str,
    id_token: &str,
    field_paths: &[&str],
    update_time: Option<&str>,
    body: &Value,
) -> Result<HttpReply, String> {
    let mut parsed = Url::parse(url).map_err(|e| format!("URL Firestore không hợp lệ: {e}"))?;
    {
        let mut qp = parsed.query_pairs_mut();
        for path in field_paths {
            qp.append_pair("updateMask.fieldPaths", path);
        }
        if let Some(ut) = update_time.filter(|s| !s.trim().is_empty()) {
            qp.append_pair("currentDocument.updateTime", ut);
        }
    }
    let resp = agent()
        .patch(parsed.as_str())
        .header("Authorization", &format!("Bearer {id_token}"))
        .send_json(body)
        .map_err(|e| format!("Không lưu được dữ liệu Sora Jam: {e}"))?;
    read_reply(resp)
}

fn get_doc(url: &str, id_token: &str) -> Result<(Option<Value>, Option<String>), String> {
    let resp = agent()
        .get(url)
        .header("Authorization", &format!("Bearer {id_token}"))
        .call()
        .map_err(|e| format!("Không tải được dữ liệu Sora Jam: {e}"))?;
    let reply = read_reply(resp)?;
    if reply.status == 404 {
        return Ok((None, reply.date_header));
    }
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    let parsed: Value = serde_json::from_str(&reply.body)
        .map_err(|e| format!("Dữ liệu Firestore phòng Jam không hợp lệ: {e}"))?;
    Ok((Some(parsed), reply.date_header))
}

fn delete_ignore_404(url: &str, id_token: &str) -> Result<(), String> {
    let resp = agent()
        .delete(url)
        .header("Authorization", &format!("Bearer {id_token}"))
        .call()
        .map_err(|e| format!("Không xóa được dữ liệu Sora Jam: {e}"))?;
    let reply = read_reply(resp)?;
    if reply.status == 404 || (200..300).contains(&reply.status) {
        Ok(())
    } else {
        Err(parse_firebase_error(reply.status, &reply.body))
    }
}

fn decode_member_doc(doc: &Value) -> Option<JamMember> {
    let fields = doc.get("fields")?.as_object()?;
    let uid = fields.get("uid")?.get("stringValue")?.as_str()?.to_owned();
    let display_name = fields
        .get("displayName")
        .and_then(|v| v["stringValue"].as_str())
        .unwrap_or("Khách")
        .to_owned();
    let role_id = fields
        .get("roleId")
        .and_then(|v| v["stringValue"].as_str())
        .unwrap_or("member")
        .to_owned();
    let joined_at_ms = fields.get("joinedAtMs").map_or(0, parse_int_field);
    let last_seen_ms = fields.get("lastSeenMs").map_or(0, parse_int_field);
    let platform = fields
        .get("platform")
        .and_then(|v| v["stringValue"].as_str())
        .unwrap_or(PLATFORM_MOBILE)
        .to_owned();
    Some(JamMember {
        uid,
        display_name,
        role_id,
        joined_at_ms,
        last_seen_ms,
        platform,
    })
}

fn decode_room_doc(doc: &Value, members: Vec<JamMember>) -> Result<JamRoom, String> {
    let fields = doc
        .get("fields")
        .filter(|v| v.is_object())
        .ok_or("Dữ liệu phòng Jam thiếu fields.")?;
    let room_code = fields["roomCode"]["stringValue"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let name = fields["name"]["stringValue"]
        .as_str()
        .unwrap_or("Phòng nghe chung")
        .to_owned();
    let host_uid = fields["hostUid"]["stringValue"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let revision = parse_u64_field(&fields["revision"], 1).max(1);
    let created_at_ms = parse_int_field(&fields["createdAtMs"]);
    let updated_at_ms = parse_int_field(&fields["updatedAtMs"]);
    let state_json = fields["stateJson"]["stringValue"].as_str().unwrap_or("");
    let state = JamState::from_state_json(state_json)?;
    Ok(JamRoom {
        room_code,
        name,
        host_uid,
        revision,
        created_at_ms,
        updated_at_ms,
        state,
        members,
    })
}

fn encode_room_fields(
    room_code: &str,
    name: &str,
    host_uid: &str,
    revision: u64,
    created_at_ms: i64,
    updated_at_ms: i64,
    state: &JamState,
) -> Result<Value, String> {
    let state_json = state.to_state_json()?;
    if state_json.len() > MAX_STATE_JSON_BYTES {
        return Err("Trạng thái phòng Jam quá lớn.".into());
    }
    Ok(json!({
        "fields": {
            "roomCode": { "stringValue": room_code },
            "name": { "stringValue": clamp_room_name(name) },
            "hostUid": { "stringValue": host_uid },
            "revision": { "integerValue": revision.max(1).to_string() },
            "createdAtMs": { "integerValue": created_at_ms.max(0).to_string() },
            "updatedAtMs": { "integerValue": updated_at_ms.max(0).to_string() },
            "stateJson": { "stringValue": state_json },
        }
    }))
}

fn encode_member_fields(member: &JamMember) -> Value {
    let platform = if member.platform == "pc" {
        "pc"
    } else {
        PLATFORM_MOBILE
    };
    json!({
        "fields": {
            "uid": { "stringValue": member.uid },
            "displayName": { "stringValue": clamp_display_name(&member.display_name, "Khách") },
            "roleId": { "stringValue": member.role_id.chars().take(32).collect::<String>() },
            "joinedAtMs": { "integerValue": member.joined_at_ms.max(0).to_string() },
            "lastSeenMs": { "integerValue": member.last_seen_ms.max(0).to_string() },
            "platform": { "stringValue": platform },
        }
    })
}

fn list_members(cfg: &JamConfig, id_token: &str, room_code: &str) -> Result<Vec<JamMember>, String> {
    let url = format!("{}?pageSize=100", members_col_url(cfg, room_code));
    let (doc_opt, _) = get_doc(&url, id_token)?;
    let Some(doc) = doc_opt else {
        return Ok(Vec::new());
    };
    let mut members: Vec<JamMember> = doc["documents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(decode_member_doc)
        .collect();
    members.sort_by_key(|m| m.joined_at_ms);
    Ok(members)
}

/// Fetches a Firestore document via `:batchGet` along with microsecond `readTime` and client RTT bounds.
pub fn batch_get_doc(
    cfg: &JamConfig,
    id_token: &str,
    doc_subpath: &str,
) -> Result<(Option<Value>, Option<String>, i64, i64), String> {
    let url = cfg.firestore_batch_get_url();
    let full_name = cfg.doc_full_name(doc_subpath);
    let send_ms = local_now_ms();
    let resp = agent()
        .post(&url)
        .header("Authorization", &format!("Bearer {id_token}"))
        .send_json(&json!({ "documents": [full_name] }))
        .map_err(|e| format!("Không tải được dữ liệu Sora Jam: {e}"))?;
    let recv_ms = local_now_ms();
    let reply = read_reply(resp)?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    let items: Vec<Value> = serde_json::from_str(&reply.body)
        .map_err(|e| format!("Dữ liệu batchGet Sora Jam không hợp lệ: {e}"))?;
    let first = items.into_iter().next().unwrap_or(Value::Null);
    let read_time = first["readTime"].as_str().map(str::to_owned);
    let found = first.get("found").filter(|v| v.is_object()).cloned();
    Ok((found, read_time, send_ms, recv_ms))
}

/// Calibrates `clock` using 4 warm `:batchGet` microsecond `readTime` probes against Firestore (lowest RTT wins),
/// falling back to coarse HTTP `Date` headers only if `:batchGet` is unavailable.
pub fn calibrate_clock(cfg: &JamConfig, id_token: &str, clock: &mut ClockSync) -> Result<(), String> {
    let mut best_precise: Option<(u64, i64, i64, String)> = None;
    if !id_token.trim().is_empty() {
        for _ in 0..4 {
            if let Ok((_, Some(read_time), send_ms, recv_ms)) =
                batch_get_doc(cfg, id_token, COUNTER_DOC_SUBPATH)
            {
                let rtt = (recv_ms - send_ms).max(0) as u64;
                if best_precise
                    .as_ref()
                    .is_none_or(|(best_rtt, ..)| rtt < *best_rtt)
                {
                    best_precise = Some((rtt, send_ms, recv_ms, read_time));
                }
            }
        }
    }
    if let Some((_, send_ms, recv_ms, read_time)) = best_precise {
        let mut fresh = ClockSync::default();
        if fresh.update_from_rfc3339(send_ms, recv_ms, &read_time) {
            *clock = fresh;
            return Ok(());
        }
    }

    let mut best: Option<(u64, i64, i64, String)> = None;
    for _ in 0..2 {
        let send_ms = local_now_ms();
        let Ok(resp) = agent().get(FIRESTORE_ORIGIN).call() else {
            continue;
        };
        let recv_ms = local_now_ms();
        if let Some(date) = resp
            .headers()
            .get("date")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
        {
            let rtt = (recv_ms - send_ms).max(0) as u64;
            if best.as_ref().is_none_or(|(best_rtt, ..)| rtt < *best_rtt) {
                best = Some((rtt, send_ms, recv_ms, date));
            }
        }
    }
    let Some((_, send_ms, recv_ms, date)) = best else {
        return Err("Không lấy được mốc giờ máy chủ từ Firebase.".into());
    };
    if clock.update_from_server_date(send_ms, recv_ms, &date) {
        Ok(())
    } else {
        Err("Mốc giờ HTTP Date từ Firebase không hợp lệ.".into())
    }
}

/// Signs in anonymously via Firebase Identity Toolkit.
pub fn sign_in_anonymous(cfg: &JamConfig) -> Result<(String, String, String, i64), String> {
    let url = cfg.identity_url("accounts:signUp")?;
    let resp = agent()
        .post(&url)
        .send_json(&json!({ "returnSecureToken": true }))
        .map_err(|e| format!("Không kết nối được Firebase Auth cho Sora Jam: {e}"))?;
    let reply = read_reply(resp)?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    let data: Value = serde_json::from_str(&reply.body)
        .map_err(|e| format!("Phản hồi đăng nhập ẩn danh không hợp lệ: {e}"))?;
    let uid = data["localId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Firebase không trả về UID ẩn danh.")?
        .to_owned();
    let id_token = data["idToken"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Firebase không trả về idToken ẩn danh.")?
        .to_owned();
    let refresh_token = data["refreshToken"].as_str().unwrap_or("").to_owned();
    let expires_at = local_now_secs().saturating_add(parse_expires_in(&data["expiresIn"]));
    Ok((uid, id_token, refresh_token, expires_at))
}

/// Refreshes an existing anonymous guest session token.
pub fn refresh_guest_session(
    cfg: &JamConfig,
    session: &GuestSession,
) -> Result<GuestSession, String> {
    let refresh_tok = session.refresh_token.trim();
    if refresh_tok.is_empty() {
        return Err("Phiên khách thiếu refresh_token.".into());
    }
    let url = cfg.secure_token_url()?;
    let resp = agent()
        .post(&url)
        .send_form([("grant_type", "refresh_token"), ("refresh_token", refresh_tok)])
        .map_err(|e| format!("Không gia hạn được phiên khách Sora Jam: {e}"))?;
    let reply = read_reply(resp)?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    let data: Value = serde_json::from_str(&reply.body)
        .map_err(|e| format!("Phản hồi gia hạn phiên khách không hợp lệ: {e}"))?;
    let id_token = data["id_token"]
        .as_str()
        .or_else(|| data["access_token"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or("Không nhận được id_token mới cho phiên khách.")?
        .to_owned();
    let refresh_token = data["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(refresh_tok)
        .to_owned();
    let expires_at = local_now_secs().saturating_add(parse_expires_in(&data["expires_in"]));
    let mut next = session.clone();
    next.id_token = id_token;
    next.refresh_token = refresh_token;
    next.expires_at = expires_at;
    Ok(next)
}

/// Atomically increments `/jam_meta/guest_counter.nextSeq` by 1 and returns `User-{seq:05}`.
pub fn allocate_guest_name(cfg: &JamConfig, id_token: &str) -> Result<String, String> {
    let commit_url = cfg.firestore_commit_url();
    let doc_name = cfg.counter_doc_name();
    let body = json!({
        "writes": [
            {
                "transform": {
                    "document": doc_name,
                    "fieldTransforms": [
                        {
                            "fieldPath": "nextSeq",
                            "increment": { "integerValue": "1" }
                        }
                    ]
                }
            }
        ]
    });

    let mut last_err = String::from("Không cấp được tên khách tự động.");
    for attempt in 0..3 {
        let resp = agent()
            .post(&commit_url)
            .header("Authorization", &format!("Bearer {id_token}"))
            .send_json(&body)
            .map_err(|e| format!("Không kết nối được bộ đếm khách Sora Jam: {e}"))?;
        let reply = read_reply(resp)?;
        if (200..300).contains(&reply.status) {
            let data: Value = serde_json::from_str(&reply.body)
                .map_err(|e| format!("Phản hồi bộ đếm khách không hợp lệ: {e}"))?;
            let new_val = data
                .pointer("/writeResults/0/transformResults/0/integerValue")
                .and_then(|v| {
                    v.as_str()
                        .and_then(|s| s.parse::<u64>().ok())
                        .or_else(|| v.as_u64())
                })
                .ok_or("Bộ đếm khách không trả về nextSeq.")?;
            let seq = new_val.saturating_sub(1);
            return Ok(format_guest_name(seq));
        }
        last_err = parse_firebase_error(reply.status, &reply.body);
        if reply.status != 409 && reply.status != 503 {
            break;
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_millis(120 * (attempt as u64 + 1)));
        }
    }
    Err(last_err)
}

/// Loads, refreshes, or creates and persists `{data_dir}/jam_guest.json` (`User-00000`, ...).
pub fn ensure_guest_session(cfg: &JamConfig, data_dir: &Path) -> Result<GuestSession, String> {
    let path = data_dir.join(GUEST_FILE_NAME);
    if let Ok(Some(mut existing)) = GuestSession::read(&path)
        && !existing.uid.trim().is_empty()
        && !existing.guest_name.trim().is_empty()
    {
        if existing.is_expired(local_now_secs()) {
            match refresh_guest_session(cfg, &existing) {
                Ok(refreshed) => {
                    existing = refreshed;
                    let _ = existing.save(&path);
                    return Ok(existing);
                }
                Err(err) => {
                    let permanent_auth_fail = err.contains("hết hạn")
                        || err.contains("vô hiệu hóa")
                        || err.contains("không tồn tại");
                    if !permanent_auth_fail {
                        return Err(err);
                    }
                }
            }
        } else {
            return Ok(existing);
        }
    }

    let (uid, id_token, refresh_token, expires_at) = sign_in_anonymous(cfg)?;
    let guest_name = allocate_guest_name(cfg, &id_token)?;
    let session = GuestSession {
        uid,
        id_token,
        refresh_token,
        expires_at,
        guest_name,
    };
    let _ = session.save(&path);
    Ok(session)
}

/// Creates a new Sora Jam room with a fresh 6-char room code and joins the caller as `host`.
pub fn create_room(
    cfg: &JamConfig,
    identity: &JamIdentity,
    room_name: &str,
    session_id: &str,
    clock: &mut ClockSync,
) -> Result<JamRoom, String> {
    if clock.needs_resync(local_now_ms()) {
        let _ = calibrate_clock(cfg, &identity.id_token, clock);
    }
    let now_server = clock.server_now_ms(local_now_ms()).max(0);
    let clean_name = clamp_room_name(room_name);
    let mut state = JamState::default();
    state.set_member_session(&identity.uid, session_id, PLATFORM_MOBILE, now_server);
    if !identity.avatar.trim().is_empty() {
        state.set_member_avatar(&identity.uid, &identity.avatar);
    }

    let mut chosen_code = None;
    let mut last_err = String::from("Không tạo được phòng Sora Jam.");
    for _ in 0..5 {
        let code = generate_room_code();
        let create_url = format!("{}/jam_rooms?documentId={code}", cfg.firestore_base_url());
        let body = encode_room_fields(
            &code,
            &clean_name,
            &identity.uid,
            1,
            now_server,
            now_server,
            &state,
        )?;
        let resp = agent()
            .post(&create_url)
            .header("Authorization", &format!("Bearer {}", identity.id_token))
            .send_json(&body)
            .map_err(|e| format!("Không tạo được phòng Sora Jam: {e}"))?;
        let reply = read_reply(resp)?;
        if (200..300).contains(&reply.status) {
            chosen_code = Some(code);
            break;
        }
        if reply.status == 409 {
            continue;
        }
        last_err = parse_firebase_error(reply.status, &reply.body);
        break;
    }

    let room_code = chosen_code.ok_or(last_err)?;
    let host_member = JamMember {
        uid: identity.uid.clone(),
        display_name: clamp_display_name(&identity.display_name, "Chủ phòng"),
        role_id: "host".into(),
        joined_at_ms: now_server,
        last_seen_ms: now_server,
        platform: PLATFORM_MOBILE.into(),
    };
    let member_url = member_doc_url(cfg, &room_code, &identity.uid)?;
    let member_body = encode_member_fields(&host_member);
    let m_reply = patch_fields(&member_url, &identity.id_token, &[], &member_body)?;
    if !(200..300).contains(&m_reply.status) {
        let _ = delete_ignore_404(&room_doc_url(cfg, &room_code), &identity.id_token);
        return Err(parse_firebase_error(m_reply.status, &m_reply.body));
    }

    Ok(JamRoom {
        room_code,
        name: clean_name,
        host_uid: identity.uid.clone(),
        revision: 1,
        created_at_ms: now_server,
        updated_at_ms: now_server,
        state,
        members: vec![host_member],
    })
}

/// Joins an existing room by 6-char code, atomically recording `memberSessions[uid]`
/// and `memberAvatars[uid]` with `updateTime` precondition retry so a same-account
/// superseded device cleanly yields without leaving ghost state.
pub fn join_room(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    session_id: &str,
    clock: &mut ClockSync,
) -> Result<JamRoom, String> {
    let room_code = validate_room_code(raw_room_code)?;
    let (room_doc_opt, read_time, send_ms, recv_ms) =
        batch_get_doc(cfg, &identity.id_token, &format!("jam_rooms/{room_code}"))?;
    if let Some(rt) = read_time {
        clock.update_from_rfc3339(send_ms, recv_ms, &rt);
    }
    let Some(room_doc) = room_doc_opt else {
        return Err("Không tìm thấy phòng Jam với mã này.".into());
    };
    let room = decode_room_doc(&room_doc, Vec::new())?;
    if room.state.is_kicked(&identity.uid) {
        return Err("Bạn đã bị mời khỏi phòng Jam này.".into());
    }

    let now_server = clock.server_now_ms(local_now_ms()).max(0);
    let member_url = member_doc_url(cfg, &room_code, &identity.uid)?;
    let (existing_opt, _) = get_doc(&member_url, &identity.id_token)?;
    if existing_opt.is_some() {
        heartbeat_member(cfg, identity, &room_code, now_server)?;
    } else {
        let initial_role = if room.host_uid == identity.uid {
            "host"
        } else {
            "member"
        };
        let member = JamMember {
            uid: identity.uid.clone(),
            display_name: clamp_display_name(&identity.display_name, "Khách"),
            role_id: initial_role.into(),
            joined_at_ms: now_server,
            last_seen_ms: now_server,
            platform: PLATFORM_MOBILE.into(),
        };
        let reply = patch_fields(
            &member_url,
            &identity.id_token,
            &[],
            &encode_member_fields(&member),
        )?;
        if !(200..300).contains(&reply.status) {
            return Err(parse_firebase_error(reply.status, &reply.body));
        }
    }

    // Atomically write memberSessions[uid] & memberAvatars[uid] with updateTime precondition + 3x retry
    let doc_url = room_doc_url(cfg, &room_code);
    let mut latest_room = room;
    let mut current_doc = room_doc;
    let mut joined_ok = false;
    for attempt in 0..3 {
        let ut = current_doc["updateTime"].as_str().map(str::to_owned);
        let mut state_copy = latest_room.state.clone();
        state_copy.set_member_session(&identity.uid, session_id, PLATFORM_MOBILE, now_server);
        if !identity.avatar.trim().is_empty() {
            state_copy.set_member_avatar(&identity.uid, &identity.avatar);
        } else {
            state_copy.member_avatars.remove(&identity.uid);
        }
        let next_rev = latest_room.revision.saturating_add(1).max(1);
        let state_json = state_copy.to_state_json()?;
        let patch_body = json!({
            "fields": {
                "revision": { "integerValue": next_rev.to_string() },
                "updatedAtMs": { "integerValue": now_server.to_string() },
                "stateJson": { "stringValue": state_json },
            }
        });
        let reply = patch_fields_if_update_time(
            &doc_url,
            &identity.id_token,
            &["revision", "updatedAtMs", "stateJson"],
            ut.as_deref(),
            &patch_body,
        )?;
        if (200..300).contains(&reply.status) {
            latest_room.revision = next_rev;
            latest_room.updated_at_ms = now_server;
            latest_room.state = state_copy;
            joined_ok = true;
            break;
        }
        if attempt == 2 || (reply.status != 409 && reply.status != 412 && reply.status != 400) {
            break;
        }
        if let Ok((Some(fresh_doc), _, _, _)) =
            batch_get_doc(cfg, &identity.id_token, &format!("jam_rooms/{room_code}"))
            && let Ok(fresh_room) = decode_room_doc(&fresh_doc, Vec::new())
        {
            latest_room = fresh_room;
            current_doc = fresh_doc;
        }
    }

    if !joined_ok {
        return Err("Không thể đăng ký phiên tham gia phòng Sora Jam do xung đột đồng thời.".into());
    }
    latest_room.members = list_members(cfg, &identity.id_token, &room_code)?;
    Ok(latest_room)
}

pub fn leave_room(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
) -> Result<(), String> {
    let room_code = validate_room_code(raw_room_code)?;
    let url = member_doc_url(cfg, &room_code, &identity.uid)?;
    delete_ignore_404(&url, &identity.id_token)
}

pub fn leave_room_safe(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    my_session_id: &str,
    clock: &mut ClockSync,
) -> Result<(), String> {
    let room_code = validate_room_code(raw_room_code)?;
    if let Ok((Some(doc), _, _, _)) =
        batch_get_doc(cfg, &identity.id_token, &format!("jam_rooms/{room_code}"))
        && let Ok(mut room) = decode_room_doc(&doc, Vec::new())
    {
        if let Some(active) = room.state.member_sessions.get(&identity.uid)
            && active.session_id != my_session_id
        {
            // Another device took over this account's membership — do not wipe its doc.
            return Ok(());
        }
        room.state.member_sessions.remove(&identity.uid);
        let now_srv = clock.server_now_ms(local_now_ms()).max(0);
        let _ = update_room_state(
            cfg,
            &identity.id_token,
            &room_code,
            room.revision,
            now_srv,
            &room.state,
        );
    }
    leave_room(cfg, identity, &room_code)
}

pub fn sync_my_profile(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    clock: &mut ClockSync,
) -> Result<JamRoom, String> {
    let mut room = fetch_room_state(cfg, &identity.id_token, raw_room_code, clock)?;
    let now_srv = clock.server_now_ms(local_now_ms()).max(0);
    let _ = heartbeat_member(cfg, identity, &room.room_code, now_srv);
    room.state.set_member_avatar(&identity.uid, &identity.avatar);
    room.revision = update_room_state(
        cfg,
        &identity.id_token,
        &room.room_code,
        room.revision,
        now_srv,
        &room.state,
    )?;
    room.updated_at_ms = now_srv;
    Ok(room)
}

pub fn fetch_room_state_fast(
    cfg: &JamConfig,
    id_token: &str,
    raw_room_code: &str,
    clock: &mut ClockSync,
    cached_members: Option<&[JamMember]>,
) -> Result<JamRoom, String> {
    let room_code = validate_room_code(raw_room_code)?;
    let (room_doc_opt, read_time, send_ms, recv_ms) =
        batch_get_doc(cfg, id_token, &format!("jam_rooms/{room_code}"))?;
    if let Some(rt) = read_time {
        clock.update_from_rfc3339(send_ms, recv_ms, &rt);
    }
    let Some(room_doc) = room_doc_opt else {
        return Err("Phòng Jam đã đóng hoặc không tồn tại.".into());
    };
    let members = match cached_members {
        Some(cached) if !cached.is_empty() => cached.to_vec(),
        _ => list_members(cfg, id_token, &room_code)?,
    };
    decode_room_doc(&room_doc, members)
}

pub fn fetch_room_state(
    cfg: &JamConfig,
    id_token: &str,
    raw_room_code: &str,
    clock: &mut ClockSync,
) -> Result<JamRoom, String> {
    fetch_room_state_fast(cfg, id_token, raw_room_code, clock, None)
}

pub fn heartbeat_member(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    server_now_ms: i64,
) -> Result<(), String> {
    let room_code = validate_room_code(raw_room_code)?;
    let url = member_doc_url(cfg, &room_code, &identity.uid)?;
    let body = json!({
        "fields": {
            "displayName": { "stringValue": clamp_display_name(&identity.display_name, "Khách") },
            "lastSeenMs": { "integerValue": server_now_ms.max(0).to_string() },
            "platform": { "stringValue": PLATFORM_MOBILE },
        }
    });
    let reply = patch_fields(
        &url,
        &identity.id_token,
        &["displayName", "lastSeenMs", "platform"],
        &body,
    )?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    Ok(())
}

pub fn update_room_state(
    cfg: &JamConfig,
    id_token: &str,
    raw_room_code: &str,
    current_revision: u64,
    server_now_ms: i64,
    state: &JamState,
) -> Result<u64, String> {
    let room_code = validate_room_code(raw_room_code)?;
    let next_rev = current_revision.saturating_add(1).max(1);
    let state_json = state.to_state_json()?;
    let url = room_doc_url(cfg, &room_code);
    let body = json!({
        "fields": {
            "revision": { "integerValue": next_rev.to_string() },
            "updatedAtMs": { "integerValue": server_now_ms.max(0).to_string() },
            "stateJson": { "stringValue": state_json },
        }
    });
    let reply = patch_fields(&url, id_token, &["revision", "updatedAtMs", "stateJson"], &body)?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    Ok(next_rev)
}

fn require_member_perm(
    room: &JamRoom,
    uid: &str,
    check: impl FnOnce(JamPermissions) -> bool,
    err_msg: &str,
) -> Result<JamRole, String> {
    let Some(member) = room.members.iter().find(|m| m.uid == uid) else {
        return Err("Bạn chưa tham gia phòng Jam này.".into());
    };
    let role = room.state.role_for_member(member);
    if room.host_uid == uid || check(role.permissions) {
        Ok(role)
    } else {
        Err(err_msg.into())
    }
}

pub fn create_role(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    name: &str,
    color: &str,
    permissions: JamPermissions,
    clock: &mut ClockSync,
) -> Result<(JamRoom, JamRole), String> {
    let mut room = fetch_room_state(cfg, &identity.id_token, raw_room_code, clock)?;
    require_member_perm(
        &room,
        &identity.uid,
        |p| p.can_manage_members,
        "Bạn không có quyền tạo role.",
    )?;
    let role = room.state.add_role(name, color, permissions)?;
    let now_server = clock.server_now_ms(local_now_ms()).max(0);
    room.revision = update_room_state(
        cfg,
        &identity.id_token,
        &room.room_code,
        room.revision,
        now_server,
        &room.state,
    )?;
    room.updated_at_ms = now_server;
    Ok((room, role))
}

pub fn update_role(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    role_id: &str,
    name: Option<&str>,
    color: Option<&str>,
    permissions: Option<JamPermissions>,
    clock: &mut ClockSync,
) -> Result<(JamRoom, JamRole), String> {
    let mut room = fetch_room_state(cfg, &identity.id_token, raw_room_code, clock)?;
    require_member_perm(
        &room,
        &identity.uid,
        |p| p.can_manage_members,
        "Bạn không có quyền sửa role.",
    )?;
    let role = room.state.update_role(role_id, name, color, permissions)?;
    let now_server = clock.server_now_ms(local_now_ms()).max(0);
    room.revision = update_room_state(
        cfg,
        &identity.id_token,
        &room.room_code,
        room.revision,
        now_server,
        &room.state,
    )?;
    room.updated_at_ms = now_server;
    Ok((room, role))
}

pub fn delete_role(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    role_id: &str,
    clock: &mut ClockSync,
) -> Result<JamRoom, String> {
    let mut room = fetch_room_state(cfg, &identity.id_token, raw_room_code, clock)?;
    require_member_perm(
        &room,
        &identity.uid,
        |p| p.can_manage_members,
        "Bạn không có quyền xóa role.",
    )?;
    room.state.delete_role(role_id)?;
    let now_server = clock.server_now_ms(local_now_ms()).max(0);
    room.revision = update_room_state(
        cfg,
        &identity.id_token,
        &room.room_code,
        room.revision,
        now_server,
        &room.state,
    )?;
    room.updated_at_ms = now_server;
    Ok(room)
}

pub fn assign_member_role(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    target_uid: &str,
    role_id: &str,
    clock: &mut ClockSync,
) -> Result<JamRoom, String> {
    let mut room = fetch_room_state(cfg, &identity.id_token, raw_room_code, clock)?;
    require_member_perm(
        &room,
        &identity.uid,
        |p| p.can_manage_members,
        "Bạn không có quyền gán role cho thành viên.",
    )?;
    if room.state.role_by_id(role_id).is_none() {
        return Err("Role không tồn tại trong phòng.".into());
    }
    let url = member_doc_url(cfg, &room.room_code, target_uid)?;
    let body = json!({
        "fields": {
            "roleId": { "stringValue": role_id.chars().take(32).collect::<String>() }
        }
    });
    let reply = patch_fields(&url, &identity.id_token, &["roleId"], &body)?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    if let Some(m) = room.members.iter_mut().find(|m| m.uid == target_uid) {
        m.role_id = role_id.to_owned();
    }
    Ok(room)
}

pub fn kick_member(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    target_uid: &str,
    clock: &mut ClockSync,
) -> Result<JamRoom, String> {
    let mut room = fetch_room_state(cfg, &identity.id_token, raw_room_code, clock)?;
    require_member_perm(
        &room,
        &identity.uid,
        |p| p.can_manage_members,
        "Bạn không có quyền mời thành viên ra khỏi phòng.",
    )?;
    if target_uid == room.host_uid {
        return Err("Không thể mời chủ phòng ra khỏi phòng.".into());
    }
    room.state.kick_uid(target_uid);
    let now_server = clock.server_now_ms(local_now_ms()).max(0);
    room.revision = update_room_state(
        cfg,
        &identity.id_token,
        &room.room_code,
        room.revision,
        now_server,
        &room.state,
    )?;
    room.updated_at_ms = now_server;
    let target_url = member_doc_url(cfg, &room.room_code, target_uid)?;
    delete_ignore_404(&target_url, &identity.id_token)?;
    room.members.retain(|m| m.uid != target_uid);
    Ok(room)
}

pub fn send_reaction(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    emoji: &str,
    clock: &mut ClockSync,
) -> Result<JamRoom, String> {
    let mut room = fetch_room_state(cfg, &identity.id_token, raw_room_code, clock)?;
    let member = room
        .members
        .iter()
        .find(|m| m.uid == identity.uid)
        .ok_or("Bạn chưa tham gia phòng Jam này.")?;
    let role = room.state.role_for_member(member);
    let now_server = clock.server_now_ms(local_now_ms()).max(0);
    let reaction = JamReaction {
        id: make_reaction_id(&identity.uid),
        emoji: emoji.to_owned(),
        sender_uid: identity.uid.clone(),
        sender_name: clamp_display_name(&identity.display_name, &member.display_name),
        role_color: role.color,
        sent_at_ms: now_server,
    };
    room.state.push_reaction(reaction)?;
    room.revision = update_room_state(
        cfg,
        &identity.id_token,
        &room.room_code,
        room.revision,
        now_server,
        &room.state,
    )?;
    room.updated_at_ms = now_server;
    Ok(room)
}

pub fn begin_track_prepare(
    room: &mut JamRoom,
    now_srv: i64,
    self_uid: &str,
    track: sora_mobile_core::jam::JamTrack,
    next_playing: bool,
) {
    let active = sora_mobile_core::jam::active_member_uids(&room.members, now_srv, &room.host_uid);
    let active_cnt = active.len().max(1);
    let eff_mode = sora_mobile_core::jam::resolve_effective_sync_mode(&room.state.playback.sync_mode, active_cnt);
    let next_epoch = sora_mobile_core::jam::make_track_epoch();
    room.state.playback.track = Some(track);
    room.state.playback.track_epoch = next_epoch;
    room.state.playback.anchor_position_ms = 0;
    room.state.playback.playback_rate = 1.0;
    room.state.playback.resolved_track_id.clear();
    if next_playing && active_cnt >= 2 && eff_mode != "live" {
        room.state.playback.sync_phase = "preparing".into();
        room.state.playback.is_playing = false;
        room.state.playback.anchor_server_ms = now_srv;
        room.state.playback.prepare_deadline_ms = now_srv.saturating_add(sora_mobile_core::jam::SYNC_PREPARE_TIMEOUT_MS);
        room.state.playback.ready_map.clear();
        if !self_uid.trim().is_empty() {
            room.state.playback.ready_map.insert(self_uid.to_owned(), "b".into());
        }
    } else if next_playing {
        let lead_ms = if active_cnt >= 2 {
            sora_mobile_core::jam::SYNC_GO_LEAD_SMALL_MS
        } else {
            0
        };
        room.state.playback.sync_phase = "playing".into();
        room.state.playback.is_playing = true;
        room.state.playback.anchor_server_ms = now_srv.saturating_add(lead_ms);
        room.state.playback.prepare_deadline_ms = 0;
        room.state.playback.ready_map.clear();
    } else {
        room.state.playback.sync_phase = if room.state.playback.track.is_some() {
            "paused".into()
        } else {
            "idle".into()
        };
        room.state.playback.is_playing = false;
        room.state.playback.anchor_server_ms = now_srv;
        room.state.playback.prepare_deadline_ms = 0;
        room.state.playback.ready_map.clear();
    }
}

fn mutate_room_state_cas(
    cfg: &JamConfig,
    id_token: &str,
    raw_room_code: &str,
    clock: &mut ClockSync,
    cached_members: Option<&[JamMember]>,
    mut mutate: impl FnMut(&mut JamRoom, i64) -> bool,
) -> Result<JamRoom, String> {
    let room_code = validate_room_code(raw_room_code)?;
    let doc_url = room_doc_url(cfg, &room_code);
    for attempt in 0..3 {
        let (doc_opt, read_time, send_ms, recv_ms) =
            batch_get_doc(cfg, id_token, &format!("jam_rooms/{room_code}"))?;
        if let Some(rt) = read_time {
            clock.update_from_rfc3339(send_ms, recv_ms, &rt);
        }
        let Some(doc) = doc_opt else {
            return Err("Phòng Jam đã đóng hoặc không tồn tại.".into());
        };
        let update_time = doc
            .get("updateTime")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let members = match cached_members {
            Some(cached) if !cached.is_empty() => cached.to_vec(),
            _ => list_members(cfg, id_token, &room_code)?,
        };
        let mut room = decode_room_doc(&doc, members)?;
        let now_srv = clock.server_now_ms(local_now_ms()).max(0);
        if !mutate(&mut room, now_srv) {
            return Ok(room);
        }
        let next_rev = room.revision.saturating_add(1).max(1);
        let state_json = room.state.to_state_json()?;
        let body = json!({
            "fields": {
                "revision": { "integerValue": next_rev.to_string() },
                "updatedAtMs": { "integerValue": now_srv.to_string() },
                "stateJson": { "stringValue": state_json },
            }
        });
        let reply = patch_fields_if_update_time(
            &doc_url,
            id_token,
            &["revision", "updatedAtMs", "stateJson"],
            update_time.as_deref(),
            &body,
        )?;
        if (200..300).contains(&reply.status) {
            room.revision = next_rev;
            room.updated_at_ms = now_srv;
            return Ok(room);
        }
        if attempt == 2 || (reply.status != 409 && reply.status != 412 && reply.status != 400) {
            return Err(parse_firebase_error(reply.status, &reply.body));
        }
        std::thread::sleep(Duration::from_millis(80 * (attempt as u64 + 1)));
    }
    Err("Không cập nhật được trạng thái phòng Jam do xung đột ghi.".into())
}

pub fn report_sync_ready(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    epoch: &str,
    status: &str,
    resolved_track_id: &str,
    clock: &mut ClockSync,
    cached_members: Option<&[JamMember]>,
) -> Result<JamRoom, String> {
    let clean_status = match status.trim() {
        "r" => "r",
        "f" => "f",
        _ => "b",
    };
    let clean_res = resolved_track_id.trim().to_owned();
    let uid = identity.uid.clone();
    mutate_room_state_cas(
        cfg,
        &identity.id_token,
        raw_room_code,
        clock,
        cached_members,
        |room, now_srv| {
            if room.state.playback.sync_phase != "preparing"
                || (!epoch.is_empty() && room.state.playback.track_epoch != epoch)
            {
                return false;
            }
            let prev = room.state.playback.ready_map.get(&uid).map(String::as_str);
            let mut changed = prev != Some(clean_status);
            room.state
                .playback
                .ready_map
                .insert(uid.clone(), clean_status.to_owned());
            if !clean_res.is_empty() && room.state.playback.resolved_track_id.is_empty() {
                room.state.playback.resolved_track_id = clean_res.clone();
                changed = true;
            }
            let summary = sora_mobile_core::jam::evaluate_sync_barrier(
                &room.state.playback,
                &room.members,
                now_srv,
                &room.host_uid,
            );
            if summary.should_commit_go {
                room.state.playback.sync_phase = "playing".into();
                room.state.playback.is_playing = true;
                room.state.playback.anchor_position_ms = 0;
                room.state.playback.anchor_server_ms = now_srv.saturating_add(summary.lead_ms);
                room.state.playback.playback_rate = 1.0;
                room.state.playback.prepare_deadline_ms = 0;
                changed = true;
            }
            changed
        },
    )
}

pub fn commit_sync_go(
    cfg: &JamConfig,
    identity: &JamIdentity,
    raw_room_code: &str,
    epoch: &str,
    clock: &mut ClockSync,
    cached_members: Option<&[JamMember]>,
) -> Result<JamRoom, String> {
    mutate_room_state_cas(
        cfg,
        &identity.id_token,
        raw_room_code,
        clock,
        cached_members,
        |room, now_srv| {
            if room.state.playback.sync_phase != "preparing"
                || (!epoch.is_empty() && room.state.playback.track_epoch != epoch)
            {
                return false;
            }
            let summary = sora_mobile_core::jam::evaluate_sync_barrier(
                &room.state.playback,
                &room.members,
                now_srv,
                &room.host_uid,
            );
            if !summary.should_commit_go {
                return false;
            }
            room.state.playback.sync_phase = "playing".into();
            room.state.playback.is_playing = true;
            room.state.playback.anchor_position_ms = 0;
            room.state.playback.anchor_server_ms = now_srv.saturating_add(summary.lead_ms);
            room.state.playback.playback_rate = 1.0;
            room.state.playback.prepare_deadline_ms = 0;
            true
        },
    )
}

use sora_mobile_core::jam::{
    JamChatMessage, JamVoicePeer, JamVoiceSignal, MAX_CHAT_MESSAGES, MAX_CHAT_TEXT_CHARS,
    MAX_SDP_CHARS, VOICE_PEER_TTL_MS, make_chat_message_id, normalize_hex_color,
};

fn parse_bool_field(field: &Value) -> bool {
    field["booleanValue"].as_bool().unwrap_or(false)
}

fn clamp_role_name_clean(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "Thành viên".to_owned()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn clean_role_color(raw: &str) -> String {
    normalize_hex_color(raw).unwrap_or_else(|| "#94A3B8".to_owned())
}

fn clean_platform(raw: &str) -> &'static str {
    if raw == "pc" { "pc" } else { PLATFORM_MOBILE }
}

fn encode_chat_fields(msg: &JamChatMessage) -> Value {
    json!({
        "fields": {
            "id": { "stringValue": msg.id },
            "uid": { "stringValue": msg.uid },
            "displayName": { "stringValue": clamp_display_name(&msg.display_name, "Khách") },
            "roleName": { "stringValue": clamp_role_name_clean(&msg.role_name) },
            "roleColor": { "stringValue": clean_role_color(&msg.role_color) },
            "platform": { "stringValue": clean_platform(&msg.platform) },
            "text": { "stringValue": msg.text },
            "sentAtMs": { "integerValue": msg.sent_at_ms.max(0).to_string() },
        }
    })
}

fn decode_chat_doc(doc: &Value) -> Option<JamChatMessage> {
    let fields = doc.get("fields")?.as_object()?;
    let id = fields.get("id")?.get("stringValue")?.as_str()?.to_owned();
    let uid = fields.get("uid")?.get("stringValue")?.as_str()?.to_owned();
    let text = fields.get("text")?.get("stringValue")?.as_str()?.to_owned();
    if id.is_empty() || uid.is_empty() || text.is_empty() {
        return None;
    }
    Some(JamChatMessage {
        id,
        uid,
        display_name: fields
            .get("displayName")
            .and_then(|v| v["stringValue"].as_str())
            .unwrap_or("Khách")
            .to_owned(),
        role_name: fields
            .get("roleName")
            .and_then(|v| v["stringValue"].as_str())
            .unwrap_or("Thành viên")
            .to_owned(),
        role_color: clean_role_color(
            fields
                .get("roleColor")
                .and_then(|v| v["stringValue"].as_str())
                .unwrap_or("#94A3B8"),
        ),
        platform: clean_platform(
            fields
                .get("platform")
                .and_then(|v| v["stringValue"].as_str())
                .unwrap_or("pc"),
        )
        .to_owned(),
        text,
        sent_at_ms: fields.get("sentAtMs").map_or(0, parse_int_field).max(0),
    })
}

fn encode_voice_peer_fields(peer: &JamVoicePeer) -> Value {
    json!({
        "fields": {
            "uid": { "stringValue": peer.uid },
            "displayName": { "stringValue": clamp_display_name(&peer.display_name, "Khách") },
            "roleName": { "stringValue": clamp_role_name_clean(&peer.role_name) },
            "roleColor": { "stringValue": clean_role_color(&peer.role_color) },
            "platform": { "stringValue": clean_platform(&peer.platform) },
            "muted": { "booleanValue": peer.muted },
            "deafened": { "booleanValue": peer.deafened },
            "speaking": { "booleanValue": peer.speaking },
            "sessionId": { "stringValue": peer.session_id.chars().take(40).collect::<String>() },
            "joinedAtMs": { "integerValue": peer.joined_at_ms.max(0).to_string() },
            "lastSeenMs": { "integerValue": peer.last_seen_ms.max(0).to_string() },
        }
    })
}

fn decode_voice_peer_doc(doc: &Value) -> Option<JamVoicePeer> {
    let fields = doc.get("fields")?.as_object()?;
    let uid = fields.get("uid")?.get("stringValue")?.as_str()?.to_owned();
    let session_id = fields
        .get("sessionId")
        .and_then(|v| v["stringValue"].as_str())
        .unwrap_or("")
        .to_owned();
    if uid.is_empty() || session_id.is_empty() {
        return None;
    }
    Some(JamVoicePeer {
        uid,
        display_name: fields
            .get("displayName")
            .and_then(|v| v["stringValue"].as_str())
            .unwrap_or("Khách")
            .to_owned(),
        role_name: fields
            .get("roleName")
            .and_then(|v| v["stringValue"].as_str())
            .unwrap_or("Thành viên")
            .to_owned(),
        role_color: clean_role_color(
            fields
                .get("roleColor")
                .and_then(|v| v["stringValue"].as_str())
                .unwrap_or("#94A3B8"),
        ),
        platform: clean_platform(
            fields
                .get("platform")
                .and_then(|v| v["stringValue"].as_str())
                .unwrap_or("pc"),
        )
        .to_owned(),
        muted: fields.get("muted").is_some_and(parse_bool_field),
        deafened: fields.get("deafened").is_some_and(parse_bool_field),
        speaking: fields.get("speaking").is_some_and(parse_bool_field),
        session_id,
        joined_at_ms: fields.get("joinedAtMs").map_or(0, parse_int_field).max(0),
        last_seen_ms: fields.get("lastSeenMs").map_or(0, parse_int_field).max(0),
    })
}

fn encode_voice_signal_fields(sig: &JamVoiceSignal) -> Result<Value, String> {
    let from_uid = validate_uid(&sig.from_uid)?;
    let to_uid = validate_uid(&sig.to_uid)?;
    if from_uid == to_uid {
        return Err("Không thể gửi tín hiệu WebRTC cho chính mình.".into());
    }
    let kind = sig.kind.trim().to_ascii_lowercase();
    if kind != "offer" && kind != "answer" {
        return Err("Loại tín hiệu WebRTC không hợp lệ.".into());
    }
    let session_id: String = sig
        .session_id
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(40)
        .collect();
    if session_id.is_empty() {
        return Err("Thiếu sessionId WebRTC.".into());
    }
    if sig.sdp.is_empty() || sig.sdp.len() > MAX_SDP_CHARS {
        return Err("SDP WebRTC vượt quá giới hạn.".into());
    }
    Ok(json!({
        "fields": {
            "fromUid": { "stringValue": from_uid },
            "toUid": { "stringValue": to_uid },
            "sessionId": { "stringValue": session_id },
            "kind": { "stringValue": kind },
            "sdp": { "stringValue": sig.sdp },
            "createdAtMs": { "integerValue": sig.created_at_ms.max(0).to_string() },
        }
    }))
}

fn decode_voice_signal_doc(doc: &Value) -> Option<JamVoiceSignal> {
    let fields = doc.get("fields")?.as_object()?;
    let from_uid = fields.get("fromUid")?.get("stringValue")?.as_str()?.to_owned();
    let to_uid = fields.get("toUid")?.get("stringValue")?.as_str()?.to_owned();
    let session_id = fields
        .get("sessionId")?
        .get("stringValue")?
        .as_str()?
        .to_owned();
    let kind = fields.get("kind")?.get("stringValue")?.as_str()?.to_owned();
    let sdp = fields.get("sdp")?.get("stringValue")?.as_str()?.to_owned();
    if from_uid.is_empty() || to_uid.is_empty() || sdp.is_empty() {
        return None;
    }
    Some(JamVoiceSignal {
        from_uid,
        to_uid,
        session_id,
        kind,
        sdp,
        created_at_ms: fields.get("createdAtMs").map_or(0, parse_int_field).max(0),
    })
}

pub fn send_chat_message(
    cfg: &JamConfig,
    identity: &JamIdentity,
    room_code: &str,
    role_name: &str,
    role_color: &str,
    text: &str,
    now_server_ms: i64,
) -> Result<JamChatMessage, String> {
    let code = validate_room_code(room_code)?;
    let uid = validate_uid(&identity.uid)?;
    let clean_text = text.trim();
    if clean_text.is_empty() {
        return Err("Nội dung tin nhắn không được để trống.".into());
    }
    if clean_text.chars().count() > MAX_CHAT_TEXT_CHARS {
        return Err(format!("Tin nhắn tối đa {MAX_CHAT_TEXT_CHARS} ký tự."));
    }
    let msg_id = make_chat_message_id(uid);
    let msg = JamChatMessage {
        id: msg_id.clone(),
        uid: uid.to_owned(),
        display_name: clamp_display_name(&identity.display_name, "Khách"),
        role_name: clamp_role_name_clean(role_name),
        role_color: clean_role_color(role_color),
        platform: PLATFORM_MOBILE.to_owned(),
        text: clean_text.to_owned(),
        sent_at_ms: now_server_ms.max(0),
    };
    let body = encode_chat_fields(&msg);
    let url = format!(
        "{}/jam_rooms/{code}/messages/{msg_id}?currentDocument.exists=false",
        cfg.firestore_base_url()
    );
    let reply = patch_fields(&url, &identity.id_token, &[], &body)?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    Ok(msg)
}

pub fn list_chat_messages(
    cfg: &JamConfig,
    id_token: &str,
    room_code: &str,
) -> Result<Vec<JamChatMessage>, String> {
    let code = validate_room_code(room_code)?;
    let url = format!(
        "{}/jam_rooms/{code}/messages?pageSize=120",
        cfg.firestore_base_url()
    );
    let (doc_opt, _) = get_doc(&url, id_token)?;
    let Some(doc) = doc_opt else {
        return Ok(Vec::new());
    };
    let mut msgs: Vec<JamChatMessage> = doc["documents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(decode_chat_doc)
        .collect();
    msgs.sort_by(|a, b| a.sent_at_ms.cmp(&b.sent_at_ms).then_with(|| a.id.cmp(&b.id)));
    if msgs.len() > MAX_CHAT_MESSAGES {
        let extra = msgs.len() - MAX_CHAT_MESSAGES;
        msgs.drain(..extra);
    }
    Ok(msgs)
}

pub fn delete_chat_message(
    cfg: &JamConfig,
    id_token: &str,
    room_code: &str,
    msg_id: &str,
) -> Result<(), String> {
    let code = validate_room_code(room_code)?;
    let clean_id = msg_id.trim();
    if clean_id.is_empty()
        || clean_id.len() > 40
        || !clean_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("Mã tin nhắn không hợp lệ.".into());
    }
    let url = format!(
        "{}/jam_rooms/{code}/messages/{clean_id}",
        cfg.firestore_base_url()
    );
    delete_ignore_404(&url, id_token)
}

pub fn upsert_voice_peer(
    cfg: &JamConfig,
    identity: &JamIdentity,
    room_code: &str,
    peer: &JamVoicePeer,
) -> Result<(), String> {
    let code = validate_room_code(room_code)?;
    let uid = validate_uid(&identity.uid)?;
    if peer.uid != uid {
        return Err("UID kênh thoại không khớp tài khoản hiện tại.".into());
    }
    let body = encode_voice_peer_fields(peer);
    let url = format!(
        "{}/jam_rooms/{code}/voice_peers/{uid}",
        cfg.firestore_base_url()
    );
    let reply = patch_fields(&url, &identity.id_token, &[], &body)?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    Ok(())
}

pub fn update_voice_peer_state(
    cfg: &JamConfig,
    identity: &JamIdentity,
    room_code: &str,
    role_name: &str,
    role_color: &str,
    session_id: &str,
    joined_at_ms: i64,
    muted: bool,
    deafened: bool,
    speaking: bool,
    last_seen_ms: i64,
) -> Result<(), String> {
    let code = validate_room_code(room_code)?;
    let uid = validate_uid(&identity.uid)?;
    let peer = JamVoicePeer {
        uid: uid.to_owned(),
        display_name: clamp_display_name(&identity.display_name, "Khách"),
        role_name: clamp_role_name_clean(role_name),
        role_color: clean_role_color(role_color),
        platform: PLATFORM_MOBILE.to_owned(),
        muted,
        deafened,
        speaking,
        session_id: session_id.to_owned(),
        joined_at_ms: joined_at_ms.max(0),
        last_seen_ms: last_seen_ms.max(0),
    };
    let body = encode_voice_peer_fields(&peer);
    let url = format!(
        "{}/jam_rooms/{code}/voice_peers/{uid}",
        cfg.firestore_base_url()
    );
    let reply = patch_fields(
        &url,
        &identity.id_token,
        &["muted", "deafened", "speaking", "lastSeenMs"],
        &body,
    )?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    Ok(())
}

pub fn delete_voice_peer(
    cfg: &JamConfig,
    id_token: &str,
    room_code: &str,
    uid: &str,
) -> Result<(), String> {
    let code = validate_room_code(room_code)?;
    let clean_uid = validate_uid(uid)?;
    let url = format!(
        "{}/jam_rooms/{code}/voice_peers/{clean_uid}",
        cfg.firestore_base_url()
    );
    delete_ignore_404(&url, id_token)
}

pub fn list_voice_peers(
    cfg: &JamConfig,
    id_token: &str,
    room_code: &str,
    server_now_ms: i64,
) -> Result<Vec<JamVoicePeer>, String> {
    let code = validate_room_code(room_code)?;
    let url = format!(
        "{}/jam_rooms/{code}/voice_peers?pageSize=60",
        cfg.firestore_base_url()
    );
    let (doc_opt, _) = get_doc(&url, id_token)?;
    let Some(doc) = doc_opt else {
        return Ok(Vec::new());
    };
    let mut peers: Vec<JamVoicePeer> = doc["documents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(decode_voice_peer_doc)
        .filter(|p| (server_now_ms - p.last_seen_ms) <= VOICE_PEER_TTL_MS)
        .collect();
    peers.sort_by(|a, b| a.joined_at_ms.cmp(&b.joined_at_ms).then_with(|| a.uid.cmp(&b.uid)));
    Ok(peers)
}

pub fn send_voice_signal(
    cfg: &JamConfig,
    identity: &JamIdentity,
    room_code: &str,
    to_uid: &str,
    session_id: &str,
    kind: &str,
    sdp: &str,
    created_at_ms: i64,
) -> Result<(), String> {
    let code = validate_room_code(room_code)?;
    let from_uid = validate_uid(&identity.uid)?;
    let clean_to = validate_uid(to_uid)?;
    let sig = JamVoiceSignal {
        from_uid: from_uid.to_owned(),
        to_uid: clean_to.to_owned(),
        session_id: session_id.to_owned(),
        kind: kind.to_owned(),
        sdp: sdp.to_owned(),
        created_at_ms,
    };
    let body = encode_voice_signal_fields(&sig)?;
    let sig_id = format!("{from_uid}__{clean_to}");
    let url = format!(
        "{}/jam_rooms/{code}/voice_signals/{sig_id}",
        cfg.firestore_base_url()
    );
    let reply = patch_fields(&url, &identity.id_token, &[], &body)?;
    if !(200..300).contains(&reply.status) {
        return Err(parse_firebase_error(reply.status, &reply.body));
    }
    Ok(())
}

pub fn list_voice_signals_for_uid(
    cfg: &JamConfig,
    id_token: &str,
    room_code: &str,
    my_uid: &str,
) -> Result<Vec<JamVoiceSignal>, String> {
    let code = validate_room_code(room_code)?;
    let clean_uid = validate_uid(my_uid)?;
    let url = format!(
        "{}/jam_rooms/{code}/voice_signals?pageSize=100",
        cfg.firestore_base_url()
    );
    let (doc_opt, _) = get_doc(&url, id_token)?;
    let Some(doc) = doc_opt else {
        return Ok(Vec::new());
    };
    Ok(doc["documents"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(decode_voice_signal_doc)
        .filter(|s| s.to_uid == clean_uid)
        .collect())
}

pub fn delete_outgoing_voice_signals(
    cfg: &JamConfig,
    id_token: &str,
    room_code: &str,
    my_uid: &str,
) {
    let Ok(code) = validate_room_code(room_code) else {
        return;
    };
    let Ok(clean_uid) = validate_uid(my_uid) else {
        return;
    };
    let url = format!(
        "{}/jam_rooms/{code}/voice_signals?pageSize=100",
        cfg.firestore_base_url()
    );
    let Ok((Some(doc), _)) = get_doc(&url, id_token) else {
        return;
    };
    for raw in doc["documents"].as_array().into_iter().flatten() {
        if let Some(sig) = decode_voice_signal_doc(raw)
            && sig.from_uid == clean_uid
            && let Ok(clean_to) = validate_uid(&sig.to_uid)
        {
            let del_url = format!(
                "{}/jam_rooms/{code}/voice_signals/{clean_uid}__{clean_to}",
                cfg.firestore_base_url()
            );
            let _ = delete_ignore_404(&del_url, id_token);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_room_and_member_documents_matching_firestore_rules() {
        let state = JamState::default();
        let encoded_room =
            encode_room_fields("K7M9P2", "Night Jam", "host_1", 3, 1000, 2000, &state).unwrap();
        let fields = encoded_room["fields"].as_object().unwrap();
        assert_eq!(fields.len(), 7);
        assert!(fields.contains_key("roomCode"));
        assert!(fields.contains_key("name"));
        assert!(fields.contains_key("hostUid"));
        assert!(fields.contains_key("revision"));
        assert!(fields.contains_key("createdAtMs"));
        assert!(fields.contains_key("updatedAtMs"));
        assert!(fields.contains_key("stateJson"));

        let member = JamMember {
            uid: "guest_01".into(),
            display_name: "User-00000".into(),
            role_id: "member".into(),
            joined_at_ms: 1000,
            last_seen_ms: 1500,
            platform: "mobile".into(),
        };
        let encoded_member = encode_member_fields(&member);
        let m_fields = encoded_member["fields"].as_object().unwrap();
        assert_eq!(m_fields.len(), 6);
        let decoded_member = decode_member_doc(&encoded_member).unwrap();
        assert_eq!(decoded_member, member);

        let decoded_room = decode_room_doc(&encoded_room, vec![decoded_member]).unwrap();
        assert_eq!(decoded_room.room_code, "K7M9P2");
        assert_eq!(decoded_room.revision, 3);
        assert_eq!(decoded_room.members.len(), 1);
        assert_eq!(decoded_room.state, state);
    }

    #[test]
    fn validates_room_codes_and_member_uids() {
        assert_eq!(validate_room_code(" abc239 ").unwrap(), "ABC239");
        assert!(validate_room_code("AB01IO").is_err());
        assert!(validate_uid("guest_abc-12.3").is_ok());
        assert!(validate_uid("../evil").is_err());
        assert!(validate_uid("").is_err());
    }

    #[test]
    fn encodes_and_decodes_chat_voice_peer_and_signal_matching_firestore_rules() {
        let msg = JamChatMessage {
            id: "m_1234567890".into(),
            uid: "user_a".into(),
            display_name: "Alice".into(),
            role_name: "DJ".into(),
            role_color: "#22C55E".into(),
            platform: "mobile".into(),
            text: "Xin chào phòng Jam!".into(),
            sent_at_ms: 1_700_000_001_000,
        };
        let encoded_msg = encode_chat_fields(&msg);
        assert_eq!(encoded_msg["fields"].as_object().unwrap().len(), 8);
        assert_eq!(decode_chat_doc(&encoded_msg).unwrap(), msg);

        let peer = JamVoicePeer {
            uid: "user_a".into(),
            display_name: "Alice".into(),
            role_name: "DJ".into(),
            role_color: "#22C55E".into(),
            platform: "mobile".into(),
            muted: false,
            deafened: true,
            speaking: true,
            session_id: "vs_abc123".into(),
            joined_at_ms: 1000,
            last_seen_ms: 2000,
        };
        let encoded_peer = encode_voice_peer_fields(&peer);
        let p_fields = encoded_peer["fields"].as_object().unwrap();
        assert_eq!(p_fields.len(), 11);
        assert_eq!(p_fields["deafened"]["booleanValue"], true);
        assert_eq!(decode_voice_peer_doc(&encoded_peer).unwrap(), peer);

        let sig = JamVoiceSignal {
            from_uid: "user_a".into(),
            to_uid: "user_b".into(),
            session_id: "vs_abc123".into(),
            kind: "offer".into(),
            sdp: "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\n".into(),
            created_at_ms: 3000,
        };
        let encoded_sig = encode_voice_signal_fields(&sig).unwrap();
        assert_eq!(encoded_sig["fields"].as_object().unwrap().len(), 6);
        assert_eq!(decode_voice_signal_doc(&encoded_sig).unwrap(), sig);

        let bad_self = JamVoiceSignal {
            to_uid: "user_a".into(),
            ..sig.clone()
        };
        assert!(encode_voice_signal_fields(&bad_self).is_err());

        let bad_kind = JamVoiceSignal {
            kind: "candidate".into(),
            ..sig
        };
        assert!(encode_voice_signal_fields(&bad_kind).is_err());
    }
}
