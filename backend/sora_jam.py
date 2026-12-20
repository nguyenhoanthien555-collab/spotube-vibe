"""Sora Jam — Shared Listening Room backend (Firebase Anonymous Auth + Firestore REST).

100% wire-compatible with Sora Mobile (`mobile/src/jam.rs` & `mobile/app/src/jam_client.rs`)
and deployed `firestore.rules`. Zero new pip dependencies (stdlib + `requests`).
"""
from __future__ import annotations

import copy
import json
import re
import secrets
import threading
import time
import uuid
from dataclasses import dataclass
from datetime import datetime
from email.utils import parsedate_to_datetime
from pathlib import Path
from typing import Any, Callable
from urllib.parse import quote

import requests
from requests.adapters import HTTPAdapter

from .app_state import sanitize_profile_avatar
from .sora_cloud import (
    FIREBASE_API_KEY,
    FIREBASE_PROJECT_ID,
    IDENTITY_BASE,
    SECURE_TOKEN_URL,
    _translate_firebase_error,
)

ROOM_CODE_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"
ROOM_CODE_RE = re.compile(r"^[A-HJ-NP-Z2-9]{6}$")
HEX_COLOR_RE = re.compile(r"^#[0-9A-Fa-f]{6}$")

DISCORD_ROLE_COLORS: list[str] = [
    "#EF4444",
    "#F97316",
    "#F59E0B",
    "#22C55E",
    "#14B8A6",
    "#38BDF8",
    "#6366F1",
    "#A855F7",
    "#EC4899",
    "#FB7185",
    "#EAB308",
    "#94A3B8",
]

ALLOWED_REACTIONS: list[str] = ["🔥", "❤️", "✨", "😭", "🎧"]

MAX_ROOM_NAME_CHARS = 60
MAX_DISPLAY_NAME_CHARS = 60
MAX_ROLE_NAME_CHARS = 32
MAX_ROLE_ID_CHARS = 32
MAX_QUEUE_ITEMS = 100
MAX_ROLES = 10
MAX_REACTIONS = 12
MAX_KICKED_UIDS = 50
MAX_MEMBER_SESSIONS = 64
MAX_MEMBER_AVATARS = 24
MAX_JAM_AVATAR_CHARS = 16_384
MAX_STATE_JSON_CHARS = 220_000
MAX_CHAT_TEXT_CHARS = 500
MAX_CHAT_MESSAGES = 80
MAX_SDP_CHARS = 25_000
VOICE_PEER_TTL_MS = 45_000
VOICE_HEARTBEAT_INTERVAL_MS = 10_000

_SESSION_ID_RE = re.compile(r"^[A-Za-z0-9_-]{1,40}$")

CLOCK_REFRESH_MS = 5 * 60 * 1000
HEARTBEAT_INTERVAL_MS = 12_000
MEMBER_ONLINE_TTL_MS = 90_000
SYNC_ACTIVE_TTL_MS = 35_000
SYNC_PREPARE_TIMEOUT_MS = 7_500
SYNC_GO_LEAD_SMALL_MS = 1_500
SYNC_GO_LEAD_LARGE_MS = 2_000
SYNC_MODES = ("auto", "strict", "quorum", "live")
SYNC_PHASES = ("idle", "preparing", "playing", "paused")
SYNC_READY_STATES = ("b", "r", "f")
MAX_SYNC_READY_ENTRIES = 64

PERMISSION_KEYS = (
    "canControlPlayback",
    "canAddQueue",
    "canEditQueue",
    "canManageMembers",
)


def _now_ms() -> int:
    return int(time.time() * 1000)


def _now_sec() -> int:
    return int(time.time())


def normalize_room_code(code: str) -> str:
    return re.sub(r"[^A-Za-z0-9]", "", str(code or "")).upper()


def is_valid_room_code(code: str) -> bool:
    return bool(ROOM_CODE_RE.fullmatch(str(code or "")))


def generate_room_code() -> str:
    return "".join(secrets.choice(ROOM_CODE_ALPHABET) for _ in range(6))


def generate_client_session_id() -> str:
    return f"cs_{secrets.token_hex(8)}"


def _sanitize_jam_avatar(value: Any) -> str:
    return sanitize_profile_avatar(value, max_chars=MAX_JAM_AVATAR_CHARS)


def format_guest_name(seq: int) -> str:
    return f"User-{max(0, int(seq)):05d}"


def validate_role_color(color: str | None, fallback: str = "#94A3B8") -> str:
    raw = str(color or "").strip()
    if HEX_COLOR_RE.fullmatch(raw):
        return raw.upper()
    return fallback


def sanitize_display_name(name: str | None, fallback: str) -> str:
    clean = " ".join(str(name or "").strip().split())
    if not clean:
        clean = fallback
    return clean[:MAX_DISPLAY_NAME_CHARS] or "User-00000"


def sanitize_room_name(name: str | None, fallback: str = "Phòng nghe Sora") -> str:
    clean = " ".join(str(name or "").strip().split())
    return (clean or fallback)[:MAX_ROOM_NAME_CHARS]


def sanitize_permissions(raw: dict[str, Any] | None, *, default_add_queue: bool = True) -> dict[str, bool]:
    src = raw if isinstance(raw, dict) else {}
    return {
        "canControlPlayback": bool(src.get("canControlPlayback", False)),
        "canAddQueue": bool(src.get("canAddQueue", default_add_queue)),
        "canEditQueue": bool(src.get("canEditQueue", False)),
        "canManageMembers": bool(src.get("canManageMembers", False)),
    }


def default_roles() -> list[dict[str, Any]]:
    return [
        {
            "id": "host",
            "name": "Chủ phòng",
            "color": "#F59E0B",
            "isSystem": True,
            "permissions": {
                "canControlPlayback": True,
                "canAddQueue": True,
                "canEditQueue": True,
                "canManageMembers": True,
            },
        },
        {
            "id": "member",
            "name": "Thành viên",
            "color": "#94A3B8",
            "isSystem": True,
            "permissions": {
                "canControlPlayback": False,
                "canAddQueue": True,
                "canEditQueue": False,
                "canManageMembers": False,
            },
        },
    ]


def default_playback(server_now_ms: int = 0) -> dict[str, Any]:
    return {
        "track": None,
        "isPlaying": False,
        "anchorPositionMs": 0,
        "anchorServerMs": int(server_now_ms or _now_ms()),
        "playbackRate": 1.0,
        "lyricOffsetMs": 0,
        "syncPhase": "idle",
        "trackEpoch": "",
        "prepareDeadlineMs": 0,
        "readyMap": {},
        "syncMode": "auto",
        "resolvedTrackId": "",
    }


def resolve_effective_sync_mode(sync_mode: str, active_count: int) -> str:
    mode = str(sync_mode or "auto").strip().lower()
    if mode in ("strict", "quorum", "live"):
        return mode
    if active_count <= 6:
        return "strict"
    if active_count <= 15:
        return "quorum"
    return "live"


def evaluate_sync_barrier(
    playback: dict[str, Any],
    members: list[dict[str, Any]],
    srv_now_ms: int,
) -> dict[str, Any]:
    """Evaluate active member readiness for the two-phase Ready-Barrier."""
    phase = str(playback.get("syncPhase") or ("playing" if playback.get("isPlaying") else "idle"))
    mode = str(playback.get("syncMode") or "auto")
    if mode not in SYNC_MODES:
        mode = "auto"
    raw_ready = playback.get("readyMap") if isinstance(playback.get("readyMap"), dict) else {}
    active_members = [
        m for m in (members or [])
        if m.get("uid") and (srv_now_ms - int(m.get("lastSeenMs") or 0)) <= SYNC_ACTIVE_TTL_MS
    ]
    active_uids = [str(m["uid"]) for m in active_members]
    active_count = len(active_uids)
    effective_mode = resolve_effective_sync_mode(mode, active_count)

    ready_count = 0
    failed_count = 0
    for uid in active_uids:
        st_code = str(raw_ready.get(uid) or "b")
        if st_code == "r":
            ready_count += 1
        elif st_code == "f":
            failed_count += 1
    eligible = max(0, active_count - failed_count)
    deadline_ms = max(0, int(playback.get("prepareDeadlineMs") or 0))
    remaining_ms = max(0, deadline_ms - srv_now_ms) if phase == "preparing" and deadline_ms > 0 else 0
    timed_out = phase == "preparing" and deadline_ms > 0 and srv_now_ms >= deadline_ms

    barrier_satisfied = False
    if phase == "preparing":
        if timed_out or active_count <= 1 or eligible == 0:
            barrier_satisfied = True
        elif effective_mode == "live":
            barrier_satisfied = True
        elif effective_mode == "quorum":
            import math
            needed = max(1, math.ceil(eligible * 0.8))
            barrier_satisfied = ready_count >= needed
        else:  # strict
            barrier_satisfied = ready_count >= eligible

    return {
        "phase": phase,
        "epoch": str(playback.get("trackEpoch") or ""),
        "mode": mode,
        "effectiveMode": effective_mode,
        "readyCount": ready_count,
        "failedCount": failed_count,
        "activeCount": active_count,
        "eligibleCount": eligible,
        "deadlineMs": deadline_ms,
        "remainingMs": remaining_ms,
        "timedOut": timed_out,
        "shouldCommitGo": barrier_satisfied,
        "resolvedTrackId": str(playback.get("resolvedTrackId") or ""),
        "readyMap": {uid: str(raw_ready.get(uid) or "b") for uid in active_uids[:MAX_SYNC_READY_ENTRIES]},
    }


def default_jam_state(server_now_ms: int = 0) -> dict[str, Any]:
    return {
        "playback": default_playback(server_now_ms),
        "queue": [],
        "roles": default_roles(),
        "reactions": [],
        "kickedUids": [],
        "memberSessions": {},
        "memberAvatars": {},
    }


def sanitize_jam_track(track: dict[str, Any] | None) -> dict[str, Any] | None:
    if not isinstance(track, dict):
        return None
    tid = str(track.get("id") or "").strip()
    title = str(track.get("title") or "").strip()
    if not tid or not title or tid.startswith("local::"):
        return None
    thumb = str(track.get("thumbnail") or "").strip()
    if thumb and not (thumb.startswith("https://") or thumb.startswith("http://")):
        thumb = ""
    try:
        dur = max(0, min(86400, int(track.get("duration") or 0)))
    except (TypeError, ValueError):
        dur = 0
    return {
        "id": tid[:120],
        "title": title[:300],
        "artist": str(track.get("artist") or "Unknown Artist").strip()[:300],
        "album": str(track.get("album") or "").strip()[:300],
        "thumbnail": thumb[:1200],
        "duration": dur,
    }


