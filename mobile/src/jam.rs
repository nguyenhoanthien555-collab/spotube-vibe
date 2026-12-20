//! Shared Sora Jam wire contract, role/permission model, guest naming,
//! clock synchronization, and 3-tier drift correction.
//!
//! All serialized JSON payloads use camelCase field names to stay byte-compatible
//! with PC (`backend/sora_jam.py`) and deployed Firestore security rules.

use crate::queue::Track;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::hash_map::RandomState,
    fs::File,
    hash::{BuildHasher, Hasher},
    io,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub const ROOM_CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
pub const ROOM_CODE_LEN: usize = 6;
pub const DISCORD_COLOR_PALETTE: &[&str] = &[
    "#EF4444", "#F97316", "#F59E0B", "#22C55E", "#14B8A6", "#38BDF8", "#6366F1", "#A855F7",
    "#EC4899", "#FB7185", "#EAB308", "#94A3B8",
];
pub const ALLOWED_REACTIONS: &[&str] = &["🔥", "❤️", "✨", "😭", "🎧"];

pub const MAX_ROLES_PER_ROOM: usize = 10;
pub const MAX_QUEUE_ITEMS: usize = 100;
pub const MAX_REACTIONS: usize = 12;
pub const MAX_KICKED_UIDS: usize = 50;
pub const MAX_MEMBER_SESSIONS: usize = 64;
pub const MAX_MEMBER_AVATARS: usize = 24;
pub const MAX_ROOM_AVATAR_CHARS: usize = 16_384;
pub const JAM_RADIO_MIN_COUNT: usize = 5;
pub const JAM_RADIO_DEFAULT_COUNT: usize = 8;
pub const JAM_RADIO_MAX_COUNT: usize = 10;
pub const MAX_ROOM_NAME_CHARS: usize = 60;
pub const MAX_DISPLAY_NAME_CHARS: usize = 60;
pub const MAX_ROLE_NAME_CHARS: usize = 32;
pub const MAX_STATE_JSON_BYTES: usize = 220_000;

pub const DRIFT_IGNORE_MS: u64 = 40;
pub const DRIFT_NUDGE_MAX_MS: u64 = 900;
pub const DRIFT_SEEK_LEAD_MS: u64 = 100;
pub const DRIFT_NUDGE_MIN: f64 = 0.015;
pub const DRIFT_NUDGE_MAX: f64 = 0.06;
pub const CLOCK_RESYNC_INTERVAL_MS: i64 = 5 * 60 * 1000;

pub const SYNC_ACTIVE_TTL_MS: i64 = 35_000;
pub const SYNC_PREPARE_TIMEOUT_MS: i64 = 7_500;
pub const SYNC_GO_LEAD_SMALL_MS: i64 = 1_500;
pub const SYNC_GO_LEAD_LARGE_MS: i64 = 2_000;
pub const MAX_SYNC_READY_ENTRIES: usize = 64;
pub const SYNC_MODES: &[&str] = &["auto", "strict", "quorum", "live"];
pub const SYNC_PHASES: &[&str] = &["idle", "preparing", "playing", "paused"];
pub const SYNC_READY_STATES: &[&str] = &["b", "r", "f"];

static ENTROPY_COUNTER: AtomicU64 = AtomicU64::new(1);

fn default_playback_rate() -> f64 {
    1.0
}

fn default_sync_phase() -> String {
    "idle".into()
}

fn default_sync_mode() -> String {
    "auto".into()
}

fn default_platform() -> String {
    "mobile".into()
}

fn default_revision() -> u64 {
    1
}

fn default_roles_vec() -> Vec<JamRole> {
    default_roles()
}