def _ensure_state_shape(raw: Any) -> dict[str, Any]:
    src = raw if isinstance(raw, dict) else {}
    pb_raw = src.get("playback") if isinstance(src.get("playback"), dict) else {}
    try:
        rate = max(0.5, min(2.0, float(pb_raw.get("playbackRate") or 1.0)))
    except (TypeError, ValueError):
        rate = 1.0
    try:
        offset_ms = max(-2000, min(2000, int(pb_raw.get("lyricOffsetMs") or 0)))
    except (TypeError, ValueError):
        offset_ms = 0
    raw_phase = str(pb_raw.get("syncPhase") or "").strip().lower()
    if raw_phase not in SYNC_PHASES:
        raw_phase = "playing" if pb_raw.get("isPlaying") else ("paused" if sanitize_jam_track(pb_raw.get("track")) else "idle")
    raw_mode = str(pb_raw.get("syncMode") or "auto").strip().lower()
    if raw_mode not in SYNC_MODES:
        raw_mode = "auto"
    raw_ready_map = pb_raw.get("readyMap") if isinstance(pb_raw.get("readyMap"), dict) else {}
    ready_map: dict[str, str] = {}
    for rk, rv in raw_ready_map.items():
        uid_k = str(rk or "").strip()[:128]
        st_v = str(rv or "").strip().lower()
        if uid_k and st_v in SYNC_READY_STATES:
            ready_map[uid_k] = st_v
        if len(ready_map) >= MAX_SYNC_READY_ENTRIES:
            break
    resolved_tid = str(pb_raw.get("resolvedTrackId") or "").strip()[:120]
    playback = {
        "track": sanitize_jam_track(pb_raw.get("track")),
        "isPlaying": bool(pb_raw.get("isPlaying", False)),
        "anchorPositionMs": max(0, int(pb_raw.get("anchorPositionMs") or 0)),
        "anchorServerMs": max(0, int(pb_raw.get("anchorServerMs") or 0)),
        "playbackRate": round(rate, 3),
        "lyricOffsetMs": offset_ms,
        "syncPhase": raw_phase,
        "trackEpoch": str(pb_raw.get("trackEpoch") or "").strip()[:40],
        "prepareDeadlineMs": max(0, int(pb_raw.get("prepareDeadlineMs") or 0)),
        "readyMap": ready_map,
        "syncMode": raw_mode,
        "resolvedTrackId": resolved_tid,
    }

    roles_in = src.get("roles") if isinstance(src.get("roles"), list) else []
    roles: list[dict[str, Any]] = []
    seen_role_ids: set[str] = set()
    for r in roles_in:
        if not isinstance(r, dict):
            continue
        rid = str(r.get("id") or "").strip()[:MAX_ROLE_ID_CHARS]
        rname = str(r.get("name") or "").strip()[:MAX_ROLE_NAME_CHARS]
        if not rid or not rname or rid in seen_role_ids:
            continue
        seen_role_ids.add(rid)
        roles.append(
            {
                "id": rid,
                "name": rname,
                "color": validate_role_color(r.get("color")),
                "isSystem": bool(r.get("isSystem", rid in ("host", "member"))),
                "permissions": sanitize_permissions(r.get("permissions")),
            }
        )
        if len(roles) >= MAX_ROLES:
            break
    # Always guarantee system roles exist with exact baseline privileges
    for sys_role in default_roles():
        if sys_role["id"] not in seen_role_ids:
            roles.insert(0 if sys_role["id"] == "host" else len(roles), sys_role)
    if len(roles) > MAX_ROLES:
        # Preserve system roles when trimming
        sys_only = [r for r in roles if r["id"] in ("host", "member")]
        custom_only = [r for r in roles if r["id"] not in ("host", "member")]
        roles = sys_only + custom_only[: MAX_ROLES - len(sys_only)]

    queue_in = src.get("queue") if isinstance(src.get("queue"), list) else []
    queue: list[dict[str, Any]] = []
    for item in queue_in[:MAX_QUEUE_ITEMS]:
        if not isinstance(item, dict):
            continue
        tr = sanitize_jam_track(item.get("track"))
        if tr is None:
            continue
        queue.append(
            {
                "queueId": str(item.get("queueId") or uuid.uuid4().hex[:12])[:40],
                "track": tr,
                "addedByUid": str(item.get("addedByUid") or "")[:128],
                "addedByName": str(item.get("addedByName") or "User")[:MAX_DISPLAY_NAME_CHARS],
                "addedByRoleName": str(item.get("addedByRoleName") or "Thành viên")[:MAX_ROLE_NAME_CHARS],
                "addedByRoleColor": validate_role_color(item.get("addedByRoleColor")),
                "addedAtMs": max(0, int(item.get("addedAtMs") or 0)),
            }
        )

    rx_in = src.get("reactions") if isinstance(src.get("reactions"), list) else []
    reactions: list[dict[str, Any]] = []
    for r in rx_in[-MAX_REACTIONS:]:
        if not isinstance(r, dict):
            continue
        emoji = str(r.get("emoji") or "")
        if emoji not in ALLOWED_REACTIONS:
            continue
        reactions.append(
            {
                "id": str(r.get("id") or uuid.uuid4().hex[:10])[:40],
                "emoji": emoji,
                "senderUid": str(r.get("senderUid") or "")[:128],
                "senderName": str(r.get("senderName") or "User")[:MAX_DISPLAY_NAME_CHARS],
                "roleColor": validate_role_color(r.get("roleColor")),
                "sentAtMs": max(0, int(r.get("sentAtMs") or 0)),
            }
        )

    kicked_raw = src.get("kickedUids") if isinstance(src.get("kickedUids"), list) else []
    kicked_uids = list(dict.fromkeys(str(u).strip()[:128] for u in kicked_raw if str(u).strip()))[-MAX_KICKED_UIDS:]

    sessions_raw = src.get("memberSessions") if isinstance(src.get("memberSessions"), dict) else {}
    member_sessions: dict[str, dict[str, Any]] = {}
    for raw_uid, raw_entry in sessions_raw.items():
        uid = str(raw_uid or "").strip()[:128]
        if not uid or not isinstance(raw_entry, dict):
            continue
        sid = str(raw_entry.get("sessionId") or "").strip()[:40]
        if not sid or not _SESSION_ID_RE.fullmatch(sid):
            continue
        plat = "mobile" if str(raw_entry.get("platform") or "").strip().lower() == "mobile" else "pc"
        try:
            joined_ms = max(0, int(raw_entry.get("joinedAtMs") or 0))
        except (TypeError, ValueError):
            joined_ms = 0
        member_sessions[uid] = {
            "sessionId": sid,
            "platform": plat,
            "joinedAtMs": joined_ms,
        }
    if len(member_sessions) > MAX_MEMBER_SESSIONS:
        ordered_sessions = sorted(
            member_sessions.items(),
            key=lambda kv: (int(kv[1].get("joinedAtMs") or 0), kv[0]),
        )
        member_sessions = dict(ordered_sessions[-MAX_MEMBER_SESSIONS:])

    avatars_raw = src.get("memberAvatars") if isinstance(src.get("memberAvatars"), dict) else {}
    member_avatars: dict[str, str] = {}
    for raw_uid, raw_av in avatars_raw.items():
        uid = str(raw_uid or "").strip()[:128]
        if not uid:
            continue
        clean_av = _sanitize_jam_avatar(raw_av)
        if clean_av:
            member_avatars[uid] = clean_av
    if len(member_avatars) > MAX_MEMBER_AVATARS:
        # Prioritize active memberSessions (newest first), then remaining entries
        def _av_priority(item: tuple[str, str]) -> tuple[int, int]:
            u = item[0]
            sess = member_sessions.get(u)
            return (1 if sess is not None else 0, int((sess or {}).get("joinedAtMs") or 0))

        ordered_av = sorted(member_avatars.items(), key=_av_priority, reverse=True)
        member_avatars = dict(ordered_av[:MAX_MEMBER_AVATARS])

    return {
        "playback": playback,
        "queue": queue,
        "roles": roles,
        "reactions": reactions,
        "kickedUids": kicked_uids,
        "memberSessions": member_sessions,
        "memberAvatars": member_avatars,
    }


def append_reaction(
    reactions: list[dict[str, Any]],
    emoji: str,
    sender_uid: str,
    sender_name: str,
    role_color: str,
    sent_at_ms: int,
) -> list[dict[str, Any]]:
    if emoji not in ALLOWED_REACTIONS:
        raise ValueError(f"Biểu cảm không hợp lệ. Chỉ hỗ trợ: {' '.join(ALLOWED_REACTIONS)}")
    entry = {
        "id": uuid.uuid4().hex[:10],
        "emoji": emoji,
        "senderUid": str(sender_uid)[:128],
        "senderName": sanitize_display_name(sender_name, "User"),
        "roleColor": validate_role_color(role_color),
        "sentAtMs": max(0, int(sent_at_ms)),
    }
    out = list(reactions or [])
    out.append(entry)
    return out[-MAX_REACTIONS:]


def find_role(state: dict[str, Any], role_id: str) -> dict[str, Any]:
    for r in state.get("roles") or []:
        if r.get("id") == role_id:
            return r
    return default_roles()[1]


def member_has_permission(
    state: dict[str, Any],
    host_uid: str,
    member_uid: str,
    role_id: str,
    permission: str,
) -> bool:
    if member_uid and member_uid == host_uid:
        return True
    role = find_role(state, role_id)
    perms = role.get("permissions") or {}
    return bool(perms.get(permission, False))


def _slug_role_id(name: str, existing_ids: set[str]) -> str:
    ascii_part = re.sub(r"[^a-z0-9]+", "_", name.lower()).strip("_")[:18]
    base = ascii_part or "role"
    if base in ("host", "member"):
        base = f"c_{base}"
    if base not in existing_ids and len(base) <= MAX_ROLE_ID_CHARS:
        return base
    for _ in range(20):
        cand = f"{base[:20]}_{secrets.token_hex(3)}"[:MAX_ROLE_ID_CHARS]
        if cand not in existing_ids:
            return cand
    return f"r_{uuid.uuid4().hex[:10]}"


def create_role_in_state(
    state: dict[str, Any],
    name: str,
    color: str,
    permissions: dict[str, Any] | None,
) -> dict[str, Any]:
    clean_name = " ".join(str(name or "").strip().split())[:MAX_ROLE_NAME_CHARS]
    if not clean_name:
        raise ValueError("Tên role không được để trống.")
    roles = list(state.get("roles") or default_roles())
    if len(roles) >= MAX_ROLES:
        raise ValueError(f"Mỗi phòng chỉ hỗ trợ tối đa {MAX_ROLES} role.")
    existing_ids = {str(r.get("id") or "") for r in roles}
    role = {
        "id": _slug_role_id(clean_name, existing_ids),
        "name": clean_name,
        "color": validate_role_color(color, "#38BDF8"),
        "isSystem": False,
        "permissions": sanitize_permissions(permissions, default_add_queue=True),
    }
    roles.append(role)
    state["roles"] = roles
    return role


def update_role_in_state(
    state: dict[str, Any],
    role_id: str,
    name: str | None = None,
    color: str | None = None,
    permissions: dict[str, Any] | None = None,
) -> dict[str, Any]:
    rid = str(role_id or "").strip()
    for role in state.get("roles") or []:
        if role.get("id") == rid:
            if name is not None:
                clean_name = " ".join(str(name).strip().split())[:MAX_ROLE_NAME_CHARS]
                if not clean_name:
                    raise ValueError("Tên role không được để trống.")
                role["name"] = clean_name
            if color is not None:
                if not HEX_COLOR_RE.fullmatch(str(color).strip()):
                    raise ValueError("Mã màu hex không hợp lệ (ví dụ: #38BDF8).")
                role["color"] = str(color).strip().upper()
            if permissions is not None:
                if rid == "host":
                    # Host role must retain full control
                    role["permissions"] = {k: True for k in PERMISSION_KEYS}
                else:
                    merged = dict(role.get("permissions") or {})
                    for k in PERMISSION_KEYS:
                        if k in permissions:
                            merged[k] = bool(permissions[k])
                    role["permissions"] = sanitize_permissions(merged)
            return dict(role)
    raise LookupError("Không tìm thấy role cần cập nhật.")


def delete_role_in_state(state: dict[str, Any], role_id: str) -> None:
    rid = str(role_id or "").strip()
    if rid in ("host", "member"):
        raise ValueError("Không thể xóa role mặc định của hệ thống.")
    roles = list(state.get("roles") or [])
    next_roles = [r for r in roles if r.get("id") != rid]
    if len(next_roles) == len(roles):
        raise LookupError("Không tìm thấy role cần xóa.")
    state["roles"] = next_roles


# --- Clock sync & 3-tier drift pure helpers ---
DRIFT_IGNORE_MS = 40
DRIFT_NUDGE_MAX_MS = 900
DRIFT_SEEK_LEAD_MS = 100


def parse_http_date_ms(date_header: str | None) -> int | None:
    if not date_header:
        return None
    try:
        dt = parsedate_to_datetime(str(date_header).strip())
        if dt is None:
            return None
        return int(dt.timestamp() * 1000)
    except Exception:
        return None


def parse_iso_timestamp_ms(ts: str | None) -> int | None:
    raw = str(ts or "").strip()
    if not raw:
        return None
    try:
        dt = datetime.fromisoformat(raw.replace("Z", "+00:00"))
        return int(round(dt.timestamp() * 1000))
    except Exception:
        return None


@dataclass
class ClockSync:
    offset_ms: int = 0
    rtt_ms: int = 0
    last_sync_ms: int = 0
    precise: bool = False

    def update_from_server_ms(
        self,
        client_send_ms: int,
        client_recv_ms: int,
        server_ms: int | None,
        *,
        precise: bool = True,
    ) -> bool:
        if server_ms is None:
            return False
        if not precise and self.precise:
            # Never overwrite a microsecond readTime clock with 1-second HTTP Date truncation
            return False
        rtt = max(0, int(client_recv_ms) - int(client_send_ms))
        est_local_mid = int(client_send_ms) + rtt // 2
        sample_offset = int(server_ms - est_local_mid)
        if precise:
            if (
                not self.precise
                or self.last_sync_ms <= 0
                or self.needs_refresh(client_recv_ms)
                or rtt <= self.rtt_ms + 25
            ):
                # Keep sliding window of recent precise samples and bias toward lowest-RTT
                # to eliminate transient Wi-Fi spike jumps.
                hist = getattr(self, "_samples", None)
                if hist is None:
                    hist = []
                    self._samples = hist
                hist.append((int(client_recv_ms), rtt, sample_offset))
                cutoff = int(client_recv_ms) - 60_000
                hist[:] = [s for s in hist[-5:] if s[0] >= cutoff] or [(int(client_recv_ms), rtt, sample_offset)]
                best = min(hist, key=lambda s: s[1])
                if (
                    self.precise
                    and self.last_sync_ms > 0
                    and not self.needs_refresh(client_recv_ms)
                    and abs(best[2] - self.offset_ms) <= 150
                ):
                    self.offset_ms = int(round(self.offset_ms * 0.55 + best[2] * 0.45))
                    self.rtt_ms = best[1]
                else:
                    self.offset_ms = best[2]
                    self.rtt_ms = best[1]
                self.last_sync_ms = int(client_recv_ms)
                self.precise = True
            return True
        self.offset_ms = sample_offset
        self.rtt_ms = rtt
        self.last_sync_ms = int(client_recv_ms)
        self.precise = False
        return True

    def update_from_server_date(
        self,
        client_send_ms: int,
        client_recv_ms: int,
        date_header: str | None,
    ) -> bool:
        server_ms = parse_http_date_ms(date_header)
        return self.update_from_server_ms(client_send_ms, client_recv_ms, server_ms, precise=False)

    def server_now_ms(self, local_now_ms: int | None = None) -> int:
        base = int(local_now_ms if local_now_ms is not None else _now_ms())
        return base + int(self.offset_ms)

    def needs_refresh(self, local_now_ms: int | None = None) -> bool:
        if self.last_sync_ms <= 0:
            return True
        now = int(local_now_ms if local_now_ms is not None else _now_ms())
        return (now - self.last_sync_ms) >= CLOCK_REFRESH_MS


def compute_target_ms(playback: dict[str, Any], local_now_ms: int, clock_offset_ms: int) -> int:
    anchor_pos = max(0, int(playback.get("anchorPositionMs") or 0))
    if not playback.get("isPlaying"):
        return anchor_pos
    anchor_srv = int(playback.get("anchorServerMs") or 0)
    try:
        rate = max(0.5, min(2.0, float(playback.get("playbackRate") or 1.0)))
    except (TypeError, ValueError):
        rate = 1.0
    elapsed = (int(local_now_ms) + int(clock_offset_ms)) - anchor_srv
    return max(0, int(round(anchor_pos + elapsed * rate)))


def compute_drift_action(target_ms: int, actual_ms: int) -> dict[str, Any]:
    d = int(target_ms) - int(actual_ms)
    ad = abs(d)
    if ad <= DRIFT_IGNORE_MS:
        return {"action": "none", "driftMs": d, "rate": 1.0, "seekMs": None}
    if ad <= DRIFT_NUDGE_MAX_MS:
        delta = min(0.06, max(0.015, ad / 1800.0))
        rate = round(1.0 + delta if d > 0 else 1.0 - delta, 3)
        return {
            "action": "nudge",
            "driftMs": d,
            "rate": rate,
            "seekMs": None,
        }
    return {
        "action": "seek",
        "driftMs": d,
        "rate": 1.0,
        "seekMs": max(0, int(target_ms) + DRIFT_SEEK_LEAD_MS),
    }


# --- Firestore REST encoding/decoding (strictly matches firestore.rules) ---
def _fs_int(fields: dict[str, Any], key: str, default: int = 0) -> int:
    val = fields.get(key)
    if isinstance(val, dict) and "integerValue" in val:
        try:
            return int(val["integerValue"])
        except (TypeError, ValueError):
            return default
    return default


def _fs_str(fields: dict[str, Any], key: str, default: str = "") -> str:
    val = fields.get(key)
    if isinstance(val, dict) and "stringValue" in val:
        return str(val["stringValue"])
    return default


def _fs_bool(fields: dict[str, Any], key: str, default: bool = False) -> bool:
    val = fields.get(key)
    if isinstance(val, dict) and "booleanValue" in val:
        return bool(val["booleanValue"])
    return default


def encode_chat_fields(
    *,
    msg_id: str,
    uid: str,
    display_name: str,
    role_name: str,
    role_color: str,
    platform: str,
    text: str,
    sent_at_ms: int,
) -> dict[str, Any]:
    clean_text = "\n".join(ln.rstrip() for ln in str(text or "").replace("\r\n", "\n").split("\n")).strip()
    if not clean_text:
        raise ValueError("Nội dung tin nhắn không được để trống.")
    return {
        "id": {"stringValue": str(msg_id)[:40]},
        "uid": {"stringValue": str(uid)[:128]},
        "displayName": {"stringValue": sanitize_display_name(display_name, "User")},
        "roleName": {"stringValue": (str(role_name or "Thành viên").strip()[:MAX_ROLE_NAME_CHARS] or "Thành viên")},
        "roleColor": {"stringValue": validate_role_color(role_color)},
        "platform": {"stringValue": "mobile" if platform == "mobile" else "pc"},
        "text": {"stringValue": clean_text[:MAX_CHAT_TEXT_CHARS]},
        "sentAtMs": {"integerValue": str(max(0, int(sent_at_ms)))},
    }


def decode_chat_doc(doc: dict[str, Any]) -> dict[str, Any]:
    fields = doc.get("fields") if isinstance(doc.get("fields"), dict) else {}
    return {
        "id": _fs_str(fields, "id", ""),
        "uid": _fs_str(fields, "uid", ""),
        "displayName": _fs_str(fields, "displayName", "User"),
        "roleName": _fs_str(fields, "roleName", "Thành viên"),
        "roleColor": validate_role_color(_fs_str(fields, "roleColor", "#94A3B8")),
        "platform": _fs_str(fields, "platform", "pc"),
        "text": _fs_str(fields, "text", ""),
        "sentAtMs": max(0, _fs_int(fields, "sentAtMs", 0)),
    }


def encode_voice_peer_fields(
    *,
    uid: str,
    display_name: str,
    role_name: str,
    role_color: str,
    platform: str,
    muted: bool,
    deafened: bool,
    speaking: bool,
    session_id: str,
    joined_at_ms: int,
    last_seen_ms: int,
) -> dict[str, Any]:
    return {
        "uid": {"stringValue": str(uid)[:128]},
        "displayName": {"stringValue": sanitize_display_name(display_name, "User")},
        "roleName": {"stringValue": (str(role_name or "Thành viên").strip()[:MAX_ROLE_NAME_CHARS] or "Thành viên")},
        "roleColor": {"stringValue": validate_role_color(role_color)},
        "platform": {"stringValue": "mobile" if platform == "mobile" else "pc"},
        "muted": {"booleanValue": bool(muted)},
        "deafened": {"booleanValue": bool(deafened)},
        "speaking": {"booleanValue": bool(speaking)},
        "sessionId": {"stringValue": str(session_id)[:40]},
        "joinedAtMs": {"integerValue": str(max(0, int(joined_at_ms)))},
        "lastSeenMs": {"integerValue": str(max(0, int(last_seen_ms)))},
    }


def decode_voice_peer_doc(doc: dict[str, Any]) -> dict[str, Any]:
    fields = doc.get("fields") if isinstance(doc.get("fields"), dict) else {}
    return {
        "uid": _fs_str(fields, "uid", ""),
        "displayName": _fs_str(fields, "displayName", "User"),
        "roleName": _fs_str(fields, "roleName", "Thành viên"),
        "roleColor": validate_role_color(_fs_str(fields, "roleColor", "#94A3B8")),
        "platform": _fs_str(fields, "platform", "pc"),
        "muted": _fs_bool(fields, "muted", False),
        "deafened": _fs_bool(fields, "deafened", False),
        "speaking": _fs_bool(fields, "speaking", False),
        "sessionId": _fs_str(fields, "sessionId", ""),
        "joinedAtMs": max(0, _fs_int(fields, "joinedAtMs", 0)),
        "lastSeenMs": max(0, _fs_int(fields, "lastSeenMs", 0)),
    }


def encode_voice_signal_fields(
    *,
    from_uid: str,
    to_uid: str,
    session_id: str,
    kind: str,
    sdp: str,
    created_at_ms: int,
) -> dict[str, Any]:
    clean_kind = str(kind or "").strip().lower()
    if clean_kind not in ("offer", "answer"):
        raise ValueError("Loại tín hiệu WebRTC không hợp lệ.")
    clean_sdp = str(sdp or "")
    if not clean_sdp or len(clean_sdp) > MAX_SDP_CHARS:
        raise ValueError("SDP WebRTC không hợp lệ hoặc vượt quá giới hạn.")
    return {
        "fromUid": {"stringValue": str(from_uid)[:128]},
        "toUid": {"stringValue": str(to_uid)[:128]},
        "sessionId": {"stringValue": str(session_id)[:40]},
        "kind": {"stringValue": clean_kind},
        "sdp": {"stringValue": clean_sdp},
        "createdAtMs": {"integerValue": str(max(0, int(created_at_ms)))},
    }


def decode_voice_signal_doc(doc: dict[str, Any]) -> dict[str, Any]:
    fields = doc.get("fields") if isinstance(doc.get("fields"), dict) else {}
    return {
        "fromUid": _fs_str(fields, "fromUid", ""),
        "toUid": _fs_str(fields, "toUid", ""),
        "sessionId": _fs_str(fields, "sessionId", ""),
        "kind": _fs_str(fields, "kind", ""),
        "sdp": _fs_str(fields, "sdp", ""),
        "createdAtMs": max(0, _fs_int(fields, "createdAtMs", 0)),
    }


def encode_room_fields(
    *,
    room_code: str,
    name: str,
    host_uid: str,
    revision: int,
    created_at_ms: int,
    updated_at_ms: int,
    state: dict[str, Any],
) -> dict[str, Any]:
    clean_state = _ensure_state_shape(state)
    state_json = json.dumps(clean_state, ensure_ascii=False, separators=(",", ":"))
    if len(state_json) > MAX_STATE_JSON_CHARS:
        # Eviction priority: 1) trim reactions -> 2) prune memberAvatars (inactive then largest/oldest) -> 3) trim queue
        clean_state["reactions"] = clean_state["reactions"][-6:]
        state_json = json.dumps(clean_state, ensure_ascii=False, separators=(",", ":"))
        if len(state_json) > MAX_STATE_JSON_CHARS and clean_state.get("memberAvatars"):
            active_sessions = clean_state.get("memberSessions") or {}
            avatars = clean_state["memberAvatars"]
            for inactive_uid in [u for u in list(avatars.keys()) if u not in active_sessions]:
                avatars.pop(inactive_uid, None)
            state_json = json.dumps(clean_state, ensure_ascii=False, separators=(",", ":"))
            while len(state_json) > MAX_STATE_JSON_CHARS and avatars:
                victim = max(
                    avatars.keys(),
                    key=lambda u: (len(avatars[u]), -int((active_sessions.get(u) or {}).get("joinedAtMs") or 0)),
                )
                avatars.pop(victim, None)
                state_json = json.dumps(clean_state, ensure_ascii=False, separators=(",", ":"))
        while len(state_json) > MAX_STATE_JSON_CHARS and clean_state["queue"]:
            clean_state["queue"].pop()
            state_json = json.dumps(clean_state, ensure_ascii=False, separators=(",", ":"))
        if len(state_json) > MAX_STATE_JSON_CHARS:
            raise ValueError("Trạng thái phòng vượt quá giới hạn 220KB của Firestore.")
    return {
        "roomCode": {"stringValue": str(room_code)},
        "name": {"stringValue": sanitize_room_name(name)},
        "hostUid": {"stringValue": str(host_uid)[:128]},
        "revision": {"integerValue": str(max(1, int(revision)))},
        "createdAtMs": {"integerValue": str(max(0, int(created_at_ms)))},
        "updatedAtMs": {"integerValue": str(max(0, int(updated_at_ms)))},
        "stateJson": {"stringValue": state_json},
    }


def decode_room_doc(doc: dict[str, Any]) -> dict[str, Any]:
    fields = doc.get("fields") if isinstance(doc.get("fields"), dict) else {}
    state_str = _fs_str(fields, "stateJson", "{}")
    try:
        raw_state = json.loads(state_str) if state_str else {}
    except Exception:
        raw_state = {}
    return {
        "roomCode": _fs_str(fields, "roomCode", ""),
        "name": _fs_str(fields, "name", "Phòng nghe Sora"),
        "hostUid": _fs_str(fields, "hostUid", ""),
        "revision": max(1, _fs_int(fields, "revision", 1)),
        "createdAtMs": max(0, _fs_int(fields, "createdAtMs", 0)),
        "updatedAtMs": max(0, _fs_int(fields, "updatedAtMs", 0)),
        "state": _ensure_state_shape(raw_state),
        "_updateTime": str(doc.get("updateTime") or ""),
    }


def encode_member_fields(
    *,
    uid: str,
    display_name: str,
    role_id: str,
    joined_at_ms: int,
    last_seen_ms: int,
    platform: str = "pc",
) -> dict[str, Any]:
    return {
        "uid": {"stringValue": str(uid)[:128]},
        "displayName": {"stringValue": sanitize_display_name(display_name, "User")},
        "roleId": {"stringValue": str(role_id or "member")[:MAX_ROLE_ID_CHARS]},
        "joinedAtMs": {"integerValue": str(max(0, int(joined_at_ms)))},
        "lastSeenMs": {"integerValue": str(max(0, int(last_seen_ms)))},
        "platform": {"stringValue": "mobile" if platform == "mobile" else "pc"},
    }


def decode_member_doc(doc: dict[str, Any]) -> dict[str, Any]:
    fields = doc.get("fields") if isinstance(doc.get("fields"), dict) else {}
    return {
        "uid": _fs_str(fields, "uid", ""),
        "displayName": _fs_str(fields, "displayName", "User"),
        "roleId": _fs_str(fields, "roleId", "member"),
        "joinedAtMs": max(0, _fs_int(fields, "joinedAtMs", 0)),
        "lastSeenMs": max(0, _fs_int(fields, "lastSeenMs", 0)),
        "platform": _fs_str(fields, "platform", "pc"),
    }