fn entropy_digest(salt: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let seq = ENTROPY_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut rs = RandomState::new().build_hasher();
    rs.write_u64(seq);
    hasher.update(salt.as_bytes());
    hasher.update(nanos.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(rs.finish().to_le_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(&hasher.finalize());
    out
}

pub fn generate_room_code() -> String {
    let bytes = entropy_digest("sora-jam-room");
    let mut out = String::with_capacity(ROOM_CODE_LEN);
    for &b in bytes.iter().take(ROOM_CODE_LEN) {
        // ROOM_CODE_ALPHABET has length 32 (power of 2), so `% 32` is unbiased.
        let idx = (b as usize) & (ROOM_CODE_ALPHABET.len() - 1);
        out.push(ROOM_CODE_ALPHABET[idx] as char);
    }
    out
}

pub fn normalize_room_code(code: &str) -> String {
    code.trim()
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

pub fn is_valid_room_code(code: &str) -> bool {
    code.len() == ROOM_CODE_LEN
        && code
            .bytes()
            .all(|byte| ROOM_CODE_ALPHABET.contains(&byte))
}

pub fn is_valid_hex_color(color: &str) -> bool {
    let bytes = color.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

pub fn normalize_hex_color(color: &str) -> Option<String> {
    let trimmed = color.trim();
    is_valid_hex_color(trimmed).then(|| trimmed.to_ascii_uppercase())
}

pub fn format_guest_name(seq: u64) -> String {
    format!("User-{seq:05}")
}

pub fn clamp_display_name(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .take(MAX_DISPLAY_NAME_CHARS)
        .collect();
    if cleaned.is_empty() {
        fallback.trim().chars().take(MAX_DISPLAY_NAME_CHARS).collect()
    } else {
        cleaned
    }
}

pub fn clamp_room_name(raw: &str) -> String {
    let cleaned: String = raw.trim().chars().take(MAX_ROOM_NAME_CHARS).collect();
    if cleaned.is_empty() {
        "Phòng nghe chung".into()
    } else {
        cleaned
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamPermissions {
    pub can_control_playback: bool,
    pub can_add_queue: bool,
    pub can_edit_queue: bool,
    pub can_manage_members: bool,
}

impl JamPermissions {
    pub const fn host() -> Self {
        Self {
            can_control_playback: true,
            can_add_queue: true,
            can_edit_queue: true,
            can_manage_members: true,
        }
    }

    pub const fn member() -> Self {
        Self {
            can_control_playback: false,
            can_add_queue: true,
            can_edit_queue: false,
            can_manage_members: false,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamRole {
    pub id: String,
    pub name: String,
    pub color: String,
    pub is_system: bool,
    pub permissions: JamPermissions,
}

pub fn default_roles() -> Vec<JamRole> {
    vec![
        JamRole {
            id: "host".into(),
            name: "Chủ phòng".into(),
            color: "#F59E0B".into(),
            is_system: true,
            permissions: JamPermissions::host(),
        },
        JamRole {
            id: "member".into(),
            name: "Thành viên".into(),
            color: "#94A3B8".into(),
            is_system: true,
            permissions: JamPermissions::member(),
        },
    ]
}

fn generate_role_id(name: &str) -> String {
    let digest = entropy_digest(name);
    let hex: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!("role_{hex}")
}

fn generate_item_id(prefix: &str, seed: &str) -> String {
    let digest = entropy_digest(seed);
    let hex: String = digest[..5].iter().map(|b| format!("{b:02x}")).collect();
    format!("{prefix}_{hex}")
}

pub fn make_queue_id(track_id: &str) -> String {
    generate_item_id("q", track_id)
}

pub fn make_reaction_id(sender_uid: &str) -> String {
    generate_item_id("r", sender_uid)
}

pub fn make_chat_message_id(sender_uid: &str) -> String {
    generate_item_id("m", sender_uid)
}

pub fn make_voice_session_id(uid: &str) -> String {
    generate_item_id("vs", uid)
}

pub fn make_track_epoch() -> String {
    generate_item_id("ep", "sora-jam-epoch")
}

pub fn format_chat_hhmm(sent_at_ms: i64) -> String {
    if sent_at_ms <= 0 {
        return String::new();
    }
    DateTime::from_timestamp_millis(sent_at_ms)
        .map(|utc| utc.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default()
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub thumbnail: String,
    pub duration: u32,
}

impl From<&Track> for JamTrack {
    fn from(track: &Track) -> Self {
        Self {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            thumbnail: track.thumbnail.clone(),
            duration: track.duration,
        }
    }
}

impl From<&JamTrack> for Track {
    fn from(track: &JamTrack) -> Self {
        Self {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration: track.duration,
            thumbnail: track.thumbnail.clone(),
            source: "ytm-direct".into(),
            path: None,
            lyrics: None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamPlayback {
    pub track: Option<JamTrack>,
    pub is_playing: bool,
    pub anchor_position_ms: u64,
    pub anchor_server_ms: i64,
    #[serde(default = "default_playback_rate")]
    pub playback_rate: f64,
    pub lyric_offset_ms: i32,
    #[serde(default = "default_sync_phase")]
    pub sync_phase: String,
    pub track_epoch: String,
    pub prepare_deadline_ms: i64,
    pub ready_map: std::collections::BTreeMap<String, String>,
    #[serde(default = "default_sync_mode")]
    pub sync_mode: String,
    pub resolved_track_id: String,
}

impl Default for JamPlayback {
    fn default() -> Self {
        Self {
            track: None,
            is_playing: false,
            anchor_position_ms: 0,
            anchor_server_ms: 0,
            playback_rate: 1.0,
            lyric_offset_ms: 0,
            sync_phase: default_sync_phase(),
            track_epoch: String::new(),
            prepare_deadline_ms: 0,
            ready_map: std::collections::BTreeMap::new(),
            sync_mode: default_sync_mode(),
            resolved_track_id: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncBarrierSummary {
    pub effective_mode: &'static str,
    pub active_count: usize,
    pub ready_count: usize,
    pub failed_count: usize,
    pub pending_count: usize,
    pub required_count: usize,
    pub should_commit_go: bool,
    pub lead_ms: i64,
    pub deadline_remaining_ms: i64,
}

pub fn normalize_sync_mode(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "strict" => "strict",
        "quorum" => "quorum",
        "live" => "live",
        _ => "auto",
    }
}

pub fn resolve_effective_sync_mode(sync_mode: &str, active_count: usize) -> &'static str {
    match normalize_sync_mode(sync_mode) {
        "strict" => "strict",
        "quorum" => "quorum",
        "live" => "live",
        _ => {
            if active_count <= 6 {
                "strict"
            } else if active_count <= 15 {
                "quorum"
            } else {
                "live"
            }
        }
    }
}

pub fn active_member_uids(
    members: &[JamMember],
    now_server_ms: i64,
    host_uid: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    for m in members {
        if m.uid.is_empty() {
            continue;
        }
        let fresh = m.last_seen_ms <= 0
            || now_server_ms <= 0
            || now_server_ms.saturating_sub(m.last_seen_ms) <= SYNC_ACTIVE_TTL_MS
            || m.uid == host_uid;
        if fresh && !out.iter().any(|u: &String| u == &m.uid) {
            out.push(m.uid.clone());
        }
    }
    if out.is_empty() && !host_uid.is_empty() {
        out.push(host_uid.to_owned());
    }
    out
}

pub fn evaluate_sync_barrier(
    playback: &JamPlayback,
    members: &[JamMember],
    now_server_ms: i64,
    host_uid: &str,
) -> SyncBarrierSummary {
    let active = active_member_uids(members, now_server_ms, host_uid);
    let active_count = active.len().max(1);
    let effective_mode = resolve_effective_sync_mode(&playback.sync_mode, active_count);
    let mut ready_count = 0usize;
    let mut failed_count = 0usize;
    for uid in &active {
        match playback.ready_map.get(uid).map(String::as_str) {
            Some("r") => ready_count += 1,
            Some("f") => failed_count += 1,
            _ => {}
        }
    }
    let eligible = active_count.saturating_sub(failed_count);
    let responded = ready_count + failed_count;
    let pending_count = active_count.saturating_sub(responded);
    let required_count = match effective_mode {
        "strict" => eligible,
        "quorum" => ((eligible as f64) * 0.8).ceil() as usize,
        _ => 1,
    }
    .max(if eligible == 0 { 0 } else { 1 });
    let deadline_remaining_ms = if playback.prepare_deadline_ms > 0 && now_server_ms > 0 {
        playback.prepare_deadline_ms.saturating_sub(now_server_ms).max(0)
    } else {
        0
    };
    let timed_out = playback.sync_phase == "preparing"
        && playback.prepare_deadline_ms > 0
        && now_server_ms >= playback.prepare_deadline_ms;
    let should_commit_go = if playback.sync_phase != "preparing" {
        false
    } else if timed_out || active_count <= 1 || eligible == 0 || effective_mode == "live" {
        true
    } else if effective_mode == "quorum" {
        ready_count >= required_count
    } else {
        ready_count >= eligible
    };
    let lead_ms = if active_count <= 6 {
        SYNC_GO_LEAD_SMALL_MS
    } else {
        SYNC_GO_LEAD_LARGE_MS
    };
    SyncBarrierSummary {
        effective_mode,
        active_count,
        ready_count,
        failed_count,
        pending_count,
        required_count,
        should_commit_go,
        lead_ms,
        deadline_remaining_ms,
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamQueueItem {
    pub queue_id: String,
    pub track: JamTrack,
    pub added_by_uid: String,
    pub added_by_name: String,
    pub added_by_role_name: String,
    pub added_by_role_color: String,
    pub added_at_ms: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamReaction {
    pub id: String,
    pub emoji: String,
    pub sender_uid: String,
    pub sender_name: String,
    pub role_color: String,
    pub sent_at_ms: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamMemberSession {
    pub session_id: String,
    #[serde(default = "default_platform")]
    pub platform: String,
    pub joined_at_ms: i64,
}

pub fn sanitize_session_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() < 8
        || trimmed.len() > 40
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return String::new();
    }
    trimmed.to_owned()
}

pub fn generate_session_id() -> String {
    let digest = entropy_digest("sora-jam-client-session");
    let mut out = String::with_capacity(24);
    for b in digest.iter().take(12) {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn sanitize_jam_avatar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_ROOM_AVATAR_CHARS {
        return String::new();
    }
    let b64 = trimmed
        .strip_prefix("data:image/jpeg;base64,")
        .or_else(|| trimmed.strip_prefix("data:image/png;base64,"))
        .or_else(|| trimmed.strip_prefix("data:image/webp;base64,"));
    let Some(payload) = b64 else {
        return String::new();
    };
    if payload.is_empty()
        || !payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
    {
        return String::new();
    }
    trimmed.to_owned()
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamState {
    pub playback: JamPlayback,
    pub queue: Vec<JamQueueItem>,
    #[serde(default = "default_roles_vec")]
    pub roles: Vec<JamRole>,
    pub reactions: Vec<JamReaction>,
    pub kicked_uids: Vec<String>,
    pub member_sessions: std::collections::BTreeMap<String, JamMemberSession>,
    pub member_avatars: std::collections::BTreeMap<String, String>,
}

impl Default for JamState {
    fn default() -> Self {
        Self {
            playback: JamPlayback::default(),
            queue: Vec::new(),
            roles: default_roles(),
            reactions: Vec::new(),
            kicked_uids: Vec::new(),
            member_sessions: std::collections::BTreeMap::new(),
            member_avatars: std::collections::BTreeMap::new(),
        }
    }
}

impl JamState {
    pub fn ensure_system_roles(&mut self) {
        for sys in default_roles() {
            if let Some(existing) = self.roles.iter_mut().find(|r| r.id == sys.id) {
                existing.is_system = true;
                if sys.id == "host" {
                    existing.permissions = JamPermissions::host();
                }
                if !is_valid_hex_color(&existing.color) {
                    existing.color = sys.color;
                }
                if existing.name.trim().is_empty() {
                    existing.name = sys.name;
                }
            } else {
                self.roles.insert(0, sys);
            }
        }
    }

    pub fn role_by_id(&self, role_id: &str) -> Option<&JamRole> {
        self.roles.iter().find(|r| r.id == role_id)
    }

    pub fn role_for_member(&self, member: &JamMember) -> JamRole {
        if let Some(role) = self.role_by_id(&member.role_id) {
            return role.clone();
        }
        if let Some(fallback) = self.role_by_id("member") {
            return fallback.clone();
        }
        default_roles()
            .into_iter()
            .find(|r| r.id == "member")
            .expect("default member role")
    }

    pub fn permissions_for_member(&self, member: &JamMember) -> JamPermissions {
        self.role_for_member(member).permissions
    }

    pub fn add_role(
        &mut self,
        name: &str,
        color: &str,
        permissions: JamPermissions,
    ) -> Result<JamRole, String> {
        self.ensure_system_roles();
        if self.roles.len() >= MAX_ROLES_PER_ROOM {
            return Err(format!("Mỗi phòng tối đa {MAX_ROLES_PER_ROOM} role."));
        }
        let clean_name = name.trim();
        if clean_name.is_empty() || clean_name.chars().count() > MAX_ROLE_NAME_CHARS {
            return Err(format!(
                "Tên role phải từ 1 đến {MAX_ROLE_NAME_CHARS} ký tự."
            ));
        }
        let clean_color = normalize_hex_color(color)
            .ok_or_else(|| "Mã màu role phải đúng định dạng #RRGGBB.".to_owned())?;
        let mut id = generate_role_id(clean_name);
        while self.roles.iter().any(|r| r.id == id) {
            id = generate_role_id(&id);
        }
        let role = JamRole {
            id,
            name: clean_name.to_owned(),
            color: clean_color,
            is_system: false,
            permissions,
        };
        self.roles.push(role.clone());
        Ok(role)
    }

    pub fn update_role(
        &mut self,
        role_id: &str,
        name: Option<&str>,
        color: Option<&str>,
        permissions: Option<JamPermissions>,
    ) -> Result<JamRole, String> {
        let Some(role) = self.roles.iter_mut().find(|r| r.id == role_id) else {
            return Err("Không tìm thấy role.".into());
        };
        if let Some(new_name) = name {
            let clean = new_name.trim();
            if clean.is_empty() || clean.chars().count() > MAX_ROLE_NAME_CHARS {
                return Err(format!(
                    "Tên role phải từ 1 đến {MAX_ROLE_NAME_CHARS} ký tự."
                ));
            }
            role.name = clean.to_owned();
        }
        if let Some(new_color) = color {
            role.color = normalize_hex_color(new_color)
                .ok_or_else(|| "Mã màu role phải đúng định dạng #RRGGBB.".to_owned())?;
        }
        if let Some(perms) = permissions {
            role.permissions = if role.id == "host" {
                // Prevent host role from accidentally locking out room administration.
                JamPermissions::host()
            } else {
                perms
            };
        }
        Ok(role.clone())
    }

    pub fn delete_role(&mut self, role_id: &str) -> Result<(), String> {
        let Some(pos) = self.roles.iter().position(|r| r.id == role_id) else {
            return Err("Không tìm thấy role.".into());
        };
        if self.roles[pos].is_system || matches!(role_id, "host" | "member") {
            return Err("Không thể xóa role mặc định của hệ thống.".into());
        }
        self.roles.remove(pos);
        Ok(())
    }

    pub fn push_queue_item(&mut self, item: JamQueueItem) -> Result<(), String> {
        if item.track.id.trim().is_empty() {
            return Err("Bài hát không hợp lệ.".into());
        }
        if self.queue.len() >= MAX_QUEUE_ITEMS {
            return Err(format!("Hàng chờ chung tối đa {MAX_QUEUE_ITEMS} bài."));
        }
        self.queue.push(item);
        Ok(())
    }

    pub fn push_queue_batch(&mut self, items: Vec<JamQueueItem>) -> usize {
        let mut existing: std::collections::HashSet<String> = self
            .queue
            .iter()
            .filter_map(|it| {
                let id = it.track.id.trim();
                (!id.is_empty()).then(|| id.to_owned())
            })
            .collect();
        let mut added = 0usize;
        for item in items {
            if self.queue.len() >= MAX_QUEUE_ITEMS {
                break;
            }
            let tid = item.track.id.trim();
            if tid.is_empty() || tid.starts_with("local::") || !existing.insert(tid.to_owned()) {
                continue;
            }
            self.queue.push(item);
            added += 1;
        }
        added
    }

    pub fn clear_queue(&mut self) -> usize {
        let removed = self.queue.len();
        self.queue.clear();
        removed
    }

    pub fn set_member_session(
        &mut self,
        uid: &str,
        session_id: &str,
        platform: &str,
        joined_at_ms: i64,
    ) {
        let clean_uid: String = uid.trim().chars().take(128).collect();
        let clean_sid = sanitize_session_id(session_id);
        if clean_uid.is_empty() || clean_sid.is_empty() {
            return;
        }
        let clean_plat = if platform.trim().eq_ignore_ascii_case("mobile") {
            "mobile".to_owned()
        } else {
            "pc".to_owned()
        };
        self.member_sessions.insert(
            clean_uid,
            JamMemberSession {
                session_id: clean_sid,
                platform: clean_plat,
                joined_at_ms: joined_at_ms.max(0),
            },
        );
        self.trim_member_sessions();
    }

    pub fn set_member_avatar(&mut self, uid: &str, avatar: &str) {
        let clean_uid: String = uid.trim().chars().take(128).collect();
        if clean_uid.is_empty() {
            return;
        }
        let clean_av = sanitize_jam_avatar(avatar);
        if clean_av.is_empty() {
            self.member_avatars.remove(&clean_uid);
        } else {
            self.member_avatars.insert(clean_uid, clean_av);
            self.trim_member_avatars();
        }
    }

    fn trim_member_sessions(&mut self) {
        let mut clean = std::collections::BTreeMap::new();
        for (raw_uid, entry) in std::mem::take(&mut self.member_sessions) {
            let uid: String = raw_uid.trim().chars().take(128).collect();
            let sid = sanitize_session_id(&entry.session_id);
            if uid.is_empty() || sid.is_empty() {
                continue;
            }
            let plat = if entry.platform.trim().eq_ignore_ascii_case("mobile") {
                "mobile".to_owned()
            } else {
                "pc".to_owned()
            };
            clean.insert(
                uid,
                JamMemberSession {
                    session_id: sid,
                    platform: plat,
                    joined_at_ms: entry.joined_at_ms.max(0),
                },
            );
        }
        if clean.len() > MAX_MEMBER_SESSIONS {
            let mut entries: Vec<(String, JamMemberSession)> = clean.into_iter().collect();
            entries.sort_by(|a, b| (a.1.joined_at_ms, &a.0).cmp(&(b.1.joined_at_ms, &b.0)));
            let keep_from = entries.len() - MAX_MEMBER_SESSIONS;
            clean = entries.into_iter().skip(keep_from).collect();
        }
        self.member_sessions = clean;
    }

    fn trim_member_avatars(&mut self) {
        let mut clean = std::collections::BTreeMap::new();
        for (raw_uid, raw_av) in std::mem::take(&mut self.member_avatars) {
            let uid: String = raw_uid.trim().chars().take(128).collect();
            if uid.is_empty() {
                continue;
            }
            let av = sanitize_jam_avatar(&raw_av);
            if !av.is_empty() {
                clean.insert(uid, av);
            }
        }
        if clean.len() > MAX_MEMBER_AVATARS {
            let sessions = &self.member_sessions;
            let mut entries: Vec<(String, String)> = clean.into_iter().collect();
            entries.sort_by(|a, b| {
                let sa = sessions.get(&a.0);
                let sb = sessions.get(&b.0);
                let ka = (
                    sa.is_some() as u8,
                    sa.map(|s| s.joined_at_ms).unwrap_or(0),
                );
                let kb = (
                    sb.is_some() as u8,
                    sb.map(|s| s.joined_at_ms).unwrap_or(0),
                );
                kb.cmp(&ka)
            });
            clean = entries.into_iter().take(MAX_MEMBER_AVATARS).collect();
        }
        self.member_avatars = clean;
    }

    pub fn sanitize(&mut self) {
        self.ensure_system_roles();
        if self.queue.len() > MAX_QUEUE_ITEMS {
            self.queue.truncate(MAX_QUEUE_ITEMS);
        }
        if self.reactions.len() > MAX_REACTIONS {
            let extra = self.reactions.len() - MAX_REACTIONS;
            self.reactions.drain(..extra);
        }
        if self.kicked_uids.len() > MAX_KICKED_UIDS {
            let extra = self.kicked_uids.len() - MAX_KICKED_UIDS;
            self.kicked_uids.drain(..extra);
        }
        self.trim_member_sessions();
        self.trim_member_avatars();
        self.playback.sync_mode = normalize_sync_mode(&self.playback.sync_mode).to_owned();
        if !SYNC_PHASES.contains(&self.playback.sync_phase.as_str()) {
            self.playback.sync_phase = "idle".to_owned();
        }
        self.playback.ready_map.retain(|k, v| {
            !k.trim().is_empty() && SYNC_READY_STATES.contains(&v.as_str())
        });
        while self.playback.ready_map.len() > MAX_SYNC_READY_ENTRIES {
            if let Some(first_key) = self.playback.ready_map.keys().next().cloned() {
                self.playback.ready_map.remove(&first_key);
            } else {
                break;
            }
        }
    }

    pub fn remove_queue_item(&mut self, queue_id: &str) -> bool {
        let before = self.queue.len();
        self.queue.retain(|item| item.queue_id != queue_id);
        self.queue.len() != before
    }

    pub fn push_reaction(&mut self, reaction: JamReaction) -> Result<(), String> {
        if !ALLOWED_REACTIONS.contains(&reaction.emoji.as_str()) {
            return Err("Biểu cảm không được hỗ trợ.".into());
        }
        self.reactions.push(reaction);
        if self.reactions.len() > MAX_REACTIONS {
            let extra = self.reactions.len() - MAX_REACTIONS;
            self.reactions.drain(..extra);
        }
        Ok(())
    }

    pub fn kick_uid(&mut self, uid: &str) {
        let clean = uid.trim();
        if clean.is_empty() {
            return;
        }
        self.kicked_uids.retain(|existing| existing != clean);
        self.kicked_uids.push(clean.to_owned());
        if self.kicked_uids.len() > MAX_KICKED_UIDS {
            let extra = self.kicked_uids.len() - MAX_KICKED_UIDS;
            self.kicked_uids.drain(..extra);
        }
    }

    pub fn is_kicked(&self, uid: &str) -> bool {
        self.kicked_uids.iter().any(|existing| existing == uid)
    }

    pub fn to_state_json(&self) -> Result<String, String> {
        let mut clean = self.clone();
        clean.sanitize();
        let mut encoded = serde_json::to_string(&clean)
            .map_err(|e| format!("Không mã hóa được trạng thái phòng Jam: {e}"))?;
        if encoded.len() > MAX_STATE_JSON_BYTES {
            // Eviction priority: 1) trim reactions -> 2) prune memberAvatars -> 3) trim queue
            if clean.reactions.len() > 6 {
                let extra = clean.reactions.len() - 6;
                clean.reactions.drain(..extra);
                encoded = serde_json::to_string(&clean)
                    .map_err(|e| format!("Không mã hóa được trạng thái phòng Jam: {e}"))?;
            }
            if encoded.len() > MAX_STATE_JSON_BYTES && !clean.member_avatars.is_empty() {
                let active_keys: std::collections::HashSet<String> =
                    clean.member_sessions.keys().cloned().collect();
                clean
                    .member_avatars
                    .retain(|uid, _| active_keys.contains(uid));
                encoded = serde_json::to_string(&clean)
                    .map_err(|e| format!("Không mã hóa được trạng thái phòng Jam: {e}"))?;
                while encoded.len() > MAX_STATE_JSON_BYTES && !clean.member_avatars.is_empty() {
                    let victim = clean
                        .member_avatars
                        .iter()
                        .max_by_key(|(uid, av)| {
                            let joined = clean
                                .member_sessions
                                .get(*uid)
                                .map(|s| s.joined_at_ms)
                                .unwrap_or(0);
                            (av.len(), -joined)
                        })
                        .map(|(uid, _)| uid.clone());
                    if let Some(uid) = victim {
                        clean.member_avatars.remove(&uid);
                    } else {
                        break;
                    }
                    encoded = serde_json::to_string(&clean)
                        .map_err(|e| format!("Không mã hóa được trạng thái phòng Jam: {e}"))?;
                }
            }
            while encoded.len() > MAX_STATE_JSON_BYTES && !clean.queue.is_empty() {
                clean.queue.pop();
                encoded = serde_json::to_string(&clean)
                    .map_err(|e| format!("Không mã hóa được trạng thái phòng Jam: {e}"))?;
            }
            if encoded.len() > MAX_STATE_JSON_BYTES {
                return Err("Dữ liệu phòng Jam vượt giới hạn dung lượng Firestore.".into());
            }
        }
        Ok(encoded)
    }

    pub fn from_state_json(raw: &str) -> Result<Self, String> {
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        let mut parsed: Self = serde_json::from_str(raw)
            .map_err(|e| format!("Không đọc được trạng thái phòng Jam: {e}"))?;
        parsed.sanitize();
        Ok(parsed)
    }
}

pub const MAX_CHAT_TEXT_CHARS: usize = 500;
pub const MAX_CHAT_MESSAGES: usize = 80;
pub const MAX_SDP_CHARS: usize = 25_000;
pub const VOICE_PEER_TTL_MS: i64 = 45_000;
pub const VOICE_HEARTBEAT_INTERVAL_MS: i64 = 10_000;

fn default_chat_role_color() -> String {
    "#94A3B8".to_owned()
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamChatMessage {
    pub id: String,
    pub uid: String,
    pub display_name: String,
    pub role_name: String,
    #[serde(default = "default_chat_role_color")]
    pub role_color: String,
    #[serde(default = "default_platform")]
    pub platform: String,
    pub text: String,
    pub sent_at_ms: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamVoicePeer {
    pub uid: String,
    pub display_name: String,
    pub role_name: String,
    #[serde(default = "default_chat_role_color")]
    pub role_color: String,
    #[serde(default = "default_platform")]
    pub platform: String,
    pub muted: bool,
    pub deafened: bool,
    pub speaking: bool,
    pub session_id: String,
    pub joined_at_ms: i64,
    pub last_seen_ms: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamVoiceSignal {
    pub from_uid: String,
    pub to_uid: String,
    pub session_id: String,
    pub kind: String,
    pub sdp: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamMember {
    pub uid: String,
    pub display_name: String,
    pub role_id: String,
    pub joined_at_ms: i64,
    pub last_seen_ms: i64,
    #[serde(default = "default_platform")]
    pub platform: String,
}

impl Default for JamMember {
    fn default() -> Self {
        Self {
            uid: String::new(),
            display_name: String::new(),
            role_id: "member".into(),
            joined_at_ms: 0,
            last_seen_ms: 0,
            platform: default_platform(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JamRoom {
    pub room_code: String,
    pub name: String,
    pub host_uid: String,
    #[serde(default = "default_revision")]
    pub revision: u64,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub state: JamState,
    pub members: Vec<JamMember>,
}

impl Default for JamRoom {
    fn default() -> Self {
        Self {
            room_code: String::new(),
            name: String::new(),
            host_uid: String::new(),
            revision: 1,
            created_at_ms: 0,
            updated_at_ms: 0,
            state: JamState::default(),
            members: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GuestSession {
    pub uid: String,
    pub id_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub guest_name: String,
}

impl GuestSession {
    pub fn is_expired(&self, now_unix_secs: i64) -> bool {
        self.id_token.trim().is_empty() || now_unix_secs.saturating_add(60) >= self.expires_at
    }

    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        match File::open(path) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let directory = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(file.as_file_mut(), self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClockSync {
    pub offset_ms: i64,
    pub rtt_ms: u64,
    pub last_sync_ms: i64,
    pub precise: bool,
    #[serde(skip)]
    samples_ms: [i64; 5],
    #[serde(skip)]
    samples_rtt: [u64; 5],
    #[serde(skip)]
    samples_off: [i64; 5],
    #[serde(skip)]
    sample_len: u8,
    #[serde(skip)]
    sample_idx: u8,
}

impl ClockSync {
    pub fn update_from_server_ms(
        &mut self,
        client_send_ms: i64,
        client_recv_ms: i64,
        server_ms: i64,
        precise: bool,
    ) -> bool {
        if !precise && self.precise {
            return false;
        }
        let rtt = (client_recv_ms - client_send_ms).max(0) as u64;
        let midpoint = client_send_ms.saturating_add((rtt / 2) as i64);
        let sample_offset = server_ms.saturating_sub(midpoint);
        if precise {
            let idx = (self.sample_idx as usize) % 5;
            self.samples_ms[idx] = client_recv_ms;
            self.samples_rtt[idx] = rtt;
            self.samples_off[idx] = sample_offset;
            self.sample_idx = ((idx + 1) % 5) as u8;
            if self.sample_len < 5 {
                self.sample_len += 1;
            }
            let cutoff = client_recv_ms.saturating_sub(60_000);
            let mut best_rtt = u64::MAX;
            let mut best_off = sample_offset;
            for i in 0..usize::from(self.sample_len) {
                if self.samples_ms[i] >= cutoff && self.samples_rtt[i] < best_rtt {
                    best_rtt = self.samples_rtt[i];
                    best_off = self.samples_off[i];
                }
            }
            if !self.precise
                || self.last_sync_ms <= 0
                || self.needs_resync(client_recv_ms)
                || (best_off - self.offset_ms).abs() > 150
            {
                self.offset_ms = best_off;
                self.rtt_ms = if best_rtt == u64::MAX { rtt } else { best_rtt };
            } else {
                let blended = (self.offset_ms as f64) * 0.65 + (best_off as f64) * 0.35;
                self.offset_ms = blended.round() as i64;
                self.rtt_ms = if best_rtt == u64::MAX { rtt } else { best_rtt };
            }
            self.last_sync_ms = client_recv_ms;
            self.precise = true;
            return true;
        }
        self.offset_ms = sample_offset;
        self.rtt_ms = rtt;
        self.last_sync_ms = client_recv_ms;
        self.precise = false;
        true
    }

    pub fn update_from_rfc3339(
        &mut self,
        client_send_ms: i64,
        client_recv_ms: i64,
        rfc3339: &str,
    ) -> bool {
        let Ok(server_dt) = DateTime::parse_from_rfc3339(rfc3339.trim()) else {
            return false;
        };
        self.update_from_server_ms(client_send_ms, client_recv_ms, server_dt.timestamp_millis(), true)
    }

    pub fn update_from_server_date(
        &mut self,
        client_send_ms: i64,
        client_recv_ms: i64,
        http_date_rfc2822: &str,
    ) -> bool {
        let Ok(server_dt) = DateTime::parse_from_rfc2822(http_date_rfc2822.trim()) else {
            return false;
        };
        self.update_from_server_ms(client_send_ms, client_recv_ms, server_dt.timestamp_millis(), false)
    }

    pub fn server_now_ms(&self, local_now_ms: i64) -> i64 {
        local_now_ms.saturating_add(self.offset_ms)
    }

    pub fn needs_resync(&self, local_now_ms: i64) -> bool {
        self.last_sync_ms == 0
            || local_now_ms.saturating_sub(self.last_sync_ms) >= CLOCK_RESYNC_INTERVAL_MS
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DriftAction {
    None,
    NudgeSpeed(f64),
    Seek(u64),
}

pub fn compute_target_ms(playback: &JamPlayback, local_now_ms: i64, clock_offset_ms: i64) -> u64 {
    if !playback.is_playing {
        return playback.anchor_position_ms;
    }
    let server_now = local_now_ms.saturating_add(clock_offset_ms);
    let elapsed_ms = (server_now.saturating_sub(playback.anchor_server_ms)).max(0) as f64;
    let rate = if playback.playback_rate.is_finite() && playback.playback_rate > 0.0 {
        playback.playback_rate
    } else {
        1.0
    };
    (playback.anchor_position_ms as f64 + elapsed_ms * rate)
        .max(0.0)
        .round() as u64
}

pub fn compute_drift_action(target_ms: u64, actual_ms: u64) -> DriftAction {
    let diff = i128::from(target_ms) - i128::from(actual_ms);
    let abs_diff = diff.unsigned_abs();
    if abs_diff <= u128::from(DRIFT_IGNORE_MS) {
        DriftAction::None
    } else if abs_diff <= u128::from(DRIFT_NUDGE_MAX_MS) {
        let delta = ((abs_diff as f64) / 1800.0).clamp(DRIFT_NUDGE_MIN, DRIFT_NUDGE_MAX);
        let raw = if diff > 0 { 1.0 + delta } else { 1.0 - delta };
        let rounded = (raw * 1000.0).round() / 1000.0;
        DriftAction::NudgeSpeed(rounded)
    } else {
        DriftAction::Seek(target_ms.saturating_add(DRIFT_SEEK_LEAD_MS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_codes_use_unambiguous_6_char_alphabet() {
        for _ in 0..32 {
            let code = generate_room_code();
            assert_eq!(code.len(), 6);
            assert!(is_valid_room_code(&code), "invalid code {code}");
            assert!(!code.contains(['0', 'O', '1', 'I']));
        }
        assert!(is_valid_room_code("ABC239"));
        assert!(!is_valid_room_code("ABC012"));
        assert!(!is_valid_room_code("ABCOI2"));
        assert!(!is_valid_room_code("abc239"));
        assert!(!is_valid_room_code("ABC23"));
        assert_eq!(normalize_room_code("  k7m9p2 "), "K7M9P2");
    }

    #[test]
    fn formats_sequential_guest_names_and_persists_session() {
        assert_eq!(format_guest_name(0), "User-00000");
        assert_eq!(format_guest_name(7), "User-00007");
        assert_eq!(format_guest_name(12345), "User-12345");
        assert_eq!(format_guest_name(123456), "User-123456");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("jam_guest.json");
        assert!(GuestSession::read(&path).unwrap().is_none());

        let guest = GuestSession {
            uid: "anon_uid".into(),
            id_token: "tok".into(),
            refresh_token: "ref".into(),
            expires_at: 2_000,
            guest_name: format_guest_name(42),
        };
        assert!(!guest.is_expired(1_000));
        assert!(guest.is_expired(1_950));
        guest.save(&path).unwrap();
        assert_eq!(GuestSession::read(&path).unwrap().unwrap(), guest);
    }

    #[test]
    fn role_crud_permissions_and_system_role_protection() {
        let mut state = JamState::default();
        assert_eq!(state.roles.len(), 2);
        assert_eq!(DISCORD_COLOR_PALETTE.len(), 12);

        // System roles cannot be deleted.
        assert!(state.delete_role("host").is_err());
        assert!(state.delete_role("member").is_err());

        // Host keeps all permissions even if update tries to revoke.
        let host = state
            .update_role("host", None, Some("#22c55e"), Some(JamPermissions::member()))
            .unwrap();
        assert_eq!(host.color, "#22C55E");
        assert_eq!(host.permissions, JamPermissions::host());

        // Invalid hex color rejected.
        assert!(state.add_role("DJ", "red", JamPermissions::member()).is_err());
        assert!(state.add_role("DJ", "#12345", JamPermissions::member()).is_err());

        // Add DJ role & check member permissions.
        let dj = state
            .add_role(
                "DJ",
                "#38bdf8",
                JamPermissions {
                    can_control_playback: true,
                    can_add_queue: true,
                    can_edit_queue: true,
                    can_manage_members: false,
                },
            )
            .unwrap();
        let member = JamMember {
            uid: "u2".into(),
            display_name: "User-00001".into(),
            role_id: dj.id.clone(),
            ..Default::default()
        };
        assert_eq!(state.role_for_member(&member).name, "DJ");
        assert!(state.permissions_for_member(&member).can_control_playback);
        assert!(!state.permissions_for_member(&member).can_manage_members);

        // Unknown role falls back to member.
        let orphan = JamMember {
            role_id: "deleted_role".into(),
            ..member.clone()
        };
        assert_eq!(state.role_for_member(&orphan).id, "member");
        assert!(!state.permissions_for_member(&orphan).can_control_playback);
        assert!(state.permissions_for_member(&orphan).can_add_queue);

        // Enforce max 10 roles per room.
        while state.roles.len() < MAX_ROLES_PER_ROOM {
            state
                .add_role("Role", "#A855F7", JamPermissions::member())
                .unwrap();
        }
        assert!(
            state
                .add_role("Overflow", "#A855F7", JamPermissions::member())
                .is_err()
        );

        // Custom role can be deleted.
        state.delete_role(&dj.id).unwrap();
        assert_eq!(state.roles.len(), MAX_ROLES_PER_ROOM - 1);
    }

    #[test]
    fn reaction_ring_buffer_and_kicked_cap() {
        let mut state = JamState::default();
        assert!(
            state
                .push_reaction(JamReaction {
                    emoji: "💀".into(),
                    ..Default::default()
                })
                .is_err()
        );
        for i in 0..16 {
            state
                .push_reaction(JamReaction {
                    id: format!("r_{i}"),
                    emoji: ALLOWED_REACTIONS[i % ALLOWED_REACTIONS.len()].into(),
                    sender_uid: "u1".into(),
                    sender_name: "User-00000".into(),
                    role_color: "#F59E0B".into(),
                    sent_at_ms: i as i64,
                })
                .unwrap();
        }
        assert_eq!(state.reactions.len(), MAX_REACTIONS);
        assert_eq!(state.reactions[0].id, "r_4");
        assert_eq!(state.reactions[MAX_REACTIONS - 1].id, "r_15");

        for i in 0..60 {
            state.kick_uid(&format!("uid_{i}"));
        }
        assert_eq!(state.kicked_uids.len(), MAX_KICKED_UIDS);
        assert!(!state.is_kicked("uid_0"));
        assert!(state.is_kicked("uid_59"));
    }

    #[test]
    fn clock_sync_computes_rtt_half_offset() {
        let mut sync = ClockSync::default();
        assert!(sync.needs_resync(1_000));
        // RFC 2822 timestamp = 1700000000s = 1_700_000_000_000 ms
        let send_ms = 1_699_999_999_000i64;
        let recv_ms = 1_699_999_999_200i64; // RTT 200ms, midpoint = ...999_100
        assert!(sync.update_from_server_date(send_ms, recv_ms, "Tue, 14 Nov 2023 22:13:20 GMT"));
        assert!(!sync.precise);
        assert_eq!(sync.rtt_ms, 200);
        assert_eq!(sync.offset_ms, 900);
        assert_eq!(sync.server_now_ms(10_000), 10_900);
        assert!(!sync.needs_resync(recv_ms + 60_000));
        assert!(sync.needs_resync(recv_ms + CLOCK_RESYNC_INTERVAL_MS));
        assert!(!sync.update_from_server_date(0, 100, "not-a-date"));

        // Microsecond RFC 3339 readTime upgrades precision and ignores subsequent coarse HTTP Date
        let mut micro = ClockSync::default();
        assert!(micro.update_from_rfc3339(
            1_700_000_000_000,
            1_700_000_000_060,
            "2023-11-14T22:13:20.480000Z"
        ));
        assert!(micro.precise);
        assert_eq!(micro.rtt_ms, 60);
        assert_eq!(micro.offset_ms, 450);
        assert!(!micro.update_from_server_date(
            1_700_000_000_000,
            1_700_000_000_100,
            "Tue, 14 Nov 2023 22:13:20 GMT"
        ));
        assert_eq!(micro.offset_ms, 450);
    }

    #[test]
    fn three_tier_drift_correction_and_target_calculation() {
        let pb = JamPlayback {
            track: Some(JamTrack {
                id: "abc12345678".into(),
                title: "Track".into(),
                ..Default::default()
            }),
            is_playing: true,
            anchor_position_ms: 10_000,
            anchor_server_ms: 100_000,
            playback_rate: 1.0,
            lyric_offset_ms: 0,
            ..Default::default()
        };
        assert_eq!(compute_target_ms(&pb, 104_500, 500), 15_000);
        let paused = JamPlayback {
            is_playing: false,
            ..pb.clone()
        };
        assert_eq!(compute_target_ms(&paused, 120_000, 500), 10_000);

        // Tier 1: <= 40ms ignored (tight unison lock)
        assert_eq!(compute_drift_action(10_000, 10_000), DriftAction::None);
        assert_eq!(compute_drift_action(10_040, 10_000), DriftAction::None);
        assert_eq!(compute_drift_action(10_000, 10_040), DriftAction::None);
        // Tier 2: 40 < |d| <= 900ms proportional PLL nudge (1.5%..6.0%)
        assert_eq!(
            compute_drift_action(10_180, 10_000),
            DriftAction::NudgeSpeed(1.06)
        );
        assert_eq!(
            compute_drift_action(10_000, 10_054),
            DriftAction::NudgeSpeed(0.97)
        );
        // Tier 3: > 900ms hard seek with +120ms lead
        assert_eq!(
            compute_drift_action(12_000, 10_000),
            DriftAction::Seek(12_100)
        );
        assert_eq!(
            compute_drift_action(10_000, 12_000),
            DriftAction::Seek(10_100)
        );
    }

    #[test]
    fn serde_camelcase_wire_compatibility_matches_pc_contract() {
        let mut state = JamState::default();
        state.playback = JamPlayback {
            track: Some(JamTrack {
                id: "UyBrEfSNaik".into(),
                title: "Neu Nhu Ta Chang Con".into(),
                artist: "Artist".into(),
                album: "Album".into(),
                thumbnail: "https://example.com/a.jpg".into(),
                duration: 215,
            }),
            is_playing: true,
            anchor_position_ms: 42_000,
            anchor_server_ms: 1_700_000_000_000,
            playback_rate: 1.0,
            lyric_offset_ms: -250,
            ..Default::default()
        };
        let encoded = state.to_state_json().unwrap();
        let val: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(val["playback"]["isPlaying"], true);
        assert_eq!(val["playback"]["anchorPositionMs"], 42_000);
        assert_eq!(val["playback"]["anchorServerMs"], 1_700_000_000_000i64);
        assert_eq!(val["playback"]["lyricOffsetMs"], -250);
        assert_eq!(val["roles"][0]["isSystem"], true);
        assert_eq!(val["roles"][0]["permissions"]["canControlPlayback"], true);
        assert_eq!(val["roles"][1]["permissions"]["canAddQueue"], true);
        assert_eq!(val["roles"][1]["permissions"]["canControlPlayback"], false);
        assert!(val.get("kickedUids").is_some());

        let decoded = JamState::from_state_json(&encoded).unwrap();
        assert_eq!(decoded, state);
    }

    #[test]
    fn chat_and_voice_structs_serialize_camelcase_and_bounded_ids() {
        let msg_id = make_chat_message_id("uid_test");
        assert!(msg_id.starts_with("m_"));
        assert!(msg_id.len() <= 40);
        let vs_id = make_voice_session_id("uid_test");
        assert!(vs_id.starts_with("vs_"));
        assert!(vs_id.len() <= 40);

        let peer = JamVoicePeer {
            uid: "u1".into(),
            display_name: "Alice".into(),
            role_name: "Chủ phòng".into(),
            role_color: "#F59E0B".into(),
            platform: "mobile".into(),
            muted: false,
            deafened: true,
            speaking: false,
            session_id: vs_id.clone(),
            joined_at_ms: 1000,
            last_seen_ms: 2000,
        };
        let peer_json: serde_json::Value = serde_json::to_value(&peer).unwrap();
        assert_eq!(peer_json["displayName"], "Alice");
        assert_eq!(peer_json["roleColor"], "#F59E0B");
        assert_eq!(peer_json["sessionId"], vs_id);
        assert_eq!(peer_json["deafened"], true);

        let sig = JamVoiceSignal {
            from_uid: "u1".into(),
            to_uid: "u2".into(),
            session_id: "vs_1".into(),
            kind: "offer".into(),
            sdp: "v=0".into(),
            created_at_ms: 5000,
        };
        let sig_json: serde_json::Value = serde_json::to_value(&sig).unwrap();
        assert_eq!(sig_json["fromUid"], "u1");
        assert_eq!(sig_json["toUid"], "u2");
        assert_eq!(sig_json["createdAtMs"], 5000);
    }

    #[test]
    fn member_sessions_avatars_batch_clear_and_eviction() {
        let mut state = JamState::default();
        let sid = generate_session_id();
        assert!(!sanitize_session_id(&sid).is_empty());
        state.set_member_session("u_active", &sid, "mobile", 2_000);
        let tiny_av = format!("data:image/jpeg;base64,{}", "A".repeat(64));
        state.set_member_avatar("u_active", &tiny_av);
        state.set_member_avatar("u_inactive", &format!("data:image/jpeg;base64,{}", "B".repeat(64)));
        state.set_member_avatar("u_bad", "https://evil.example/a.jpg");
        assert!(state.member_avatars.contains_key("u_active"));
        assert!(!state.member_avatars.contains_key("u_bad"));

        // Queue batch dedup + clear
        let item1 = JamQueueItem {
            queue_id: "q1".into(),
            track: JamTrack { id: "vid_1".into(), title: "One".into(), artist: "A".into(), album: String::new(), thumbnail: String::new(), duration: 120 },
            ..Default::default()
        };
        let item1_dup = JamQueueItem { queue_id: "q2".into(), ..item1.clone() };
        let item2 = JamQueueItem {
            queue_id: "q3".into(),
            track: JamTrack { id: "vid_2".into(), title: "Two".into(), artist: "B".into(), album: String::new(), thumbnail: String::new(), duration: 130 },
            ..Default::default()
        };
        assert_eq!(state.push_queue_batch(vec![item1, item1_dup, item2]), 2);
        assert_eq!(state.queue.len(), 2);

        // Eviction priority: large avatars trimmed while queue preserved
        for idx in 0..20 {
            let big = format!("data:image/jpeg;base64,{}", "C".repeat(12_000));
            state.set_member_avatar(&format!("bulk_{idx}"), &big);
        }
        let encoded = state.to_state_json().unwrap();
        assert!(encoded.len() <= MAX_STATE_JSON_BYTES);
        let decoded = JamState::from_state_json(&encoded).unwrap();
        assert_eq!(decoded.queue.len(), 2);

        assert_eq!(state.clear_queue(), 2);
        assert!(state.queue.is_empty());
    }

    #[test]
    fn sync_barrier_modes_quorum_failed_and_timeout() {
        assert_eq!(resolve_effective_sync_mode("auto", 2), "strict");
        assert_eq!(resolve_effective_sync_mode("auto", 6), "strict");
        assert_eq!(resolve_effective_sync_mode("auto", 7), "quorum");
        assert_eq!(resolve_effective_sync_mode("auto", 15), "quorum");
        assert_eq!(resolve_effective_sync_mode("auto", 16), "live");
        assert_eq!(resolve_effective_sync_mode("live", 2), "live");
        assert_eq!(resolve_effective_sync_mode("strict", 20), "strict");

        let make_members = |n: usize, now: i64| -> Vec<JamMember> {
            (0..n)
                .map(|i| JamMember {
                    uid: format!("u{i}"),
                    display_name: format!("User {i}"),
                    role_id: if i == 0 { "host".into() } else { "member".into() },
                    joined_at_ms: 1,
                    last_seen_ms: now,
                    platform: "mobile".into(),
                })
                .collect()
        };

        let now = 1_000_000i64;
        let members2 = make_members(2, now);
        let mut pb = JamPlayback {
            sync_phase: "preparing".into(),
            track_epoch: "ep_test01".into(),
            prepare_deadline_ms: now + 7_500,
            sync_mode: "auto".into(),
            ..Default::default()
        };
        pb.ready_map.insert("u0".into(), "r".into());
        let s1 = evaluate_sync_barrier(&pb, &members2, now, "u0");
        assert_eq!(s1.effective_mode, "strict");
        assert_eq!(s1.ready_count, 1);
        assert_eq!(s1.pending_count, 1);
        assert!(!s1.should_commit_go);

        // Failed member must not stall room.
        pb.ready_map.insert("u1".into(), "f".into());
        let s2 = evaluate_sync_barrier(&pb, &members2, now, "u0");
        assert_eq!(s2.failed_count, 1);
        assert_eq!(s2.pending_count, 0);
        assert!(s2.should_commit_go);

        // Timeout forces GO even if still buffering.
        pb.ready_map.insert("u1".into(), "b".into());
        let s3 = evaluate_sync_barrier(&pb, &members2, now + 7_600, "u0");
        assert!(s3.should_commit_go);

        // Quorum 80% for 10 members = 8 ready/failed.
        let members10 = make_members(10, now);
        pb.ready_map.clear();
        for i in 0..7 {
            pb.ready_map.insert(format!("u{i}"), "r".into());
        }
        assert!(!evaluate_sync_barrier(&pb, &members10, now, "u0").should_commit_go);
        pb.ready_map.insert("u7".into(), "r".into());
        let sq = evaluate_sync_barrier(&pb, &members10, now, "u0");
        assert_eq!(sq.effective_mode, "quorum");
        assert_eq!(sq.required_count, 8);
        assert!(sq.should_commit_go);
    }

    #[test]
    fn clock_sync_min_rtt_window_and_legacy_playback_json() {
        let mut sync = ClockSync::default();
        assert!(sync.update_from_server_ms(1_000, 1_040, 2_020, true)); // rtt=40, off=1000
        assert_eq!(sync.rtt_ms, 40);
        assert_eq!(sync.offset_ms, 1000);
        // Noisy high-RTT spike should NOT overwrite cleaner 40ms RTT sample.
        assert!(sync.update_from_server_ms(2_000, 2_400, 3_300, true)); // rtt=400, off=1100
        assert_eq!(sync.rtt_ms, 40);
        assert_eq!(sync.offset_ms, 1000);

        // Legacy JSON missing new sync fields decodes cleanly with defaults.
        let legacy = r#"{"playback":{"track":null,"isPlaying":true,"anchorPositionMs":500,"anchorServerMs":1000,"playbackRate":1.0,"lyricOffsetMs":0}}"#;
        let state = JamState::from_state_json(legacy).unwrap();
        assert_eq!(state.playback.sync_phase, "idle");
        assert_eq!(state.playback.sync_mode, "auto");
        assert_eq!(state.playback.track_epoch, "");
        assert!(state.playback.ready_map.is_empty());
    }
}