class SoraJamService:
    """Thread-safe Sora Jam client using Keep-Alive HTTP against Firebase REST."""

    def __init__(
        self,
        data_dir: Path,
        *,
        sora_cloud: Any = None,
        state_store: Any = None,
        api_key: str = FIREBASE_API_KEY,
        project_id: str = FIREBASE_PROJECT_ID,
    ) -> None:
        self.data_dir = Path(data_dir)
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self.guest_path = self.data_dir / "jam_guest.json"
        self.sora_cloud = sora_cloud
        self._state_store = state_store or (getattr(sora_cloud, "state_store", None) if sora_cloud is not None else None)
        self.api_key = api_key
        self.project_id = project_id
        self.firestore_base = f"https://firestore.googleapis.com/v1/projects/{project_id}/databases/(default)/documents"

        self._lock = threading.RLock()
        self._http = requests.Session()
        adapter = HTTPAdapter(pool_connections=4, pool_maxsize=8)
        self._http.mount("https://", adapter)
        self._http.mount("http://", adapter)

        self._guest: dict[str, Any] | None = None
        self._clock = ClockSync()
        self._active_room_code: str = ""
        self._client_session_id: str = ""
        self._last_heartbeat_ms: int = 0
        self._cached_members: list[dict[str, Any]] = []
        self._cached_members_at_ms: int = 0
        self._cached_members_room: str = ""
        self._cached_messages: list[dict[str, Any]] = []
        self._cached_messages_at_ms: int = 0
        self._cached_messages_room: str = ""
        self._cached_voice_peers: list[dict[str, Any]] = []
        self._cached_voice_peers_at_ms: int = 0
        self._cached_voice_peers_room: str = ""
        self._in_voice: bool = False
        self._voice_session_id: str = ""
        self._voice_muted: bool = False
        self._voice_deafened: bool = False
        self._voice_speaking: bool = False
        self._voice_joined_at_ms: int = 0
        self._last_voice_hb_ms: int = 0
        self._load_guest()

    def _invalidate_members_cache(self) -> None:
        with self._lock:
            self._cached_members = []
            self._cached_members_at_ms = 0
            self._cached_members_room = ""

    def _invalidate_room_subcaches(self, *, reset_voice: bool = False) -> None:
        with self._lock:
            self._cached_members = []
            self._cached_members_at_ms = 0
            self._cached_members_room = ""
            self._cached_messages = []
            self._cached_messages_at_ms = 0
            self._cached_messages_room = ""
            self._cached_voice_peers = []
            self._cached_voice_peers_at_ms = 0
            self._cached_voice_peers_room = ""
            if reset_voice:
                self._in_voice = False
                self._voice_session_id = ""
                self._voice_speaking = False
                self._voice_joined_at_ms = 0
                self._last_voice_hb_ms = 0

    def _clear_local_room_state(self) -> None:
        with self._lock:
            self._active_room_code = ""
            self._client_session_id = ""
            self._last_heartbeat_ms = 0
        self._invalidate_room_subcaches(reset_voice=True)

    def _get_my_jam_avatar(self) -> str:
        store = self._state_store or (getattr(self.sora_cloud, "state_store", None) if self.sora_cloud is not None else None)
        if store is None:
            return ""
        try:
            return _sanitize_jam_avatar(store.get().get("profileAvatar"))
        except Exception:
            return ""

    @staticmethod
    def _is_remote_session_mine(room: dict[str, Any] | None, uid: str, my_session_id: str) -> bool:
        if not room:
            return False
        sessions = (room.get("state") or {}).get("memberSessions") or {}
        remote_sid = str((sessions.get(uid) or {}).get("sessionId") or "")
        if not remote_sid:
            return True
        return bool(my_session_id) and remote_sid == my_session_id

    @staticmethod
    def _is_superseded_in_state(room: dict[str, Any], uid: str, my_session_id: str) -> bool:
        sessions = (room.get("state") or {}).get("memberSessions") or {}
        remote_sid = str((sessions.get(uid) or {}).get("sessionId") or "")
        return bool(remote_sid) and bool(my_session_id) and remote_sid != my_session_id

    def _load_guest(self) -> None:
        if not self.guest_path.exists():
            return
        try:
            raw = json.loads(self.guest_path.read_text(encoding="utf-8"))
            if isinstance(raw, dict) and raw.get("uid") and raw.get("refreshToken"):
                self._guest = raw
        except Exception:
            self._guest = None

    def _save_guest_unlocked(self) -> None:
        if not self._guest:
            return
        tmp = self.guest_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self._guest, ensure_ascii=False, indent=2), encoding="utf-8")
        tmp.replace(self.guest_path)

    # --- Identity (Sora Cloud session if signed in, else anonymous User-0000X) ---
    def _allocate_guest_name(self, id_token: str) -> str:
        url = f"{self.firestore_base}:commit"
        body = {
            "writes": [
                {
                    "transform": {
                        "document": f"projects/{self.project_id}/databases/(default)/documents/jam_meta/guest_counter",
                        "fieldTransforms": [
                            {
                                "fieldPath": "nextSeq",
                                "increment": {"integerValue": "1"},
                            }
                        ],
                    }
                }
            ]
        }
        last_err = ""
        for attempt in range(2):
            resp = self._http.post(
                url,
                headers={"Authorization": f"Bearer {id_token}"},
                json=body,
                timeout=(8, 12),
            )
            if 200 <= resp.status_code < 300:
                data = resp.json() if resp.text else {}
                write_results = data.get("writeResults") or []
                if write_results and isinstance(write_results[0], dict):
                    tx_results = write_results[0].get("transformResults") or []
                    if tx_results and isinstance(tx_results[0], dict) and "integerValue" in tx_results[0]:
                        new_val = int(tx_results[0]["integerValue"])
                        return format_guest_name(max(0, new_val - 1))
                raise RuntimeError("Firestore không trả về bộ đếm tên khách hợp lệ.")
            last_err = _translate_firebase_error(resp.status_code, resp.text)
            if resp.status_code in (409, 503) and attempt == 0:
                time.sleep(0.15)
                continue
            break
        raise RuntimeError(last_err or "Không cấp được mã khách Sora Jam.")

    def _refresh_guest_token(self, guest: dict[str, Any]) -> dict[str, Any]:
        refresh = str(guest.get("refreshToken") or "").strip()
        if not refresh:
            raise RuntimeError("Thiếu refresh token khách Sora Jam.")
        url = f"{SECURE_TOKEN_URL}?key={quote(self.api_key)}"
        resp = self._http.post(
            url,
            data={"grant_type": "refresh_token", "refresh_token": refresh},
            timeout=(8, 12),
        )
        if not (200 <= resp.status_code < 300):
            raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))
        data = resp.json()
        new_id = str(data.get("id_token") or "")
        new_ref = str(data.get("refresh_token") or refresh)
        exp_in = int(data.get("expires_in") or 3600)
        if not new_id:
            raise RuntimeError("Firebase không trả về idToken khách mới.")
        with self._lock:
            guest["idToken"] = new_id
            guest["refreshToken"] = new_ref
            guest["expiresAt"] = _now_sec() + max(60, exp_in)
            self._guest = guest
            self._save_guest_unlocked()
            return dict(guest)

    def _ensure_anonymous_guest(self) -> dict[str, Any]:
        with self._lock:
            existing = dict(self._guest) if self._guest else None
        if existing:
            if int(existing.get("expiresAt") or 0) > _now_sec() + 120 and existing.get("idToken"):
                if not existing.get("guestName"):
                    existing["guestName"] = self._allocate_guest_name(existing["idToken"])
                    with self._lock:
                        self._guest = dict(existing)
                        self._save_guest_unlocked()
                return existing
            try:
                refreshed = self._refresh_guest_token(existing)
                if not refreshed.get("guestName"):
                    refreshed["guestName"] = self._allocate_guest_name(refreshed["idToken"])
                    with self._lock:
                        self._guest = dict(refreshed)
                        self._save_guest_unlocked()
                return refreshed
            except Exception:
                # Token expired/revoked — create fresh anonymous session
                pass

        url = f"{IDENTITY_BASE}/accounts:signUp?key={quote(self.api_key)}"
        resp = self._http.post(url, json={"returnSecureToken": True}, timeout=(8, 12))
        if not (200 <= resp.status_code < 300):
            raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))
        data = resp.json()
        uid = str(data.get("localId") or "").strip()
        id_token = str(data.get("idToken") or "").strip()
        refresh_token = str(data.get("refreshToken") or "").strip()
        exp_in = int(data.get("expiresIn") or 3600)
        if not uid or not id_token or not refresh_token:
            raise RuntimeError("Firebase không trả về đủ thông tin phiên khách ẩn danh.")
        guest_name = self._allocate_guest_name(id_token)
        sess = {
            "uid": uid,
            "idToken": id_token,
            "refreshToken": refresh_token,
            "expiresAt": _now_sec() + max(60, exp_in),
            "guestName": guest_name,
        }
        with self._lock:
            self._guest = sess
            self._save_guest_unlocked()
        return dict(sess)

    def _ensure_identity(self, display_name_override: str | None = None) -> dict[str, Any]:
        # Prefer signed-in Sora Cloud account when available
        if self.sora_cloud is not None:
            try:
                st = self.sora_cloud.status()
                if st.get("signedIn"):
                    cloud_sess = self.sora_cloud._ensure_valid_token()
                    default_name = sanitize_display_name(cloud_sess.get("displayName"), "Sora User")
                    chosen_name = sanitize_display_name(display_name_override, default_name)
                    return {
                        "uid": str(cloud_sess["uid"]),
                        "idToken": str(cloud_sess["idToken"]),
                        "displayName": chosen_name,
                        "guestName": "",
                        "isSignedIn": True,
                        "platform": "pc",
                    }
            except Exception:
                # Avoid silently downgrading an active Cloud-owned Jam room to anonymous guest on transient error.
                with self._lock:
                    in_room = bool(self._active_room_code)
                if in_room:
                    raise
                pass

        guest = self._ensure_anonymous_guest()
        guest_name = str(guest.get("guestName") or "User-00000")
        custom_override = str(display_name_override or "").strip()
        if custom_override:
            chosen = sanitize_display_name(custom_override, guest_name)
            with self._lock:
                if self._guest and self._guest.get("uid") == guest.get("uid"):
                    self._guest["customName"] = chosen
                    self._save_guest_unlocked()
        else:
            chosen = sanitize_display_name(guest.get("customName"), guest_name)
        return {
            "uid": str(guest["uid"]),
            "idToken": str(guest["idToken"]),
            "displayName": chosen,
            "guestName": guest_name,
            "isSignedIn": False,
            "platform": "pc",
        }

    # --- Clock Calibration (Firestore :batchGet microsecond readTime + RTT/2) ---
    def _record_date_header(self, send_ms: int, recv_ms: int, resp: requests.Response) -> None:
        date_hdr = resp.headers.get("Date") or resp.headers.get("date")
        if date_hdr:
            with self._lock:
                if not self._clock.precise:
                    self._clock.update_from_server_date(send_ms, recv_ms, date_hdr)

    def _fs_batch_get_doc(
        self, path: str, id_token: str
    ) -> tuple[dict[str, Any] | None, int | None, int, int]:
        url = f"{self.firestore_base}:batchGet"
        full_name = f"projects/{self.project_id}/databases/(default)/documents/{path}"
        send_ms = _now_ms()
        resp = self._http.post(
            url,
            headers={"Authorization": f"Bearer {id_token}"},
            json={"documents": [full_name]},
            timeout=(8, 12),
        )
        recv_ms = _now_ms()
        if not (200 <= resp.status_code < 300):
            raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))
        items = resp.json() if resp.text else []
        first = items[0] if isinstance(items, list) and items and isinstance(items[0], dict) else {}
        read_ms = parse_iso_timestamp_ms(first.get("readTime"))
        found = first.get("found")
        doc = found if isinstance(found, dict) else None
        return doc, read_ms, send_ms, recv_ms

    def calibrate_clock(self, id_token: str | None = None, samples: int = 4) -> dict[str, int]:
        best_rtt: int | None = None
        best_offset = self._clock.offset_ms
        best_ts = self._clock.last_sync_ms
        best_precise = False

        if id_token:
            for _ in range(max(3, samples)):
                try:
                    _, read_ms, send_ms, recv_ms = self._fs_batch_get_doc("jam_meta/guest_counter", id_token)
                    if read_ms is not None:
                        rtt = max(0, recv_ms - send_ms)
                        offset = int(read_ms - (send_ms + rtt // 2))
                        if best_rtt is None or rtt < best_rtt:
                            best_rtt = rtt
                            best_offset = offset
                            best_ts = recv_ms
                            best_precise = True
                except Exception:
                    continue

        if best_rtt is None:
            headers = {"Authorization": f"Bearer {id_token}"} if id_token else {}
            probe_url = f"{self.firestore_base}/jam_meta/guest_counter"
            for _ in range(max(1, samples)):
                send_ms = _now_ms()
                try:
                    resp = self._http.get(probe_url, headers=headers, timeout=(5, 8))
                    recv_ms = _now_ms()
                    date_hdr = resp.headers.get("Date") or resp.headers.get("date")
                    srv_ms = parse_http_date_ms(date_hdr)
                    if srv_ms is not None:
                        rtt = max(0, recv_ms - send_ms)
                        offset = int(srv_ms - (send_ms + rtt // 2))
                        if best_rtt is None or rtt < best_rtt:
                            best_rtt = rtt
                            best_offset = offset
                            best_ts = recv_ms
                except Exception:
                    continue

        if best_rtt is not None:
            with self._lock:
                self._clock.offset_ms = best_offset
                self._clock.rtt_ms = best_rtt
                self._clock.last_sync_ms = best_ts
                self._clock.precise = best_precise
                if hasattr(self._clock, "_samples"):
                    self._clock._samples.clear()
        with self._lock:
            return {
                "clockOffsetMs": self._clock.offset_ms,
                "rttMs": self._clock.rtt_ms,
                "lastSyncMs": self._clock.last_sync_ms,
            }

    def _server_now_ms(self) -> int:
        with self._lock:
            return self._clock.server_now_ms()

    # --- Firestore REST primitives ---
    def _fs_get(self, path: str, id_token: str) -> dict[str, Any] | None:
        url = f"{self.firestore_base}/{path}"
        send_ms = _now_ms()
        resp = self._http.get(url, headers={"Authorization": f"Bearer {id_token}"}, timeout=(8, 12))
        self._record_date_header(send_ms, _now_ms(), resp)
        if resp.status_code == 404:
            return None
        if not (200 <= resp.status_code < 300):
            raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))
        return resp.json() if resp.text else None

    def _fs_list(self, path: str, id_token: str, max_pages: int = 5) -> list[dict[str, Any]]:
        url = f"{self.firestore_base}/{path}"
        out: list[dict[str, Any]] = []
        page_token = ""
        for _ in range(max_pages):
            params: dict[str, Any] = {"pageSize": 100}
            if page_token:
                params["pageToken"] = page_token
            send_ms = _now_ms()
            resp = self._http.get(
                url,
                params=params,
                headers={"Authorization": f"Bearer {id_token}"},
                timeout=(8, 12),
            )
            self._record_date_header(send_ms, _now_ms(), resp)
            if resp.status_code == 404:
                break
            if not (200 <= resp.status_code < 300):
                raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))
            data = resp.json() if resp.text else {}
            docs = data.get("documents") or []
            out.extend(d for d in docs if isinstance(d, dict))
            page_token = str(data.get("nextPageToken") or "")
            if not page_token:
                break
        return out

    def _fs_patch(
        self,
        path: str,
        id_token: str,
        fields: dict[str, Any],
        field_paths: list[str] | None = None,
        *,
        exists: bool | None = None,
        update_time: str = "",
    ) -> tuple[int, dict[str, Any] | None, str]:
        params: list[tuple[str, str]] = []
        if field_paths:
            for fp in field_paths:
                params.append(("updateMask.fieldPaths", fp))
        if exists is not None:
            params.append(("currentDocument.exists", "true" if exists else "false"))
        elif update_time:
            params.append(("currentDocument.updateTime", update_time))
        url = f"{self.firestore_base}/{path}"
        send_ms = _now_ms()
        resp = self._http.patch(
            url,
            params=params,
            headers={"Authorization": f"Bearer {id_token}"},
            json={"fields": fields},
            timeout=(8, 12),
        )
        self._record_date_header(send_ms, _now_ms(), resp)
        if 200 <= resp.status_code < 300:
            return resp.status_code, (resp.json() if resp.text else {}), ""
        return resp.status_code, None, resp.text

    def _fs_delete(self, path: str, id_token: str) -> int:
        url = f"{self.firestore_base}/{path}"
        resp = self._http.delete(url, headers={"Authorization": f"Bearer {id_token}"}, timeout=(8, 12))
        if resp.status_code == 404 or (200 <= resp.status_code < 300):
            return resp.status_code
        raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))

    # --- Public Status ---
    def status(self) -> dict[str, Any]:
        with self._lock:
            room_code = self._active_room_code
            guest = dict(self._guest) if self._guest else None
            offset_ms = self._clock.offset_ms
            rtt_ms = self._clock.rtt_ms
        is_signed_in = False
        display_name = ""
        guest_name = str((guest or {}).get("guestName") or "")
        uid = str((guest or {}).get("uid") or "")
        if self.sora_cloud is not None:
            try:
                cst = self.sora_cloud.status()
                if cst.get("signedIn") and isinstance(cst.get("account"), dict):
                    acct = cst["account"]
                    is_signed_in = True
                    display_name = str(acct.get("displayName") or "Sora User")
                    uid = str(acct.get("uid") or uid)
            except Exception:
                pass
        if not is_signed_in:
            display_name = str((guest or {}).get("customName") or guest_name or "")
        return {
            "inRoom": bool(room_code),
            "roomCode": room_code,
            "isSignedIn": is_signed_in,
            "uid": uid,
            "displayName": display_name,
            "guestName": guest_name,
            "platform": "pc",
            "clockOffsetMs": offset_ms,
            "rttMs": rtt_ms,
            "allowedReactions": list(ALLOWED_REACTIONS),
            "discordColors": list(DISCORD_ROLE_COLORS),
        }

    # --- Helpers to load enriched room snapshot ---
    def _build_snapshot(
        self,
        room: dict[str, Any],
        members: list[dict[str, Any]],
        ident: dict[str, Any],
        *,
        kicked: bool = False,
        kicked_reason: str = "",
        notice: str = "",
    ) -> dict[str, Any]:
        srv_now = self._server_now_ms()
        roles = room["state"].get("roles") or default_roles()
        role_map = {r["id"]: r for r in roles}
        member_avatars = room["state"].get("memberAvatars") or {}
        enriched_members: list[dict[str, Any]] = []
        my_member: dict[str, Any] | None = None
        for m in members:
            role_obj = role_map.get(m["roleId"]) or find_role(room["state"], m["roleId"])
            em = {
                **m,
                "avatar": str(member_avatars.get(m["uid"]) or ""),
                "roleName": role_obj.get("name") or "Thành viên",
                "roleColor": validate_role_color(role_obj.get("color")),
                "permissions": role_obj.get("permissions") or sanitize_permissions(None),
                "online": (srv_now - int(m.get("lastSeenMs") or 0)) <= MEMBER_ONLINE_TTL_MS,
                "isHost": m["uid"] == room["hostUid"],
                "isMe": m["uid"] == ident["uid"],
            }
            enriched_members.append(em)
            if m["uid"] == ident["uid"]:
                my_member = em
        enriched_members.sort(key=lambda x: (0 if x["isHost"] else 1, x["joinedAtMs"]))

        room_pub = {k: v for k, v in room.items() if not k.startswith("_")}
        sync_summary = evaluate_sync_barrier(
            (room.get("state") or {}).get("playback") or {},
            enriched_members,
            srv_now,
        )
        with self._lock:
            offset_ms = self._clock.offset_ms
            rtt_ms = self._clock.rtt_ms
            code = room_pub.get("roomCode") or ""
            raw_messages = list(self._cached_messages) if (not kicked and self._cached_messages_room == code) else []
            raw_voice_peers = list(self._cached_voice_peers) if (not kicked and self._cached_voice_peers_room == code) else []
            in_voice = bool(self._in_voice and not kicked)
        messages = [{**msg, "avatar": str(member_avatars.get(msg.get("uid") or "") or "")} for msg in raw_messages]
        voice_peers = [{**vp, "avatar": str(member_avatars.get(vp.get("uid") or "") or "")} for vp in raw_voice_peers]
        return {
            "inRoom": not kicked,
            "kicked": kicked,
            "kickedReason": kicked_reason if kicked else "",
            "notice": notice,
            "room": room_pub,
            "members": enriched_members,
            "me": my_member,
            "messages": messages,
            "voicePeers": voice_peers,
            "inVoice": in_voice,
            "clockOffsetMs": offset_ms,
            "rttMs": rtt_ms,
            "syncSummary": sync_summary,
            "serverNowMs": srv_now,
            "status": self.status(),
        }

    def _require_active_room(self) -> str:
        with self._lock:
            rc = self._active_room_code
        if not rc or not is_valid_room_code(rc):
            raise ValueError("Bạn chưa tham gia phòng Sora Jam nào.")
        return rc

    def _mutate_room(
        self,
        mutator: Callable[[dict[str, Any], list[dict[str, Any]], dict[str, Any], dict[str, Any]], Any],
        *,
        display_name_override: str | None = None,
        max_retries: int = 3,
    ) -> dict[str, Any]:
        with self._lock:
            room_code = self._active_room_code
            my_session_id = self._client_session_id
        if not room_code or not is_valid_room_code(room_code):
            raise ValueError("Bạn chưa tham gia phòng Sora Jam nào.")
        ident = self._ensure_identity(display_name_override)
        for attempt in range(max_retries):
            raw_room = self._fs_get(f"jam_rooms/{room_code}", ident["idToken"])
            if not raw_room:
                self._clear_local_room_state()
                raise LookupError("Phòng Sora Jam đã đóng hoặc không còn tồn tại.")
            room = decode_room_doc(raw_room)
            if ident["uid"] in (room["state"].get("kickedUids") or []):
                self._clear_local_room_state()
                raise PermissionError("Bạn đã bị mời khỏi phòng Sora Jam.")
            if self._is_superseded_in_state(room, ident["uid"], my_session_id):
                self._clear_local_room_state()
                raise PermissionError("Tài khoản của bạn đã tham gia phòng trên thiết bị khác.")
            raw_members = self._fs_list(f"jam_rooms/{room_code}/members", ident["idToken"])
            members = [decode_member_doc(d) for d in raw_members]
            me_doc = next((m for m in members if m["uid"] == ident["uid"]), None)
            if me_doc is None:
                self._clear_local_room_state()
                raise PermissionError("Phiên phòng nghe đã kết thúc.")
            if me_doc.get("platform") and me_doc.get("platform") != "pc":
                self._clear_local_room_state()
                raise PermissionError("Tài khoản của bạn đã tham gia phòng trên thiết bị khác.")

            state_copy = copy.deepcopy(room["state"])
            mut_res = mutator(room, members, me_doc, state_copy)
            if mut_res is False:
                return self._build_snapshot(room, members, ident)

            srv_now = self._server_now_ms()
            room["state"] = _ensure_state_shape(state_copy)
            room["revision"] = int(room["revision"]) + 1
            room["updatedAtMs"] = srv_now
            fields = encode_room_fields(
                room_code=room["roomCode"],
                name=room["name"],
                host_uid=room["hostUid"],
                revision=room["revision"],
                created_at_ms=room["createdAtMs"],
                updated_at_ms=room["updatedAtMs"],
                state=room["state"],
            )
            status_code, _, raw_err = self._fs_patch(
                f"jam_rooms/{room_code}",
                ident["idToken"],
                fields,
                ["name", "revision", "updatedAtMs", "stateJson"],
                update_time=room.get("_updateTime") or "",
            )
            if 200 <= status_code < 300:
                with self._lock:
                    self._cached_members = list(members)
                    self._cached_members_at_ms = _now_ms()
                    self._cached_members_room = room_code
                return self._build_snapshot(room, members, ident)
            if status_code in (409, 412) and attempt < max_retries - 1:
                time.sleep(0.08 * (attempt + 1))
                continue
            raise RuntimeError(_translate_firebase_error(status_code, raw_err))
        raise RuntimeError("Không cập nhật được trạng thái phòng do xung đột đồng thời.")

    # --- Room Lifecycle ---
    def create_room(
        self,
        name: str = "Phòng nghe Sora",
        *,
        display_name: str | None = None,
        initial_track: dict[str, Any] | None = None,
        position_ms: int = 0,
        is_playing: bool = False,
    ) -> dict[str, Any]:
        ident = self._ensure_identity(display_name)
        self.calibrate_clock(ident["idToken"], samples=4)
        srv_now = self._server_now_ms()
        clean_name = sanitize_room_name(name)
        session_id = generate_client_session_id()
        state = default_jam_state(srv_now)
        state["memberSessions"][ident["uid"]] = {
            "sessionId": session_id,
            "platform": "pc",
            "joinedAtMs": srv_now,
        }
        my_avatar = self._get_my_jam_avatar()
        if my_avatar:
            state["memberAvatars"][ident["uid"]] = my_avatar
        clean_track = sanitize_jam_track(initial_track)
        if clean_track is not None:
            state["playback"] = {
                "track": clean_track,
                "isPlaying": bool(is_playing),
                "anchorPositionMs": max(0, int(position_ms or 0)),
                "anchorServerMs": srv_now,
                "playbackRate": 1.0,
                "lyricOffsetMs": 0,
            }

        room_code = ""
        room_obj: dict[str, Any] | None = None
        for _ in range(5):
            cand = generate_room_code()
            fields = encode_room_fields(
                room_code=cand,
                name=clean_name,
                host_uid=ident["uid"],
                revision=1,
                created_at_ms=srv_now,
                updated_at_ms=srv_now,
                state=state,
            )
            code, resp_doc, err_txt = self._fs_patch(
                f"jam_rooms/{cand}",
                ident["idToken"],
                fields,
                exists=False,
            )
            if 200 <= code < 300:
                room_code = cand
                room_obj = decode_room_doc(resp_doc or {"fields": fields})
                break
            if code in (409, 412) or "ALREADY_EXISTS" in (err_txt or "").upper():
                continue
            raise RuntimeError(_translate_firebase_error(code, err_txt))

        if not room_code or room_obj is None:
            raise RuntimeError("Không tạo được mã phòng Sora Jam mới. Hãy thử lại.")

        m_fields = encode_member_fields(
            uid=ident["uid"],
            display_name=ident["displayName"],
            role_id="host",
            joined_at_ms=srv_now,
            last_seen_ms=srv_now,
            platform="pc",
        )
        m_code, _, m_err = self._fs_patch(
            f"jam_rooms/{room_code}/members/{ident['uid']}",
            ident["idToken"],
            m_fields,
        )
        if not (200 <= m_code < 300):
            try:
                self._fs_delete(f"jam_rooms/{room_code}", ident["idToken"])
            except Exception:
                pass
            raise RuntimeError(_translate_firebase_error(m_code, m_err))

        self._clear_local_room_state()
        with self._lock:
            self._active_room_code = room_code
            self._client_session_id = session_id
            self._last_heartbeat_ms = _now_ms()
            host_member = decode_member_doc({"fields": m_fields})
            self._cached_members = [host_member]
            self._cached_members_at_ms = _now_ms()
            self._cached_members_room = room_code
        return self._build_snapshot(room_obj, [host_member], ident)

    def join_room(self, room_code: str, *, display_name: str | None = None) -> dict[str, Any]:
        code = normalize_room_code(room_code)
        if not is_valid_room_code(code):
            raise ValueError("Mã phòng phải gồm 6 ký tự hợp lệ (không chứa 0, O, 1, I).")
        ident = self._ensure_identity(display_name)
        self.calibrate_clock(ident["idToken"], samples=4)
        raw_room = self._fs_get(f"jam_rooms/{code}", ident["idToken"])
        if not raw_room:
            raise LookupError(f"Không tìm thấy phòng {code}.")
        room = decode_room_doc(raw_room)
        if ident["uid"] in (room["state"].get("kickedUids") or []):
            raise PermissionError("Bạn đã bị mời khỏi phòng Sora Jam.")

        srv_now = self._server_now_ms()
        session_id = generate_client_session_id()
        # Step 1 (firestore.rules:383): create/patch members/{uid} FIRST
        existing_member = self._fs_get(f"jam_rooms/{code}/members/{ident['uid']}", ident["idToken"])
        if existing_member:
            prev = decode_member_doc(existing_member)
            joined_at = prev["joinedAtMs"] or srv_now
            role_id = prev["roleId"] or ("host" if room["hostUid"] == ident["uid"] else "member")
            m_fields = encode_member_fields(
                uid=ident["uid"],
                display_name=ident["displayName"],
                role_id=role_id,
                joined_at_ms=joined_at,
                last_seen_ms=srv_now,
                platform="pc",
            )
            m_code, _, m_err = self._fs_patch(
                f"jam_rooms/{code}/members/{ident['uid']}",
                ident["idToken"],
                m_fields,
                ["displayName", "lastSeenMs", "platform"],
            )
        else:
            role_id = "host" if room["hostUid"] == ident["uid"] else "member"
            m_fields = encode_member_fields(
                uid=ident["uid"],
                display_name=ident["displayName"],
                role_id=role_id,
                joined_at_ms=srv_now,
                last_seen_ms=srv_now,
                platform="pc",
            )
            m_code, _, m_err = self._fs_patch(
                f"jam_rooms/{code}/members/{ident['uid']}",
                ident["idToken"],
                m_fields,
            )
        if not (200 <= m_code < 300):
            raise RuntimeError(_translate_firebase_error(m_code, m_err))

        # Step 2: atomically record memberSessions[uid] & memberAvatars[uid] in stateJson (updateTime precondition + retry)
        my_avatar = self._get_my_jam_avatar()
        patched_room: dict[str, Any] | None = None
        for attempt in range(3):
            if attempt > 0:
                refetch = self._fs_get(f"jam_rooms/{code}", ident["idToken"])
                if not refetch:
                    raise LookupError(f"Không tìm thấy phòng {code}.")
                room = decode_room_doc(refetch)
                if ident["uid"] in (room["state"].get("kickedUids") or []):
                    raise PermissionError("Bạn đã bị mời khỏi phòng Sora Jam.")
            state_copy = copy.deepcopy(room["state"])
            sessions = dict(state_copy.get("memberSessions") or {})
            sessions[ident["uid"]] = {
                "sessionId": session_id,
                "platform": "pc",
                "joinedAtMs": self._server_now_ms(),
            }
            state_copy["memberSessions"] = sessions
            avatars = dict(state_copy.get("memberAvatars") or {})
            if my_avatar:
                avatars[ident["uid"]] = my_avatar
            else:
                avatars.pop(ident["uid"], None)
            state_copy["memberAvatars"] = avatars

            room_next = dict(room)
            room_next["state"] = _ensure_state_shape(state_copy)
            room_next["revision"] = int(room["revision"]) + 1
            room_next["updatedAtMs"] = self._server_now_ms()
            r_fields = encode_room_fields(
                room_code=room_next["roomCode"],
                name=room_next["name"],
                host_uid=room_next["hostUid"],
                revision=room_next["revision"],
                created_at_ms=room_next["createdAtMs"],
                updated_at_ms=room_next["updatedAtMs"],
                state=room_next["state"],
            )
            st_code, resp_doc, raw_err = self._fs_patch(
                f"jam_rooms/{code}",
                ident["idToken"],
                r_fields,
                ["revision", "updatedAtMs", "stateJson"],
                update_time=room.get("_updateTime") or "",
            )
            if 200 <= st_code < 300:
                patched_room = decode_room_doc(resp_doc) if resp_doc and resp_doc.get("fields") else room_next
                break
            if st_code in (409, 412) and attempt < 2:
                time.sleep(0.08 * (attempt + 1))
                continue
            raise RuntimeError(_translate_firebase_error(st_code, raw_err))

        if patched_room is None:
            raise RuntimeError("Không thể đăng ký phiên tham gia phòng Sora Jam do xung đột đồng thời.")

        raw_members = self._fs_list(f"jam_rooms/{code}/members", ident["idToken"])
        members = [decode_member_doc(d) for d in raw_members]
        self._clear_local_room_state()
        with self._lock:
            self._active_room_code = code
            self._client_session_id = session_id
            self._last_heartbeat_ms = _now_ms()
            self._cached_members = list(members)
            self._cached_members_at_ms = _now_ms()
            self._cached_members_room = code
        return self._build_snapshot(patched_room, members, ident)

    def leave_room(self, *, delete_room: bool = False) -> dict[str, Any]:
        with self._lock:
            code = self._active_room_code
            was_voice = self._in_voice
            my_session_id = self._client_session_id
        self._clear_local_room_state()
        if code and is_valid_room_code(code):
            try:
                ident = self._ensure_identity()
                raw_room = self._fs_get(f"jam_rooms/{code}", ident["idToken"])
                room = decode_room_doc(raw_room) if raw_room else None
                # Safe leave: NEVER delete remote docs if another device superseded our session!
                if room is not None and self._is_remote_session_mine(room, ident["uid"], my_session_id):
                    if was_voice:
                        self._cleanup_voice_remote(code, ident, my_session_id=my_session_id, room=room)
                    # Best-effort remove our session/avatar from stateJson BEFORE deleting members/{uid}
                    try:
                        st_copy = copy.deepcopy(room["state"])
                        sess_map = dict(st_copy.get("memberSessions") or {})
                        av_map = dict(st_copy.get("memberAvatars") or {})
                        changed = (sess_map.pop(ident["uid"], None) is not None) or (av_map.pop(ident["uid"], None) is not None)
                        if changed and not (delete_room and room["hostUid"] == ident["uid"]):
                            st_copy["memberSessions"] = sess_map
                            st_copy["memberAvatars"] = av_map
                            r_fields = encode_room_fields(
                                room_code=room["roomCode"],
                                name=room["name"],
                                host_uid=room["hostUid"],
                                revision=int(room["revision"]) + 1,
                                created_at_ms=room["createdAtMs"],
                                updated_at_ms=self._server_now_ms(),
                                state=st_copy,
                            )
                            self._fs_patch(
                                f"jam_rooms/{code}",
                                ident["idToken"],
                                r_fields,
                                ["revision", "updatedAtMs", "stateJson"],
                                update_time=room.get("_updateTime") or "",
                            )
                    except Exception:
                        pass
                    try:
                        self._fs_delete(f"jam_rooms/{code}/members/{ident['uid']}", ident["idToken"])
                    except Exception:
                        pass
                    if delete_room and room["hostUid"] == ident["uid"]:
                        self._fs_delete(f"jam_rooms/{code}", ident["idToken"])
            except Exception:
                pass
        return {"ok": True, "inRoom": False, "status": self.status()}

    def get_state(self) -> dict[str, Any]:
        with self._lock:
            code = self._active_room_code
            my_session_id = self._client_session_id
        if not code:
            return {
                "inRoom": False,
                "kicked": False,
                "kickedReason": "",
                "notice": "",
                "room": None,
                "members": [],
                "me": None,
                "messages": [],
                "voicePeers": [],
                "inVoice": False,
                "status": self.status(),
            }
        ident = self._ensure_identity()
        with self._lock:
            should_sync_clock = self._clock.needs_refresh()
        if should_sync_clock:
            self.calibrate_clock(ident["idToken"], samples=3)

        raw_room, read_ms, send_ms, recv_ms = self._fs_batch_get_doc(f"jam_rooms/{code}", ident["idToken"])
        if read_ms is not None:
            with self._lock:
                self._clock.update_from_server_ms(send_ms, recv_ms, read_ms, precise=True)
        if not raw_room:
            self._clear_local_room_state()
            return {
                "inRoom": False,
                "kicked": False,
                "kickedReason": "",
                "notice": "",
                "closed": True,
                "room": None,
                "members": [],
                "me": None,
                "messages": [],
                "voicePeers": [],
                "inVoice": False,
                "status": self.status(),
            }

        room = decode_room_doc(raw_room)
        if ident["uid"] in (room["state"].get("kickedUids") or []):
            is_mine = self._is_remote_session_mine(room, ident["uid"], my_session_id)
            self._clear_local_room_state()
            if is_mine:
                try:
                    self._fs_delete(f"jam_rooms/{code}/members/{ident['uid']}", ident["idToken"])
                except Exception:
                    pass
            return self._build_snapshot(
                room,
                [],
                ident,
                kicked=True,
                kicked_reason="kicked",
                notice="Bạn đã bị mời khỏi phòng Sora Jam.",
            )

        if self._is_superseded_in_state(room, ident["uid"], my_session_id):
            # Superseded by another device on the same account: clear local ONLY (never delete remote docs!)
            self._clear_local_room_state()
            return self._build_snapshot(
                room,
                [],
                ident,
                kicked=True,
                kicked_reason="superseded",
                notice="Tài khoản của bạn đã tham gia phòng trên thiết bị khác.",
            )

        now_local = _now_ms()
        with self._lock:
            do_hb = (now_local - self._last_heartbeat_ms) >= HEARTBEAT_INTERVAL_MS
            need_members = (
                not self._cached_members
                or self._cached_members_room != code
                or do_hb
                or (now_local - self._cached_members_at_ms) >= 5_000
            )
            members = list(self._cached_members) if not need_members else []
            need_msgs = (
                self._cached_messages_room != code
                or (now_local - self._cached_messages_at_ms) >= 1_500
            )
            need_voice = (
                self._cached_voice_peers_room != code
                or (now_local - self._cached_voice_peers_at_ms) >= 2_000
            )

        if need_members:
            raw_members = self._fs_list(f"jam_rooms/{code}/members", ident["idToken"])
            members = [decode_member_doc(d) for d in raw_members]
            with self._lock:
                self._cached_members = list(members)
                self._cached_members_at_ms = _now_ms()
                self._cached_members_room = code

        me_doc = next((m for m in members if m["uid"] == ident["uid"]), None)
        if me_doc is None:
            self._clear_local_room_state()
            return self._build_snapshot(
                room,
                members,
                ident,
                kicked=True,
                kicked_reason="ended",
                notice="Phiên phòng nghe đã kết thúc.",
            )
        if me_doc.get("platform") and me_doc.get("platform") != "pc":
            self._clear_local_room_state()
            return self._build_snapshot(
                room,
                members,
                ident,
                kicked=True,
                kicked_reason="superseded",
                notice="Tài khoản của bạn đã tham gia phòng trên thiết bị khác.",
            )

        if need_msgs:
            try:
                self._refresh_messages_unlocked(code, ident["idToken"])
            except Exception:
                pass
        if need_voice:
            try:
                self._refresh_voice_peers_unlocked(code, ident["idToken"])
            except Exception:
                pass

        if do_hb and me_doc is not None:
            srv_now = self._server_now_ms()
            hb_fields = encode_member_fields(
                uid=ident["uid"],
                display_name=ident["displayName"],
                role_id=me_doc["roleId"],
                joined_at_ms=me_doc["joinedAtMs"] or srv_now,
                last_seen_ms=srv_now,
                platform="pc",
            )
            st_code, _, _ = self._fs_patch(
                f"jam_rooms/{code}/members/{ident['uid']}",
                ident["idToken"],
                hb_fields,
                ["displayName", "lastSeenMs", "platform"],
            )
            if 200 <= st_code < 300:
                me_doc["lastSeenMs"] = srv_now
                with self._lock:
                    self._last_heartbeat_ms = now_local
                    self._cached_members = list(members)
            elif st_code in (403, 404):
                # Re-verify membership immediately if heartbeat rejected/missing
                raw_members = self._fs_list(f"jam_rooms/{code}/members", ident["idToken"])
                members = [decode_member_doc(d) for d in raw_members]
                me_check = next((m for m in members if m["uid"] == ident["uid"]), None)
                if me_check is None:
                    self._clear_local_room_state()
                    return self._build_snapshot(
                        room,
                        members,
                        ident,
                        kicked=True,
                        kicked_reason="ended",
                        notice="Phiên phòng nghe đã kết thúc.",
                    )
                if me_check.get("platform") and me_check.get("platform") != "pc":
                    self._clear_local_room_state()
                    return self._build_snapshot(
                        room,
                        members,
                        ident,
                        kicked=True,
                        kicked_reason="superseded",
                        notice="Tài khoản của bạn đã tham gia phòng trên thiết bị khác.",
                    )
        pb_cur = (room.get("state") or {}).get("playback") or {}
        if pb_cur.get("syncPhase") == "preparing":
            srv_check = self._server_now_ms()
            summary = evaluate_sync_barrier(pb_cur, members, srv_check)
            if summary["shouldCommitGo"]:
                try:
                    return self.commit_sync_go(summary["epoch"])
                except Exception:
                    pass
        return self._build_snapshot(room, members, ident)

    # --- Playback, Queue, Roles & Reactions ---
    def control_playback(
        self,
        action: str,
        *,
        track: dict[str, Any] | None = None,
        position_ms: int | None = None,
        is_playing: bool | None = None,
        playback_rate: float | None = None,
        lyric_offset_ms: int | None = None,
    ) -> dict[str, Any]:
        act = str(action or "").strip().lower()
        if act not in ("play", "pause", "seek", "set_track", "set_offset", "set_rate", "next", "sync"):
            raise ValueError(f"Hành động playback không hợp lệ: {act}")
        captured_local_ms = _now_ms()

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canControlPlayback"):
                raise PermissionError("Role của bạn chưa có quyền điều khiển phát nhạc.")
            pb = dict(st.get("playback") or default_playback())
            now_local = _now_ms()
            write_lag_ms = max(0, now_local - captured_local_ms)
            with self._lock:
                cur_offset = self._clock.offset_ms
            srv_now = int(now_local + cur_offset)
            live_pos = compute_target_ms(pb, now_local, cur_offset)

            if act == "play":
                if track is not None:
                    clean = sanitize_jam_track(track)
                    if clean is not None:
                        pb["track"] = clean
                pb["isPlaying"] = True
                pb["syncPhase"] = "playing"
                pb["prepareDeadlineMs"] = 0
                pb["anchorPositionMs"] = max(
                    0,
                    int(position_ms) + write_lag_ms if position_ms is not None else live_pos,
                )
                pb["anchorServerMs"] = srv_now
            elif act == "pause":
                pb["isPlaying"] = False
                pb["syncPhase"] = "paused"
                pb["prepareDeadlineMs"] = 0
                pb["anchorPositionMs"] = max(0, int(position_ms if position_ms is not None else live_pos))
                pb["anchorServerMs"] = srv_now
            elif act == "seek":
                base_seek = max(0, int(position_ms or 0))
                pb["anchorPositionMs"] = base_seek + write_lag_ms if pb.get("isPlaying") else base_seek
                pb["anchorServerMs"] = srv_now
            elif act in ("set_track", "next"):
                if act == "set_track":
                    clean = sanitize_jam_track(track)
                    if clean is None:
                        raise ValueError("Bài hát không hợp lệ (không hỗ trợ file cục bộ trong Sora Jam).")
                    next_playing = True if is_playing is None else bool(is_playing)
                    base_pos = max(0, int(position_ms or 0))
                else:
                    queue = list(st.get("queue") or [])
                    if not queue:
                        raise ValueError("Hàng đợi chung đang trống.")
                    nxt = queue.pop(0)
                    st["queue"] = queue
                    clean = nxt["track"]
                    next_playing = True
                    base_pos = 0

                pb["track"] = clean
                pb["anchorPositionMs"] = base_pos
                pb["resolvedTrackId"] = ""
                epoch = f"ep_{secrets.token_hex(4)}"
                pb["trackEpoch"] = epoch
                active_cnt = sum(
                    1 for m in members
                    if m.get("uid") and (srv_now - int(m.get("lastSeenMs") or 0)) <= SYNC_ACTIVE_TTL_MS
                )
                eff_mode = resolve_effective_sync_mode(str(pb.get("syncMode") or "auto"), active_cnt)
                if next_playing and active_cnt >= 2 and eff_mode != "live":
                    # Two-phase Ready-Barrier: hold all devices (including host) at 00:00
                    # until members buffer or deadline expires, then launch together at t = 0!
                    pb["isPlaying"] = False
                    pb["syncPhase"] = "preparing"
                    pb["prepareDeadlineMs"] = srv_now + SYNC_PREPARE_TIMEOUT_MS
                    pb["readyMap"] = {me["uid"]: "b"}
                    pb["anchorServerMs"] = srv_now
                elif next_playing:
                    lead = SYNC_GO_LEAD_SMALL_MS if active_cnt >= 2 else 0
                    pb["isPlaying"] = True
                    pb["syncPhase"] = "playing"
                    pb["prepareDeadlineMs"] = 0
                    pb["readyMap"] = {}
                    pb["anchorServerMs"] = srv_now + lead
                else:
                    pb["isPlaying"] = False
                    pb["syncPhase"] = "paused"
                    pb["prepareDeadlineMs"] = 0
                    pb["readyMap"] = {}
                    pb["anchorServerMs"] = srv_now
            elif act == "set_offset":
                if lyric_offset_ms is None:
                    raise ValueError("Thiếu lyricOffsetMs.")
                pb["lyricOffsetMs"] = max(-2000, min(2000, int(lyric_offset_ms)))
            elif act == "set_rate":
                if playback_rate is None:
                    raise ValueError("Thiếu playbackRate.")
                pb["anchorPositionMs"] = live_pos
                pb["anchorServerMs"] = srv_now
                pb["playbackRate"] = round(max(0.5, min(2.0, float(playback_rate))), 3)
            elif act == "sync":
                prev_tid = (pb.get("track") or {}).get("id")
                track_changed_sync = False
                if track is not None:
                    clean = sanitize_jam_track(track)
                    if clean is not None:
                        track_changed_sync = clean.get("id") != prev_tid
                        pb["track"] = clean
                if is_playing is not None:
                    pb["isPlaying"] = bool(is_playing)
                    pb["syncPhase"] = "playing" if is_playing else "paused"
                    pb["prepareDeadlineMs"] = 0
                    pb["readyMap"] = {}
                elif track_changed_sync:
                    pb["prepareDeadlineMs"] = 0
                    pb["readyMap"] = {}
                if position_ms is not None:
                    base_pos = max(0, int(position_ms))
                    pb["anchorPositionMs"] = base_pos + write_lag_ms if pb.get("isPlaying") else base_pos
                pb["anchorServerMs"] = srv_now
                if playback_rate is not None:
                    pb["playbackRate"] = round(max(0.5, min(2.0, float(playback_rate))), 3)
                if lyric_offset_ms is not None:
                    pb["lyricOffsetMs"] = max(-2000, min(2000, int(lyric_offset_ms)))
            st["playback"] = pb

        return self._mutate_room(_apply)

    def report_sync_ready(self, epoch: str, status: str = "r", resolved_track_id: str = "") -> dict[str, Any]:
        """Report local buffer readiness ('b'|'r'|'f') for the active preparing epoch.
        Auto-commits GO with future startAtServerMs once quorum/all ready or deadline passes.
        """
        ep = str(epoch or "").strip()[:40]
        st_code = str(status or "r").strip().lower()
        if st_code not in SYNC_READY_STATES:
            raise ValueError("Trạng thái ready không hợp lệ.")
        clean_res_id = str(resolved_track_id or "").strip()[:120]

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> bool | None:
            pb = dict(st.get("playback") or default_playback())
            if pb.get("syncPhase") != "preparing" or (ep and pb.get("trackEpoch") != ep):
                return False
            srv_now = self._server_now_ms()
            rmap = dict(pb.get("readyMap") or {})
            changed = rmap.get(me["uid"]) != st_code
            rmap[me["uid"]] = st_code
            pb["readyMap"] = rmap
            if clean_res_id and not pb.get("resolvedTrackId") and me["uid"] == room.get("hostUid"):
                pb["resolvedTrackId"] = clean_res_id
                changed = True
            summary = evaluate_sync_barrier(pb, members, srv_now)
            if summary["shouldCommitGo"]:
                lead = SYNC_GO_LEAD_LARGE_MS if summary["activeCount"] >= 6 else SYNC_GO_LEAD_SMALL_MS
                pb["syncPhase"] = "playing"
                pb["isPlaying"] = True
                pb["prepareDeadlineMs"] = 0
                pb["anchorServerMs"] = srv_now + lead
                changed = True
            if not changed:
                return False
            st["playback"] = pb
            return True

        return self._mutate_room(_apply)

    def commit_sync_go(self, epoch: str = "") -> dict[str, Any]:
        """Force transition preparing -> playing with future startAtServerMs."""
        ep = str(epoch or "").strip()[:40]

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> bool | None:
            pb = dict(st.get("playback") or default_playback())
            if pb.get("syncPhase") != "preparing":
                return False
            if ep and pb.get("trackEpoch") != ep:
                return False
            srv_now = self._server_now_ms()
            summary = evaluate_sync_barrier(pb, members, srv_now)
            if not summary["shouldCommitGo"] and not member_has_permission(
                st, room["hostUid"], me["uid"], me["roleId"], "canControlPlayback"
            ):
                return False
            lead = SYNC_GO_LEAD_LARGE_MS if summary["activeCount"] >= 6 else SYNC_GO_LEAD_SMALL_MS
            pb["syncPhase"] = "playing"
            pb["isPlaying"] = True
            pb["prepareDeadlineMs"] = 0
            pb["anchorServerMs"] = srv_now + lead
            st["playback"] = pb
            return True

        return self._mutate_room(_apply)

    def set_sync_mode(self, mode: str) -> dict[str, Any]:
        m = str(mode or "auto").strip().lower()
        if m not in SYNC_MODES:
            raise ValueError("Chế độ đồng bộ không hợp lệ (auto | strict | quorum | live).")

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canControlPlayback"):
                raise PermissionError("Role của bạn chưa có quyền đổi chế độ đồng bộ.")
            pb = dict(st.get("playback") or default_playback())
            pb["syncMode"] = m
            st["playback"] = pb

        return self._mutate_room(_apply)

    def add_queue(self, track: dict[str, Any]) -> dict[str, Any]:
        clean = sanitize_jam_track(track)
        if clean is None:
            raise ValueError("Chỉ hỗ trợ thêm bài hát YouTube/YouTube Music vào hàng đợi chung.")

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canAddQueue"):
                raise PermissionError("Role của bạn chưa có quyền thêm bài vào hàng đợi.")
            queue = list(st.get("queue") or [])
            if len(queue) >= MAX_QUEUE_ITEMS:
                raise ValueError(f"Hàng đợi chung đã đạt giới hạn {MAX_QUEUE_ITEMS} bài.")
            role = find_role(st, me["roleId"])
            queue.append(
                {
                    "queueId": uuid.uuid4().hex[:12],
                    "track": clean,
                    "addedByUid": me["uid"],
                    "addedByName": me["displayName"],
                    "addedByRoleName": role.get("name") or "Thành viên",
                    "addedByRoleColor": validate_role_color(role.get("color")),
                    "addedAtMs": self._server_now_ms(),
                }
            )
            st["queue"] = queue

        return self._mutate_room(_apply)

    def assert_can_add_queue(self) -> tuple[dict[str, Any], dict[str, Any]]:
        """Validate active room, session ownership, and canAddQueue permission before building Radio mix."""
        with self._lock:
            room_code = self._active_room_code
            my_session_id = self._client_session_id
        if not room_code or not is_valid_room_code(room_code):
            raise ValueError("Bạn chưa tham gia phòng Sora Jam nào.")
        ident = self._ensure_identity()
        raw_room = self._fs_get(f"jam_rooms/{room_code}", ident["idToken"])
        if not raw_room:
            self._clear_local_room_state()
            raise LookupError("Phòng Sora Jam đã đóng hoặc không còn tồn tại.")
        room = decode_room_doc(raw_room)
        if ident["uid"] in (room["state"].get("kickedUids") or []):
            self._clear_local_room_state()
            raise PermissionError("Bạn đã bị mời khỏi phòng Sora Jam.")
        if self._is_superseded_in_state(room, ident["uid"], my_session_id):
            self._clear_local_room_state()
            raise PermissionError("Tài khoản của bạn đã tham gia phòng trên thiết bị khác.")
        raw_members = self._fs_list(f"jam_rooms/{room_code}/members", ident["idToken"])
        members = [decode_member_doc(d) for d in raw_members]
        me_doc = next((m for m in members if m["uid"] == ident["uid"]), None)
        if me_doc is None:
            self._clear_local_room_state()
            raise PermissionError("Phiên phòng nghe đã kết thúc.")
        if me_doc.get("platform") and me_doc.get("platform") != "pc":
            self._clear_local_room_state()
            raise PermissionError("Tài khoản của bạn đã tham gia phòng trên thiết bị khác.")
        if not member_has_permission(room["state"], room["hostUid"], me_doc["uid"], me_doc["roleId"], "canAddQueue"):
            raise PermissionError("Role của bạn chưa có quyền thêm bài vào hàng đợi.")
        if len(room["state"].get("queue") or []) >= MAX_QUEUE_ITEMS:
            raise ValueError(f"Hàng đợi chung đã đạt giới hạn {MAX_QUEUE_ITEMS} bài.")
        return room, me_doc

    def add_queue_batch(self, tracks: list[dict[str, Any]]) -> dict[str, Any]:
        """Atomically append multiple sanitized tracks to Jam queue in ONE Firestore write."""
        cleaned: list[dict[str, Any]] = []
        seen_in: set[str] = set()
        for raw in tracks or []:
            c = sanitize_jam_track(raw)
            if c is None or c["id"] in seen_in:
                continue
            seen_in.add(c["id"])
            cleaned.append(c)
        if not cleaned:
            raise ValueError("Không có bài hát hợp lệ để thêm vào hàng đợi chung.")

        added_box = [0]

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canAddQueue"):
                raise PermissionError("Role của bạn chưa có quyền thêm bài vào hàng đợi.")
            queue = list(st.get("queue") or [])
            remaining = MAX_QUEUE_ITEMS - len(queue)
            if remaining <= 0:
                raise ValueError(f"Hàng đợi chung đã đạt giới hạn {MAX_QUEUE_ITEMS} bài.")
            existing_ids: set[str] = {
                str((item.get("track") or {}).get("id") or "")
                for item in queue
                if isinstance(item, dict)
            }
            pb_track = (st.get("playback") or {}).get("track")
            if isinstance(pb_track, dict) and pb_track.get("id"):
                existing_ids.add(str(pb_track["id"]))
            role = find_role(st, me["roleId"])
            role_name = role.get("name") or "Thành viên"
            role_color = validate_role_color(role.get("color"))
            srv_now = self._server_now_ms()
            added_now = 0
            for idx, tr in enumerate(cleaned):
                if added_now >= remaining:
                    break
                if tr["id"] in existing_ids:
                    continue
                existing_ids.add(tr["id"])
                queue.append(
                    {
                        "queueId": uuid.uuid4().hex[:12],
                        "track": tr,
                        "addedByUid": me["uid"],
                        "addedByName": me["displayName"],
                        "addedByRoleName": role_name,
                        "addedByRoleColor": role_color,
                        "addedAtMs": srv_now + idx,
                    }
                )
                added_now += 1
            if added_now <= 0:
                raise ValueError("Tất cả các bài Radio gợi ý đã có sẵn trong phòng nghe.")
            st["queue"] = queue
            added_box[0] = added_now

        snap = self._mutate_room(_apply)
        return {"ok": True, "addedCount": added_box[0], **snap}

    def clear_queue(self) -> dict[str, Any]:
        """Clear Jam shared queue while keeping current playback untouched (strict Host or canEditQueue)."""
        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canEditQueue"):
                raise PermissionError("Role của bạn chưa có quyền xóa hàng đợi chung.")
            st["queue"] = []

        return self._mutate_room(_apply)

    def sync_my_profile(
        self,
        *,
        display_name: str | None = None,
        profile_avatar: str | None = None,
    ) -> dict[str, Any] | None:
        """If currently in a Jam room, update stateJson.memberAvatars[uid] and/or members/{uid}.displayName."""
        with self._lock:
            code = self._active_room_code
        if not code or not is_valid_room_code(code):
            return None

        snap: dict[str, Any] | None = None
        if profile_avatar is not None:
            clean_av = _sanitize_jam_avatar(profile_avatar)

            def _apply_avatar(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
                avatars = dict(st.get("memberAvatars") or {})
                if clean_av:
                    avatars[me["uid"]] = clean_av
                else:
                    avatars.pop(me["uid"], None)
                st["memberAvatars"] = avatars

            snap = self._mutate_room(_apply_avatar)

        if display_name is not None:
            clean_name = sanitize_display_name(display_name, "Sora User")
            ident = self._ensure_identity(clean_name)
            with self._lock:
                cur_code = self._active_room_code
            if cur_code:
                raw_me = self._fs_get(f"jam_rooms/{cur_code}/members/{ident['uid']}", ident["idToken"])
                if raw_me:
                    prev = decode_member_doc(raw_me)
                    m_fields = encode_member_fields(
                        uid=ident["uid"],
                        display_name=clean_name,
                        role_id=prev["roleId"],
                        joined_at_ms=prev["joinedAtMs"] or self._server_now_ms(),
                        last_seen_ms=self._server_now_ms(),
                        platform="pc",
                    )
                    self._fs_patch(
                        f"jam_rooms/{cur_code}/members/{ident['uid']}",
                        ident["idToken"],
                        m_fields,
                        ["displayName", "lastSeenMs"],
                    )
                    self._invalidate_members_cache()
                    snap = self.get_state()
        return snap

    def remove_queue(self, queue_id: str) -> dict[str, Any]:
        qid = str(queue_id or "").strip()
        if not qid:
            raise ValueError("Thiếu queueId.")

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            queue = list(st.get("queue") or [])
            idx = next((i for i, item in enumerate(queue) if item.get("queueId") == qid), -1)
            if idx < 0:
                raise LookupError("Không tìm thấy bài hát trong hàng đợi chung.")
            can_edit = member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canEditQueue")
            is_owner = queue[idx].get("addedByUid") == me["uid"]
            if not (can_edit or is_owner):
                raise PermissionError("Bạn không có quyền xóa bài của thành viên khác.")
            queue.pop(idx)
            st["queue"] = queue

        return self._mutate_room(_apply)

    def create_role(self, name: str, color: str, permissions: dict[str, Any] | None = None) -> dict[str, Any]:
        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canManageMembers"):
                raise PermissionError("Role của bạn chưa có quyền quản lý role.")
            create_role_in_state(st, name, color, permissions)

        return self._mutate_room(_apply)

    def update_role(
        self,
        role_id: str,
        *,
        name: str | None = None,
        color: str | None = None,
        permissions: dict[str, Any] | None = None,
    ) -> dict[str, Any]:
        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canManageMembers"):
                raise PermissionError("Role của bạn chưa có quyền chỉnh sửa role.")
            update_role_in_state(st, role_id, name=name, color=color, permissions=permissions)

        return self._mutate_room(_apply)

    def delete_role(self, role_id: str) -> dict[str, Any]:
        rid = str(role_id or "").strip()
        room_code = self._require_active_room()
        ident = self._ensure_identity()

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canManageMembers"):
                raise PermissionError("Role của bạn chưa có quyền xóa role.")
            delete_role_in_state(st, rid)

        snap = self._mutate_room(_apply)
        # Reassign members holding the deleted role back to "member" (host only per firestore.rules)
        if snap["room"]["hostUid"] == ident["uid"]:
            for m in snap["members"]:
                if m.get("roleId") == rid:
                    try:
                        m_fields = encode_member_fields(
                            uid=m["uid"],
                            display_name=m["displayName"],
                            role_id="member",
                            joined_at_ms=m["joinedAtMs"],
                            last_seen_ms=m["lastSeenMs"],
                            platform=m["platform"],
                        )
                        self._fs_patch(
                            f"jam_rooms/{room_code}/members/{m['uid']}",
                            ident["idToken"],
                            m_fields,
                            ["roleId"],
                        )
                        m["roleId"] = "member"
                    except Exception:
                        pass
            self._invalidate_members_cache()
            return self.get_state()
        return snap

    def assign_member_role(self, target_uid: str, role_id: str) -> dict[str, Any]:
        tuid = str(target_uid or "").strip()
        rid = str(role_id or "").strip()
        if not tuid or not rid:
            raise ValueError("Thiếu uid hoặc roleId.")
        room_code = self._require_active_room()
        ident = self._ensure_identity()
        raw_room = self._fs_get(f"jam_rooms/{room_code}", ident["idToken"])
        if not raw_room:
            raise LookupError("Phòng Sora Jam không còn tồn tại.")
        room = decode_room_doc(raw_room)
        if ident["uid"] != room["hostUid"]:
            raise PermissionError("Chỉ Chủ phòng mới có thể gán role cho thành viên.")
        if not any(r["id"] == rid for r in room["state"].get("roles") or []):
            raise LookupError("Role không tồn tại trong phòng.")
        if tuid == room["hostUid"] and rid != "host":
            raise ValueError("Không thể gỡ role Chủ phòng khỏi người tạo phòng.")
        raw_target = self._fs_get(f"jam_rooms/{room_code}/members/{tuid}", ident["idToken"])
        if not raw_target:
            raise LookupError("Không tìm thấy thành viên trong phòng.")
        target = decode_member_doc(raw_target)
        m_fields = encode_member_fields(
            uid=target["uid"],
            display_name=target["displayName"],
            role_id=rid,
            joined_at_ms=target["joinedAtMs"],
            last_seen_ms=target["lastSeenMs"],
            platform=target["platform"],
        )
        code, _, err = self._fs_patch(
            f"jam_rooms/{room_code}/members/{tuid}",
            ident["idToken"],
            m_fields,
            ["roleId"],
        )
        if not (200 <= code < 300):
            raise RuntimeError(_translate_firebase_error(code, err))
        self._invalidate_members_cache()
        return self.get_state()

    def kick_member(self, target_uid: str) -> dict[str, Any]:
        tuid = str(target_uid or "").strip()
        if not tuid:
            raise ValueError("Thiếu uid thành viên.")
        room_code = self._require_active_room()
        ident = self._ensure_identity()

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            if not member_has_permission(st, room["hostUid"], me["uid"], me["roleId"], "canManageMembers"):
                raise PermissionError("Role của bạn chưa có quyền mời thành viên rời phòng.")
            if not re.fullmatch(r"[A-Za-z0-9._-]{1,128}", tuid):
                raise ValueError("Mã thành viên không hợp lệ.")
            if tuid == room["hostUid"]:
                raise ValueError("Không thể mời Chủ phòng rời phòng.")
            if tuid == me["uid"]:
                raise ValueError("Hãy dùng nút Rời phòng để thoát.")
            kicked = list(st.get("kickedUids") or [])
            if tuid not in kicked:
                kicked.append(tuid)
            st["kickedUids"] = kicked[-MAX_KICKED_UIDS:]
            if isinstance(st.get("memberSessions"), dict):
                st["memberSessions"].pop(tuid, None)
            if isinstance(st.get("memberAvatars"), dict):
                st["memberAvatars"].pop(tuid, None)

        snap = self._mutate_room(_apply)
        if snap["room"]["hostUid"] == ident["uid"]:
            for sub in ("members", "voice_peers"):
                try:
                    self._fs_delete(f"jam_rooms/{room_code}/{sub}/{tuid}", ident["idToken"])
                except Exception:
                    pass
            self._invalidate_members_cache()
            return self.get_state()
        return snap

    def send_reaction(self, emoji: str) -> dict[str, Any]:
        em = str(emoji or "").strip()
        if em not in ALLOWED_REACTIONS:
            raise ValueError(f"Biểu cảm không hợp lệ. Chỉ hỗ trợ: {' '.join(ALLOWED_REACTIONS)}")

        def _apply(room: dict[str, Any], members: list[dict[str, Any]], me: dict[str, Any], st: dict[str, Any]) -> None:
            role = find_role(st, me["roleId"])
            st["reactions"] = append_reaction(
                st.get("reactions") or [],
                em,
                me["uid"],
                me["displayName"],
                str(role.get("color") or "#94A3B8"),
                self._server_now_ms(),
            )

        return self._mutate_room(_apply)

    # --- Chat & WebRTC Voice Chat (PC <-> Mobile) ---
    def _resolve_self_role_info(self, room_code: str, ident: dict[str, Any]) -> tuple[str, str]:
        with self._lock:
            cached_m = list(self._cached_members) if self._cached_members_room == room_code else []
        me_doc = next((m for m in cached_m if m.get("uid") == ident["uid"]), None)
        if me_doc is None:
            raw_mem = self._fs_get(f"jam_rooms/{room_code}/members/{ident['uid']}", ident["idToken"])
            if raw_mem:
                me_doc = decode_member_doc(raw_mem)
        raw_room = self._fs_get(f"jam_rooms/{room_code}", ident["idToken"])
        room = decode_room_doc(raw_room) if raw_room else {"hostUid": "", "state": default_jam_state()}
        role_id = (me_doc or {}).get("roleId") or ("host" if room.get("hostUid") == ident["uid"] else "member")
        role_obj = find_role(room["state"], role_id)
        return str(role_obj.get("name") or "Thành viên")[:MAX_ROLE_NAME_CHARS], validate_role_color(role_obj.get("color"))

    def _refresh_messages_unlocked(self, room_code: str, id_token: str) -> list[dict[str, Any]]:
        raw_docs = self._fs_list(f"jam_rooms/{room_code}/messages", id_token)
        msgs = [decode_chat_doc(d) for d in raw_docs]
        msgs = [m for m in msgs if m["id"] and m["text"]]
        msgs.sort(key=lambda m: (m["sentAtMs"], m["id"]))
        msgs = msgs[-MAX_CHAT_MESSAGES:]
        with self._lock:
            self._cached_messages = list(msgs)
            self._cached_messages_at_ms = _now_ms()
            self._cached_messages_room = room_code
        return msgs

    def _refresh_voice_peers_unlocked(self, room_code: str, id_token: str) -> list[dict[str, Any]]:
        raw_docs = self._fs_list(f"jam_rooms/{room_code}/voice_peers", id_token)
        srv_now = self._server_now_ms()
        peers = [decode_voice_peer_doc(d) for d in raw_docs]
        active = [
            p for p in peers
            if p["uid"] and p["sessionId"] and (srv_now - int(p["lastSeenMs"] or 0)) <= VOICE_PEER_TTL_MS
        ]
        active.sort(key=lambda p: (p["joinedAtMs"], p["uid"]))
        with self._lock:
            self._cached_voice_peers = list(active)
            self._cached_voice_peers_at_ms = _now_ms()
            self._cached_voice_peers_room = room_code
        return active

    def send_chat(self, text: str) -> dict[str, Any]:
        room_code = self._require_active_room()
        ident = self._ensure_identity()
        role_name, role_color = self._resolve_self_role_info(room_code, ident)
        msg_id = f"m_{uuid.uuid4().hex[:14]}"
        sent_at = self._server_now_ms()
        fields = encode_chat_fields(
            msg_id=msg_id,
            uid=ident["uid"],
            display_name=ident["displayName"],
            role_name=role_name,
            role_color=role_color,
            platform="pc",
            text=text,
            sent_at_ms=sent_at,
        )
        code, _, err = self._fs_patch(
            f"jam_rooms/{room_code}/messages/{msg_id}",
            ident["idToken"],
            fields,
            exists=False,
        )
        if not (200 <= code < 300):
            raise RuntimeError(_translate_firebase_error(code, err))
        msg = decode_chat_doc({"fields": fields})
        msgs = self._refresh_messages_unlocked(room_code, ident["idToken"])
        return {"ok": True, "message": msg, "messages": msgs}

    def delete_chat(self, message_id: str) -> dict[str, Any]:
        mid = str(message_id or "").strip()
        if not re.fullmatch(r"[A-Za-z0-9_-]{1,40}", mid):
            raise ValueError("Mã tin nhắn không hợp lệ.")
        room_code = self._require_active_room()
        ident = self._ensure_identity()
        self._fs_delete(f"jam_rooms/{room_code}/messages/{mid}", ident["idToken"])
        msgs = self._refresh_messages_unlocked(room_code, ident["idToken"])
        return {"ok": True, "messages": msgs}

    def _cleanup_voice_remote(
        self,
        room_code: str,
        ident: dict[str, Any],
        *,
        my_session_id: str | None = None,
        room: dict[str, Any] | None = None,
    ) -> None:
        my_uid = ident["uid"]
        if my_session_id is None:
            with self._lock:
                my_session_id = self._client_session_id
        if room is None:
            try:
                raw = self._fs_get(f"jam_rooms/{room_code}", ident["idToken"])
                room = decode_room_doc(raw) if raw else None
            except Exception:
                room = None
        if room is not None and not self._is_remote_session_mine(room, my_uid, my_session_id):
            # Another device superseded our session — NEVER delete its voice_peers or voice_signals!
            return
        try:
            self._fs_delete(f"jam_rooms/{room_code}/voice_peers/{my_uid}", ident["idToken"])
        except Exception:
            pass
        try:
            raw_sigs = self._fs_list(f"jam_rooms/{room_code}/voice_signals", ident["idToken"])
            for d in raw_sigs:
                sig = decode_voice_signal_doc(d)
                if sig["fromUid"] == my_uid and sig["toUid"]:
                    try:
                        self._fs_delete(
                            f"jam_rooms/{room_code}/voice_signals/{my_uid}__{sig['toUid']}",
                            ident["idToken"],
                        )
                    except Exception:
                        pass
        except Exception:
            pass

    def join_voice(
        self,
        session_id: str,
        *,
        muted: bool = False,
        deafened: bool = False,
    ) -> dict[str, Any]:
        room_code = self._require_active_room()
        sid = re.sub(r"[^A-Za-z0-9_-]", "", str(session_id or "")).strip()[:40]
        if not sid:
            sid = f"vs_{uuid.uuid4().hex[:12]}"
        ident = self._ensure_identity()
        role_name, role_color = self._resolve_self_role_info(room_code, ident)
        srv_now = self._server_now_ms()
        fields = encode_voice_peer_fields(
            uid=ident["uid"],
            display_name=ident["displayName"],
            role_name=role_name,
            role_color=role_color,
            platform="pc",
            muted=muted,
            deafened=deafened,
            speaking=False,
            session_id=sid,
            joined_at_ms=srv_now,
            last_seen_ms=srv_now,
        )
        code, _, err = self._fs_patch(
            f"jam_rooms/{room_code}/voice_peers/{ident['uid']}",
            ident["idToken"],
            fields,
        )
        if not (200 <= code < 300):
            raise RuntimeError(_translate_firebase_error(code, err))
        with self._lock:
            self._in_voice = True
            self._voice_session_id = sid
            self._voice_muted = bool(muted)
            self._voice_deafened = bool(deafened)
            self._voice_speaking = False
            self._voice_joined_at_ms = srv_now
            self._last_voice_hb_ms = _now_ms()
        peers = self._refresh_voice_peers_unlocked(room_code, ident["idToken"])
        signals = self._list_voice_signals_for_me(room_code, ident)
        return {"ok": True, "uid": ident["uid"], "sessionId": sid, "voicePeers": peers, "signals": signals}

    def update_voice_state(
        self,
        *,
        muted: bool | None = None,
        deafened: bool | None = None,
        speaking: bool | None = None,
    ) -> dict[str, Any]:
        room_code = self._require_active_room()
        ident = self._ensure_identity()
        with self._lock:
            if not self._in_voice:
                return {"ok": False, "inVoice": False}
            if muted is not None:
                self._voice_muted = bool(muted)
            if deafened is not None:
                self._voice_deafened = bool(deafened)
            if speaking is not None:
                self._voice_speaking = bool(speaking)
            m, d, sp, sid, joined_at = (
                self._voice_muted,
                self._voice_deafened,
                self._voice_speaking,
                self._voice_session_id,
                self._voice_joined_at_ms,
            )
        srv_now = self._server_now_ms()
        patch_fields = {
            "muted": {"booleanValue": m},
            "deafened": {"booleanValue": d},
            "speaking": {"booleanValue": sp},
            "lastSeenMs": {"integerValue": str(max(0, srv_now))},
        }
        code, _, err = self._fs_patch(
            f"jam_rooms/{room_code}/voice_peers/{ident['uid']}",
            ident["idToken"],
            patch_fields,
            ["muted", "deafened", "speaking", "lastSeenMs"],
        )
        if code == 404:
            with self._lock:
                still_in = self._in_voice and self._voice_session_id == sid and self._active_room_code == room_code
            if not still_in:
                return {"ok": False, "left": True}
            return self.join_voice(sid, muted=m, deafened=d)
        if not (200 <= code < 300):
            raise RuntimeError(_translate_firebase_error(code, err))
        with self._lock:
            self._last_voice_hb_ms = _now_ms()
            for p in self._cached_voice_peers:
                if p.get("uid") == ident["uid"]:
                    p["muted"] = m
                    p["deafened"] = d
                    p["speaking"] = sp
                    p["lastSeenMs"] = srv_now
        return {"ok": True, "muted": m, "deafened": d, "speaking": sp, "joinedAtMs": joined_at}

    def leave_voice(self) -> dict[str, Any]:
        with self._lock:
            code = self._active_room_code
            my_session_id = self._client_session_id
            self._in_voice = False
            self._voice_session_id = ""
            self._voice_speaking = False
            self._last_voice_hb_ms = 0
        if code and is_valid_room_code(code):
            try:
                ident = self._ensure_identity()
                self._cleanup_voice_remote(code, ident, my_session_id=my_session_id)
                self._refresh_voice_peers_unlocked(code, ident["idToken"])
            except Exception:
                pass
        return {"ok": True, "inVoice": False}

    def send_voice_signal(self, to_uid: str, session_id: str, kind: str, sdp: str) -> dict[str, Any]:
        clean_to = str(to_uid or "").strip()
        if not re.fullmatch(r"[A-Za-z0-9._-]{1,128}", clean_to):
            raise ValueError("UID người nhận tín hiệu không hợp lệ.")
        sid = re.sub(r"[^A-Za-z0-9_-]", "", str(session_id or "")).strip()[:40]
        if not sid:
            raise ValueError("Thiếu sessionId WebRTC.")
        room_code = self._require_active_room()
        ident = self._ensure_identity()
        if clean_to == ident["uid"]:
            raise ValueError("Không thể gửi tín hiệu WebRTC cho chính mình.")
        fields = encode_voice_signal_fields(
            from_uid=ident["uid"],
            to_uid=clean_to,
            session_id=sid,
            kind=kind,
            sdp=sdp,
            created_at_ms=self._server_now_ms(),
        )
        sig_id = f"{ident['uid']}__{clean_to}"
        code, _, err = self._fs_patch(
            f"jam_rooms/{room_code}/voice_signals/{sig_id}",
            ident["idToken"],
            fields,
        )
        if not (200 <= code < 300):
            raise RuntimeError(_translate_firebase_error(code, err))
        return {"ok": True, "signalId": sig_id}

    def _list_voice_signals_for_me(self, room_code: str, ident: dict[str, Any]) -> list[dict[str, Any]]:
        raw = self._fs_list(f"jam_rooms/{room_code}/voice_signals", ident["idToken"])
        uid = ident["uid"]
        sigs = [decode_voice_signal_doc(d) for d in raw]
        return [s for s in sigs if s["fromUid"] and s["toUid"] and (s["toUid"] == uid or s["fromUid"] == uid)]

    def poll_voice(self) -> dict[str, Any]:
        room_code = self._require_active_room()
        ident = self._ensure_identity()
        with self._lock:
            in_voice = self._in_voice
            need_hb = in_voice and (_now_ms() - self._last_voice_hb_ms) >= VOICE_HEARTBEAT_INTERVAL_MS
        if need_hb:
            try:
                self.update_voice_state()
            except Exception:
                pass
        peers = self._refresh_voice_peers_unlocked(room_code, ident["idToken"])
        signals = self._list_voice_signals_for_me(room_code, ident) if in_voice else []
        return {"ok": True, "inVoice": in_voice, "uid": ident["uid"], "voicePeers": peers, "signals": signals}
