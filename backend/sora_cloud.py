"""Unified Sora Cloud Account (Firebase Auth + Firestore 2-way Sync + YTM Mirror) for Sora PC.

100% byte-compatible with Sora Mobile (`mobile/src/sync.rs` & `mobile/app/src/sora_cloud.rs`)
and deployed `firestore.rules`. Zero new pip dependencies (stdlib + `requests`).
"""
from __future__ import annotations

import hashlib
import json
import os
import re
import secrets
import threading
import time
import webbrowser
from dataclasses import dataclass
from pathlib import Path
from typing import Any
from urllib.parse import quote

import requests

from .app_state import MAX_PROFILE_AVATAR_CHARS, sanitize_profile_avatar, validate_profile_avatar

FIREBASE_PROJECT_ID = os.getenv("SORA_FIREBASE_PROJECT_ID", "sora-vibe-cloud").strip() or "sora-vibe-cloud"
FIREBASE_API_KEY = (
    os.getenv("SORA_FIREBASE_API_KEY", "AIzaSyCftqFqnVSWz99zExXDiXA_lP___ezAk6A").strip()
    or "AIzaSyCftqFqnVSWz99zExXDiXA_lP___ezAk6A"
)
FIREBASE_AUTH_DOMAIN = f"{FIREBASE_PROJECT_ID}.firebaseapp.com"

IDENTITY_BASE = "https://identitytoolkit.googleapis.com/v1"
SECURE_TOKEN_URL = "https://securetoken.googleapis.com/v1/token"
FIRESTORE_BASE = f"https://firestore.googleapis.com/v1/projects/{FIREBASE_PROJECT_ID}/databases/(default)/documents"

SCHEMA_VERSION = 1
MAX_CLOUD_LIKED = 1200
MAX_CLOUD_PLAYLISTS = 100
MAX_CLOUD_PLAYLIST_TRACKS = 400
MAX_CLOUD_COLLECTIONS = 400
MAX_CLOUD_RECENT = 120
MAX_CLOUD_SESSIONS = 1200
MAX_CLOUD_HOME_PICKS = 40
MAX_CLOUD_HOME_FEATURED = 20
MAX_PLAYLIST_TITLE_CHARS = 120
MAX_DISPLAY_NAME_CHARS = 80
MAX_FIRESTORE_PAYLOAD_BYTES = 380 * 1024
MAX_YTM_MIRROR_PLAYLISTS = 20
GOOGLE_FLOW_TTL_SEC = 600

_VIDEO_ID_RE = re.compile(r"^[A-Za-z0-9_-]{11}$")
_SAFE_TRANSLATION = {"off", "vi", "roman", "en"}
VALID_TASTE_GENRES = (
    "vpop",
    "ballad",
    "rap_viet",
    "indie",
    "jpop_anime",
    "us_uk",
    "lofi",
    "rnb",
    "bolero",
)
_VALID_TASTE_GENRES_SET = set(VALID_TASTE_GENRES)


def _sanitize_taste_genres(raw: Any) -> list[str]:
    if not isinstance(raw, list):
        return []
    out: list[str] = []
    seen: set[str] = set()
    for item in raw:
        gid = str(item or "").strip().lower()
        if gid in _VALID_TASTE_GENRES_SET and gid not in seen:
            seen.add(gid)
            out.append(gid)
    return out


def _sanitize_taste_explore(raw: Any, default: int = 35) -> int:
    try:
        return max(0, min(100, int(raw)))
    except (TypeError, ValueError):
        return default
_EQ_PRESET_BANDS = {
    "flat": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    "bass": [7, 6, 5, 2, 0, 0, 1, 1, 2, 2],
    "pop": [-1, 2, 4, 4, 2, 0, -1, 2, 3, 3],
    "vocal": [-3, -2, 0, 3, 5, 5, 4, 2, 0, -1],
    "acoustic": [3, 2, 1, 1, 2, 2, 3, 3, 3, 2],
    "lofi": [3, 4, 3, 1, -1, -2, -4, -5, -7, -8],
}


def _now() -> int:
    return int(time.time())


def _translate_firebase_error(status: int, raw: str) -> str:
    msg = ""
    try:
        data = json.loads(raw) if raw else {}
        if isinstance(data, dict):
            err = data.get("error")
            if isinstance(err, dict):
                msg = str(err.get("message") or "").strip()
            elif isinstance(err, str):
                msg = err.strip()
    except Exception:
        msg = ""
    upper = msg.upper()
    if "EMAIL_EXISTS" in upper:
        return "Email này đã được đăng ký. Hãy chuyển sang Đăng nhập."
    if "INVALID_EMAIL" in upper:
        return "Địa chỉ email không hợp lệ."
    if "WEAK_PASSWORD" in upper:
        return "Mật khẩu cần tối thiểu 6 ký tự."
    if "INVALID_LOGIN_CREDENTIALS" in upper or "INVALID_PASSWORD" in upper or "EMAIL_NOT_FOUND" in upper:
        return "Email hoặc mật khẩu không đúng."
    if "USER_DISABLED" in upper:
        return "Tài khoản này đã bị vô hiệu hóa."
    if "TOO_MANY_ATTEMPTS_TRY_LATER" in upper:
        return "Thử quá nhiều lần. Vui lòng đợi vài phút rồi thử lại."
    if "INVALID_ID_TOKEN" in upper or "TOKEN_EXPIRED" in upper or "USER_NOT_FOUND" in upper:
        return "Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại."
    if "CREDENTIAL_TOO_OLD_LOGIN_AGAIN" in upper:
        return "Vì bảo mật, hãy đăng xuất rồi đăng nhập lại trước khi xóa tài khoản."
    if "PERMISSION_DENIED" in upper:
        return "Không có quyền truy cập dữ liệu Sora Cloud."
    if "OPERATION_NOT_ALLOWED" in upper:
        return "Phương thức đăng nhập này chưa được bật trên Firebase."
    if msg:
        return f"Lỗi Sora Cloud ({status}): {msg}"
    return f"Lỗi kết nối Sora Cloud (HTTP {status})."


def _sanitize_track(track: dict[str, Any]) -> dict[str, Any] | None:
    if not isinstance(track, dict):
        return None
    tid = str(track.get("id") or "").strip()
    title = str(track.get("title") or "").strip()
    if not tid or not title or tid.startswith("local::"):
        return None
    if track.get("path"):
        return None
    thumb = str(track.get("thumbnail") or "").strip()
    if thumb and not (thumb.startswith("https://") or thumb.startswith("http://")):
        thumb = ""
    return {
        "id": tid,
        "title": title[:300],
        "artist": str(track.get("artist") or "Unknown Artist")[:300],
        "album": str(track.get("album") or "")[:300],
        "duration": max(0, min(86400, int(track.get("duration") or 0))),
        "thumbnail": thumb[:1200],
        "source": str(track.get("source") or "ytm")[:40],
    }


def _dedup_tracks(tracks: list[dict[str, Any]], limit: int) -> list[dict[str, Any]]:
    seen: set[str] = set()
    out: list[dict[str, Any]] = []
    for raw in tracks:
        if len(out) >= limit:
            break
        clean = _sanitize_track(raw)
        if clean is None or clean["id"] in seen:
            continue
        seen.add(clean["id"])
        out.append(clean)
    return out


def _sanitize_collection(item: dict[str, Any]) -> dict[str, Any] | None:
    if not isinstance(item, dict):
        return None
    cid = str(item.get("id") or item.get("browseId") or item.get("channelId") or "").strip()
    title = str(item.get("title") or item.get("name") or "").strip()
    if not cid or not title:
        return None
    thumb = str(item.get("thumbnail") or "").strip()
    if thumb and not (thumb.startswith("https://") or thumb.startswith("http://")):
        thumb = ""
    return {
        "id": cid[:180],
        "title": title[:240],
        "subtitle": str(item.get("subtitle") or item.get("artist") or "")[:240],
        "thumbnail": thumb[:1200],
    }


def _dedup_collections(items: list[dict[str, Any]], limit: int) -> list[dict[str, Any]]:
    seen: set[str] = set()
    out: list[dict[str, Any]] = []
    for raw in items:
        if len(out) >= limit:
            break
        clean = _sanitize_collection(raw)
        if clean is None or clean["id"] in seen:
            continue
        seen.add(clean["id"])
        out.append(clean)
    return out


def _clean_playlist_title(title: str) -> str:
    return (title or "").strip()[:MAX_PLAYLIST_TITLE_CHARS]


def _norm_title(title: str) -> str:
    return (title or "").strip().lower()


def _fallback_playlist_id(title: str, salt: int) -> str:
    h = hashlib.sha256()
    h.update(title.encode("utf-8"))
    h.update(int(salt).to_bytes(8, "little", signed=False))
    return f"mobpl_{h.hexdigest()[:12]}"


def _compact_json_bytes(doc: dict[str, Any]) -> bytes:
    return json.dumps(doc, ensure_ascii=False, separators=(",", ":")).encode("utf-8")


def _cap_library_doc_bytes(doc: dict[str, Any]) -> None:
    while len(_compact_json_bytes(doc)) > MAX_FIRESTORE_PAYLOAD_BYTES:
        encoded_len = len(_compact_json_bytes(doc))
        ratio = (MAX_FIRESTORE_PAYLOAD_BYTES / max(1, encoded_len)) * 0.85
        playlists = doc.get("playlists") or []
        total_pl_tracks = sum(len(pl.get("tracks") or []) for pl in playlists)
        if total_pl_tracks > 0:
            for pl in playlists:
                tr = pl.get("tracks") or []
                if tr:
                    keep = min(max(0, len(tr) - 1), int(len(tr) * ratio))
                    pl["tracks"] = tr[:keep]
            continue
        liked = doc.get("liked") or []
        if len(liked) > 100:
            keep = min(len(liked) - 1, int(len(liked) * ratio))
            doc["liked"] = liked[:keep]
            continue
        if playlists:
            keep = min(len(playlists) - 1, int(len(playlists) * ratio))
            doc["playlists"] = playlists[:keep]
            continue
        if doc.get("savedAlbums"):
            doc["savedAlbums"] = doc["savedAlbums"][: len(doc["savedAlbums"]) // 2]
            continue
        if doc.get("savedArtists"):
            doc["savedArtists"] = doc["savedArtists"][: len(doc["savedArtists"]) // 2]
            continue
        if doc.get("homePicks"):
            doc["homePicks"] = doc["homePicks"][: len(doc["homePicks"]) // 2]
            continue
        if doc.get("homeFeatured"):
            doc["homeFeatured"] = doc["homeFeatured"][: len(doc["homeFeatured"]) // 2]
            continue
        if liked:
            doc["liked"] = liked[: len(liked) // 2]
        else:
            break


def _cap_history_doc_bytes(doc: dict[str, Any]) -> None:
    while len(_compact_json_bytes(doc)) > MAX_FIRESTORE_PAYLOAD_BYTES:
        encoded_len = len(_compact_json_bytes(doc))
        ratio = (MAX_FIRESTORE_PAYLOAD_BYTES / max(1, encoded_len)) * 0.85
        sessions = doc.get("sessions") or []
        if len(sessions) > 50:
            target_keep = max(1, int(len(sessions) * ratio))
            drop = min(len(sessions), max(1, len(sessions) - target_keep))
            doc["sessions"] = sessions[drop:]
        elif doc.get("recent"):
            doc["recent"] = doc["recent"][: len(doc["recent"]) // 2]
        elif sessions:
            doc["sessions"] = sessions[1:]
        else:
            break


def _is_public_browsable_collection_id(cid: str) -> bool:
    clean = (cid or "").strip()
    if not clean or clean in ("LM", "SE"):
        return False
    if clean.startswith("RDTMAK"):
        return False
    if clean.startswith("RDT") and not clean.startswith("RDCLAK"):
        return False
    return True


def merge_library_docs(local: dict[str, Any], remote: dict[str, Any] | None, now_ts: int | None = None) -> dict[str, Any]:
    """Byte-compatible union merge matching `mobile/src/sync.rs::merge_library`."""
    ts = int(now_ts if now_ts is not None else max(int(local.get("updatedAt") or 0), int((remote or {}).get("updatedAt") or 0), _now()))
    if not remote:
        doc = {
            "schemaVersion": SCHEMA_VERSION,
            "updatedAt": ts,
            "liked": _dedup_tracks(list(local.get("liked") or []), MAX_CLOUD_LIKED),
            "playlists": [],
            "savedAlbums": _dedup_collections(list(local.get("savedAlbums") or []), MAX_CLOUD_COLLECTIONS),
            "savedArtists": _dedup_collections(list(local.get("savedArtists") or []), MAX_CLOUD_COLLECTIONS),
            "homePicks": _dedup_tracks(list(local.get("homePicks") or []), MAX_CLOUD_HOME_PICKS),
            "homeFeatured": _dedup_collections(list(local.get("homeFeatured") or []), MAX_CLOUD_HOME_FEATURED),
            "homeUpdatedAt": int(local.get("homeUpdatedAt") or 0),
        }
        for i, pl in enumerate(local.get("playlists") or []):
            if len(doc["playlists"]) >= MAX_CLOUD_PLAYLISTS:
                break
            title = _clean_playlist_title(str(pl.get("title") or ""))
            if not title:
                continue
            pid = str(pl.get("id") or "").strip() or _fallback_playlist_id(title, i)
            doc["playlists"].append({
                "id": pid,
                "title": title,
                "tracks": _dedup_tracks(list(pl.get("tracks") or []), MAX_CLOUD_PLAYLIST_TRACKS),
            })
        _cap_library_doc_bytes(doc)
        return doc

    liked = _dedup_tracks(list(local.get("liked") or []) + list(remote.get("liked") or []), MAX_CLOUD_LIKED)
    albums = _dedup_collections(list(local.get("savedAlbums") or []) + list(remote.get("savedAlbums") or []), MAX_CLOUD_COLLECTIONS)
    artists = _dedup_collections(list(local.get("savedArtists") or []) + list(remote.get("savedArtists") or []), MAX_CLOUD_COLLECTIONS)

    merged_pls: list[dict[str, Any]] = []
    by_id: dict[str, int] = {}
    by_title: dict[str, int] = {}

    def ingest_pl(pl: dict[str, Any], salt: int) -> None:
        if not isinstance(pl, dict):
            return
        title = _clean_playlist_title(str(pl.get("title") or ""))
        if not title:
            return
        pid = str(pl.get("id") or "").strip() or _fallback_playlist_id(title, salt)
        tkey = _norm_title(title)
        idx = by_id.get(pid)
        if idx is None:
            idx = by_title.get(tkey)
        raw_tracks = list(pl.get("tracks") or [])
        if idx is not None:
            cur = merged_pls[idx]
            cur["tracks"] = _dedup_tracks(cur["tracks"] + raw_tracks, MAX_CLOUD_PLAYLIST_TRACKS)
            # Prefer canonical stable prefixes if merging duplicate titles
            if cur["id"].startswith("mobpl_") and not pid.startswith("mobpl_"):
                cur["id"] = pid
                by_id[pid] = idx
        else:
            if len(merged_pls) >= MAX_CLOUD_PLAYLISTS:
                return
            pos = len(merged_pls)
            merged_pls.append({
                "id": pid,
                "title": title,
                "tracks": _dedup_tracks(raw_tracks, MAX_CLOUD_PLAYLIST_TRACKS),
            })
            by_id[pid] = pos
            by_title[tkey] = pos

    for i, pl in enumerate(local.get("playlists") or []):
        ingest_pl(pl, i)
    for i, pl in enumerate(remote.get("playlists") or []):
        ingest_pl(pl, i + 10_000)

    local_home_ts = int(local.get("homeUpdatedAt") or 0)
    remote_home_ts = int(remote.get("homeUpdatedAt") or 0)
    local_picks = list(local.get("homePicks") or [])
    remote_picks = list(remote.get("homePicks") or [])
    local_feat = list(local.get("homeFeatured") or [])
    remote_feat = list(remote.get("homeFeatured") or [])
    if remote_home_ts >= local_home_ts:
        home_picks = _dedup_tracks(remote_picks if remote_picks else local_picks, MAX_CLOUD_HOME_PICKS)
        home_feat = _dedup_collections(remote_feat if remote_feat else local_feat, MAX_CLOUD_HOME_FEATURED)
    else:
        home_picks = _dedup_tracks(local_picks if local_picks else remote_picks, MAX_CLOUD_HOME_PICKS)
        home_feat = _dedup_collections(local_feat if local_feat else remote_feat, MAX_CLOUD_HOME_FEATURED)

    out = {
        "schemaVersion": SCHEMA_VERSION,
        "updatedAt": ts,
        "liked": liked,
        "playlists": merged_pls,
        "savedAlbums": albums,
        "savedArtists": artists,
        "homePicks": home_picks,
        "homeFeatured": home_feat,
        "homeUpdatedAt": max(local_home_ts, remote_home_ts),
    }
    _cap_library_doc_bytes(out)
    return out


def merge_history_docs(local: dict[str, Any], remote: dict[str, Any] | None, now_ts: int | None = None) -> dict[str, Any]:
    """Byte-compatible union merge matching `mobile/src/sync.rs::merge_history`."""
    ts = int(now_ts if now_ts is not None else max(int(local.get("updatedAt") or 0), int((remote or {}).get("updatedAt") or 0), _now()))
    recent = _dedup_tracks(
        list(local.get("recent") or []) + list((remote or {}).get("recent") or []),
        MAX_CLOUD_RECENT,
    )
    session_map: dict[str, dict[str, Any]] = {}
    for raw in list(local.get("sessions") or []) + list((remote or {}).get("sessions") or []):
        if not isinstance(raw, dict):
            continue
        clean_tr = _sanitize_track(raw.get("track") or {})
        if clean_tr is None:
            continue
        t_stamp = int(raw.get("timestamp") or 0)
        ms = max(0, min(7_200_000, int(raw.get("milliseconds") or 0)))
        if t_stamp <= 0 or ms < 8000:
            continue
        sid = str(raw.get("id") or f"{clean_tr['id']}:{t_stamp}").strip() or f"{clean_tr['id']}:{t_stamp}"
        existing = session_map.get(sid)
        if existing is None:
            session_map[sid] = {
                "id": sid,
                "track": clean_tr,
                "timestamp": t_stamp,
                "milliseconds": ms,
            }
        else:
            existing["milliseconds"] = max(existing["milliseconds"], ms)
            existing["timestamp"] = max(existing["timestamp"], t_stamp)

    sessions = sorted(session_map.values(), key=lambda s: int(s["timestamp"]))
    if len(sessions) > MAX_CLOUD_SESSIONS:
        sessions = sessions[-MAX_CLOUD_SESSIONS:]
    out = {
        "schemaVersion": SCHEMA_VERSION,
        "updatedAt": ts,
        "recent": recent,
        "sessions": sessions,
    }
    _cap_history_doc_bytes(out)
    return out


def merge_settings_docs(local: dict[str, Any], remote: dict[str, Any] | None) -> tuple[dict[str, Any], bool]:
    """LWW merge matching `mobile/src/sync.rs::merge_settings`. Returns (winner, used_remote)."""
    if not remote:
        return dict(local), False
    local_ts = int(local.get("updatedAt") or 0)
    remote_ts = int(remote.get("updatedAt") or 0)
    if remote_ts > local_ts:
        merged = dict(local)
        merged.update(remote)
        merged["schemaVersion"] = SCHEMA_VERSION
        merged["updatedAt"] = remote_ts
        return merged, True
    return dict(local), False


@dataclass
class _GoogleFlow:
    expires_at: float
    status: str = "pending"  # pending | done | error
    error: str = ""


class SoraCloudService:
    """Thread-safe Firebase Auth + Firestore 2-way Sync client for Sora PC."""

    def __init__(
        self,
        data_dir: Path,
        state_store: Any,
        stats_service: Any,
        ytm_service: Any,
        *,
        api_key: str = FIREBASE_API_KEY,
        project_id: str = FIREBASE_PROJECT_ID,
    ) -> None:
        self.data_dir = Path(data_dir)
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self.session_path = self.data_dir / "sora_cloud_session.json"
        self.cache_path = self.data_dir / "sora_cloud_cache.json"
        self.state_store = state_store
        self.stats_service = stats_service
        self.ytm_service = ytm_service
        self.api_key = api_key
        self.project_id = project_id
        self.auth_domain = f"{project_id}.firebaseapp.com"
        self.firestore_base = f"https://firestore.googleapis.com/v1/projects/{project_id}/databases/(default)/documents"

        self._lock = threading.RLock()
        self._sync_lock = threading.Lock()
        self._http = requests.Session()
        self._session: dict[str, Any] | None = None
        self._cache: dict[str, Any] = {
            "likedTracks": [],
            "savedAlbums": [],
            "savedArtists": [],
        }
        self._google_flows: dict[str, _GoogleFlow] = {}
        self._sync_timer: threading.Timer | None = None
        self._syncing = False
        self._last_error = ""
        self._load()

    def _load(self) -> None:
        if self.session_path.exists():
            try:
                raw = json.loads(self.session_path.read_text(encoding="utf-8"))
                if isinstance(raw, dict) and raw.get("uid") and raw.get("refreshToken"):
                    self._session = raw
            except Exception:
                self._session = None
        if self.cache_path.exists():
            try:
                raw = json.loads(self.cache_path.read_text(encoding="utf-8"))
                if isinstance(raw, dict):
                    self._cache["likedTracks"] = list(raw.get("likedTracks") or [])
                    self._cache["savedAlbums"] = list(raw.get("savedAlbums") or [])
                    self._cache["savedArtists"] = list(raw.get("savedArtists") or [])
                    self._cache["homePicks"] = list(raw.get("homePicks") or [])
                    self._cache["homeFeatured"] = list(raw.get("homeFeatured") or [])
                    self._cache["homeUpdatedAt"] = int(raw.get("homeUpdatedAt") or 0)
            except Exception:
                pass

    def _save_session_unlocked(self) -> None:
        if self._session is None:
            try:
                self.session_path.unlink(missing_ok=True)
            except Exception:
                pass
            return
        tmp = self.session_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self._session, ensure_ascii=False, indent=2), encoding="utf-8")
        tmp.replace(self.session_path)

    def _save_cache_unlocked(self) -> None:
        tmp = self.cache_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self._cache, ensure_ascii=False, indent=2), encoding="utf-8")
        tmp.replace(self.cache_path)

    def _current_profile_avatar(self) -> str:
        try:
            if self.state_store is not None:
                return sanitize_profile_avatar(self.state_store.get().get("profileAvatar"))
        except Exception:
            pass
        return ""

    def _public_account(self, sess: dict[str, Any] | None) -> dict[str, Any] | None:
        if not sess:
            return None
        name = str(sess.get("displayName") or "").strip()
        email = str(sess.get("email") or "").strip()
        label = name or (email.split("@")[0] if "@" in email else "Sora")
        initial = label[:1].upper() if label else "S"
        return {
            "uid": sess.get("uid") or "",
            "email": email,
            "displayName": name or label,
            "provider": sess.get("provider") or "password",
            "initial": initial,
            "avatar": self._current_profile_avatar(),
            "autoMirrorYtm": bool(sess.get("autoMirrorYtm", True)),
            "lastSyncAt": int(sess.get("lastSyncAt") or 0),
            "lastSyncSummary": str(sess.get("lastSyncSummary") or ""),
        }

    def status(self) -> dict[str, Any]:
        with self._lock:
            acct = self._public_account(self._session)
            return {
                "signedIn": acct is not None,
                "account": acct,
                "syncing": self._syncing,
                "lastError": self._last_error,
                "ytmAuthenticated": bool(getattr(self.ytm_service, "is_authenticated", False)),
                "projectId": self.project_id,
            }

    def get_synced_library_overlay(self) -> dict[str, Any]:
        with self._lock:
            return {
                "likedTracks": list(self._cache.get("likedTracks") or []),
                "savedAlbums": list(self._cache.get("savedAlbums") or []),
                "savedArtists": list(self._cache.get("savedArtists") or []),
                "homePicks": list(self._cache.get("homePicks") or []),
                "homeFeatured": list(self._cache.get("homeFeatured") or []),
                "homeUpdatedAt": int(self._cache.get("homeUpdatedAt") or 0),
            }

    def set_config(self, auto_mirror_ytm: bool | None = None) -> dict[str, Any]:
        with self._lock:
            if self._session is not None and auto_mirror_ytm is not None:
                self._session["autoMirrorYtm"] = bool(auto_mirror_ytm)
                self._save_session_unlocked()
        return self.status()

    def update_profile(
        self,
        *,
        display_name: str | None = None,
        profile_avatar: str | None = None,
    ) -> dict[str, Any]:
        """Update displayName (Firebase + Firestore profile) and/or profileAvatar (AppState + CloudSettingsDoc)."""
        clean_name: str | None = None
        if display_name is not None:
            clean_name = " ".join(str(display_name).strip().split())[:MAX_DISPLAY_NAME_CHARS]
            if not clean_name:
                raise ValueError("Tên hiển thị không được để trống.")

        clean_avatar: str | None = None
        if profile_avatar is not None:
            clean_avatar = validate_profile_avatar(profile_avatar, max_chars=MAX_PROFILE_AVATAR_CHARS)

        if clean_avatar is not None and self.state_store is not None:
            self.state_store.update({"profileAvatar": clean_avatar})

        updated_sess: dict[str, Any] | None = None
        if clean_name is not None:
            with self._lock:
                has_sess = self._session is not None
            if not has_sess:
                raise RuntimeError("Bạn chưa đăng nhập Sora Cloud.")
            sess = self._ensure_valid_token()
            try:
                self._identity_post(
                    "accounts:update",
                    {"idToken": sess["idToken"], "displayName": clean_name, "returnSecureToken": False},
                )
            except Exception:
                pass
            sess["displayName"] = clean_name
            self._upsert_user_profile(sess)
            with self._lock:
                if self._session is not None and self._session.get("uid") == sess.get("uid"):
                    self._session["displayName"] = clean_name
                    self._save_session_unlocked()
                    updated_sess = dict(self._session)

        if clean_avatar is not None:
            self.note_settings_changed()

        if updated_sess is None:
            with self._lock:
                updated_sess = dict(self._session) if self._session else None

        return {
            "ok": True,
            "account": self._public_account(updated_sess),
            "profileAvatar": self._current_profile_avatar(),
            "status": self.status(),
        }

    # --- Identity Toolkit helpers ---
    def _identity_post(self, action: str, payload: dict[str, Any]) -> dict[str, Any]:
        url = f"{IDENTITY_BASE}/{action}?key={quote(self.api_key)}"
        resp = self._http.post(url, json=payload, timeout=(8, 15))
        if not (200 <= resp.status_code < 300):
            raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))
        return resp.json() if resp.text else {}

    def _ensure_valid_token(self) -> dict[str, Any]:
        with self._lock:
            sess = dict(self._session) if self._session else None
        if not sess:
            raise RuntimeError("Bạn chưa đăng nhập Sora Cloud.")
        if int(sess.get("expiresAt") or 0) > _now() + 120 and sess.get("idToken"):
            return sess
        refresh = str(sess.get("refreshToken") or "").strip()
        if not refresh:
            raise RuntimeError("Phiên đăng nhập không có refresh token. Vui lòng đăng nhập lại.")
        url = f"{SECURE_TOKEN_URL}?key={quote(self.api_key)}"
        resp = self._http.post(
            url,
            data={"grant_type": "refresh_token", "refresh_token": refresh},
            timeout=(8, 15),
        )
        if not (200 <= resp.status_code < 300):
            raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))
        data = resp.json()
        new_id = str(data.get("id_token") or "")
        new_refresh = str(data.get("refresh_token") or refresh)
        exp_in = int(data.get("expires_in") or 3600)
        if not new_id:
            raise RuntimeError("Firebase không trả về idToken mới.")
        with self._lock:
            if self._session is None or self._session.get("uid") != sess.get("uid"):
                raise RuntimeError("Phiên đăng nhập đã thay đổi.")
            self._session["idToken"] = new_id
            self._session["refreshToken"] = new_refresh
            self._session["expiresAt"] = _now() + max(60, exp_in)
            self._save_session_unlocked()
            return dict(self._session)

    # --- Firestore REST helpers ---
    def _firestore_get(self, path: str, id_token: str) -> dict[str, Any] | None:
        url = f"{self.firestore_base}/{path}"
        resp = self._http.get(url, headers={"Authorization": f"Bearer {id_token}"}, timeout=(8, 15))
        if resp.status_code == 404:
            return None
        if not (200 <= resp.status_code < 300):
            raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))
        return resp.json()

    def _firestore_patch(self, path: str, id_token: str, fields: dict[str, Any], field_paths: list[str]) -> None:
        params = [("updateMask.fieldPaths", fp) for fp in field_paths]
        url = f"{self.firestore_base}/{path}"
        resp = self._http.patch(
            url,
            params=params,
            headers={"Authorization": f"Bearer {id_token}"},
            json={"fields": fields},
            timeout=(8, 15),
        )
        if not (200 <= resp.status_code < 300):
            raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))

    def _firestore_delete(self, path: str, id_token: str) -> None:
        url = f"{self.firestore_base}/{path}"
        resp = self._http.delete(url, headers={"Authorization": f"Bearer {id_token}"}, timeout=(8, 15))
        if resp.status_code == 404 or (200 <= resp.status_code < 300):
            return
        raise RuntimeError(_translate_firebase_error(resp.status_code, resp.text))

    def _upsert_user_profile(self, sess: dict[str, Any]) -> None:
        fields = {
            "displayName": {"stringValue": str(sess.get("displayName") or "")[:MAX_DISPLAY_NAME_CHARS]},
            "email": {"stringValue": str(sess.get("email") or "")},
            "provider": {"stringValue": "google" if sess.get("provider") == "google" else "password"},
            "updatedAt": {"integerValue": str(_now())},
        }
        self._firestore_patch(
            f"users/{sess['uid']}",
            sess["idToken"],
            fields,
            ["displayName", "email", "provider", "updatedAt"],
        )

    def _pull_profile_on_sign_in(self, sess: dict[str, Any]) -> None:
        try:
            doc = self._firestore_get(f"users/{sess['uid']}", sess["idToken"])
            if doc and isinstance(doc.get("fields"), dict):
                f = doc["fields"]
                remote_name = str(((f.get("displayName") or {}).get("stringValue")) or "").strip()
                if remote_name:
                    sess["displayName"] = remote_name[:MAX_DISPLAY_NAME_CHARS]
                remote_email = str(((f.get("email") or {}).get("stringValue")) or "").strip()
                if not sess.get("email") and remote_email:
                    sess["email"] = remote_email
        except Exception:
            pass
        try:
            self._upsert_user_profile(sess)
        except Exception:
            pass

    def _save_new_session(self, data: dict[str, Any], *, provider: str, display_name: str = "") -> dict[str, Any]:
        uid = str(data.get("localId") or "").strip()
        id_token = str(data.get("idToken") or "").strip()
        refresh_token = str(data.get("refreshToken") or "").strip()
        if not uid or not id_token or not refresh_token:
            raise RuntimeError("Firebase không trả về đủ thông tin phiên đăng nhập.")
        email = str(data.get("email") or "").strip()
        name = (display_name or str(data.get("displayName") or "")).strip()[:MAX_DISPLAY_NAME_CHARS]
        if not name and "@" in email:
            name = email.split("@", 1)[0][:MAX_DISPLAY_NAME_CHARS]
        exp_in = int(data.get("expiresIn") or 3600)
        sess = {
            "uid": uid,
            "email": email,
            "displayName": name or "Sora",
            "provider": "google" if provider == "google" else "password",
            "idToken": id_token,
            "refreshToken": refresh_token,
            "expiresAt": _now() + max(60, exp_in),
            "lastSyncAt": 0,
            "lastSyncSummary": "",
            "autoMirrorYtm": True,
            "settingsUpdatedAt": 0,
        }
        self._pull_profile_on_sign_in(sess)
        with self._lock:
            self._session = sess
            self._last_error = ""
            self._save_session_unlocked()
        return self._public_account(sess) or {}

    # --- Auth APIs ---
    def sign_up_email(self, email: str, password: str, display_name: str = "") -> dict[str, Any]:
        clean_email = (email or "").strip().lower()
        if "@" not in clean_email:
            raise ValueError("Vui lòng nhập email hợp lệ.")
        if len(password or "") < 6:
            raise ValueError("Mật khẩu cần tối thiểu 6 ký tự.")
        data = self._identity_post(
            "accounts:signUp",
            {"email": clean_email, "password": password, "returnSecureToken": True},
        )
        clean_name = (display_name or "").strip()[:MAX_DISPLAY_NAME_CHARS]
        if clean_name and data.get("idToken"):
            try:
                self._identity_post(
                    "accounts:update",
                    {"idToken": data["idToken"], "displayName": clean_name, "returnSecureToken": False},
                )
            except Exception:
                pass
        acct = self._save_new_session(data, provider="password", display_name=clean_name)
        self.schedule_sync(delay_sec=0.3)
        return acct

    def sign_in_email(self, email: str, password: str) -> dict[str, Any]:
        clean_email = (email or "").strip().lower()
        if "@" not in clean_email or not password:
            raise ValueError("Vui lòng nhập đầy đủ email và mật khẩu.")
        data = self._identity_post(
            "accounts:signInWithPassword",
            {"email": clean_email, "password": password, "returnSecureToken": True},
        )
        acct = self._save_new_session(data, provider="password")
        self.schedule_sync(delay_sec=0.3)
        return acct

    def send_password_reset(self, email: str) -> None:
        clean_email = (email or "").strip().lower()
        if "@" not in clean_email:
            raise ValueError("Vui lòng nhập email hợp lệ.")
        self._identity_post("accounts:sendOobCode", {"requestType": "PASSWORD_RESET", "email": clean_email})

    def sign_out(self) -> None:
        with self._lock:
            if self._sync_timer is not None:
                self._sync_timer.cancel()
                self._sync_timer = None
            self._session = None
            self._last_error = ""
            self._save_session_unlocked()

    def delete_account(self) -> None:
        sess = self._ensure_valid_token()
        uid = sess["uid"]
        id_token = sess["idToken"]
        for section in ("library", "history", "settings"):
            self._firestore_delete(f"users/{uid}/sync/{section}", id_token)
        self._firestore_delete(f"users/{uid}", id_token)
        self._identity_post("accounts:delete", {"idToken": id_token})
        self.sign_out()

    # --- 1-Tap Google Sign-In via system browser + Firebase JS Auth bridge ---
    def _prune_flows_unlocked(self) -> None:
        now = time.monotonic()
        expired = [k for k, v in self._google_flows.items() if v.expires_at <= now]
        for k in expired:
            self._google_flows.pop(k, None)

    def start_google_flow(self, port: int, open_browser: bool = True) -> dict[str, str]:
        flow_id = secrets.token_urlsafe(24)
        with self._lock:
            self._prune_flows_unlocked()
            self._google_flows[flow_id] = _GoogleFlow(expires_at=time.monotonic() + GOOGLE_FLOW_TTL_SEC)
        # IMPORTANT: Use `localhost` (not 127.0.0.1) so Firebase Auth's default authorized domain accepts it
        auth_url = f"http://localhost:{int(port)}/api/cloud/google/page?flow={quote(flow_id)}"
        if open_browser:
            try:
                webbrowser.open(auth_url)
            except Exception:
                pass
        return {"flow": flow_id, "authUrl": auth_url}

    def has_valid_flow(self, flow_id: str) -> bool:
        with self._lock:
            self._prune_flows_unlocked()
            return flow_id in self._google_flows

    def render_google_auth_page(self, flow_id: str) -> str:
        safe_flow = json.dumps(flow_id)
        safe_cfg = json.dumps({
            "apiKey": self.api_key,
            "authDomain": self.auth_domain,
            "projectId": self.project_id,
        })
        return f"""<!DOCTYPE html>
<html lang="vi">
<head>
<meta charset="utf-8"/>
<meta name="viewport" content="width=device-width,initial-scale=1"/>
<title>Sora PC · Đăng nhập Google</title>
<style>
  :root {{ color-scheme: dark; }}
  body {{ margin:0; min-height:100vh; display:grid; place-items:center; background:#090b10; color:#f4f7fb; font-family:system-ui,-apple-system,"Segoe UI",sans-serif; }}
  .card {{ width:min(420px,92vw); background:#111520; border:1px solid #242b3d; border-radius:20px; padding:32px; box-sizing:border-box; text-align:center; box-shadow:0 24px 64px rgba(0,0,0,.55); }}
  .brand {{ font-size:32px; font-weight:800; letter-spacing:-.02em; background:linear-gradient(135deg,#38bdf8,#a78bfa); -webkit-background-clip:text; color:transparent; margin-bottom:6px; }}
  h1 {{ font-size:18px; margin:0 0 8px; font-weight:700; }}
  p {{ font-size:13.5px; color:#9aa5b8; line-height:1.5; margin:0 0 22px; }}
  button {{ width:100%; height:46px; border:none; border-radius:12px; font-size:14.5px; font-weight:700; cursor:pointer; background:#fff; color:#111827; display:flex; align-items:center; justify-content:center; gap:10px; transition:transform .12s,opacity .12s; }}
  button:hover {{ opacity:.92; transform:translateY(-1px); }}
  button:disabled {{ opacity:.55; cursor:default; transform:none; }}
  .status {{ margin-top:16px; font-size:13px; color:#93c5fd; min-height:20px; }}
  .status.err {{ color:#fca5a5; }}
  .status.ok {{ color:#6ee7b7; }}
</style>
<script src="https://www.gstatic.com/firebasejs/10.14.1/firebase-app-compat.js"></script>
<script src="https://www.gstatic.com/firebasejs/10.14.1/firebase-auth-compat.js"></script>
</head>
<body>
  <div class="card">
    <div class="brand">Sora</div>
    <h1>Đồng bộ tài khoản Google với PC</h1>
    <p>Đăng nhập cùng tài khoản Google đang dùng trên Sora Mobile để đồng bộ 2 chiều Likes, Playlist, Album, Lịch sử và Cài đặt.</p>
    <button id="btn-google" type="button">
      <svg width="18" height="18" viewBox="0 0 24 24"><path fill="#4285F4" d="M22.56 12.25c0-.78-.07-1.53-.2-2.25H12v4.26h5.92c-.26 1.37-1.04 2.53-2.21 3.31v2.77h3.57c2.08-1.92 3.28-4.74 3.28-8.09z"/><path fill="#34A853" d="M12 23c2.97 0 5.46-.98 7.28-2.66l-3.57-2.77c-.98.66-2.23 1.06-3.71 1.06-2.86 0-5.29-1.93-6.16-4.53H2.18v2.84C3.99 20.53 7.7 23 12 23z"/><path fill="#FBBC05" d="M5.84 14.09c-.22-.66-.35-1.36-.35-2.09s.13-1.43.35-2.09V7.07H2.18C1.43 8.55 1 10.22 1 12s.43 3.45 1.18 4.93l3.66-2.84z"/><path fill="#EA4335" d="M12 5.38c1.62 0 3.06.56 4.21 1.64l3.15-3.15C17.45 2.09 14.97 1 12 1 7.7 1 3.99 3.47 2.18 7.07l3.66 2.84c.87-2.6 3.3-4.53 6.16-4.53z"/></svg>
      <span>Tiếp tục với Google</span>
    </button>
    <div id="status" class="status">Bấm nút trên để chọn tài khoản Google.</div>
  </div>
<script>
(function() {{
  const FLOW = {safe_flow};
  const CFG = {safe_cfg};
  const statusEl = document.getElementById('status');
  const btn = document.getElementById('btn-google');
  const setStatus = (msg, cls) => {{ statusEl.textContent = msg; statusEl.className = 'status' + (cls ? ' ' + cls : ''); }};
  try {{
    firebase.initializeApp(CFG);
  }} catch (e) {{
    setStatus('Không khởi tạo được Firebase: ' + e.message, 'err');
    btn.disabled = true;
    return;
  }}
  const auth = firebase.auth();
  auth.setPersistence(firebase.auth.Auth.Persistence.NONE).catch(() => {{}});
  const provider = new firebase.auth.GoogleAuthProvider();
  provider.addScope('profile');
  provider.addScope('email');
  provider.setCustomParameters({{ prompt: 'select_account' }});

  async function finish(user) {{
    if (!user) return;
    btn.disabled = true;
    setStatus('Đang xác thực và liên kết với Sora PC...');
    const idToken = await user.getIdToken(true);
    const refreshToken = user.refreshToken || (user.stsTokenManager && user.stsTokenManager.refreshToken) || '';
    const resp = await fetch('/api/cloud/google/complete', {{
      method: 'POST',
      headers: {{ 'Content-Type': 'application/json' }},
      body: JSON.stringify({{ flow: FLOW, idToken, refreshToken }})
    }});
    const data = await resp.json().catch(() => ({{}}));
    if (!resp.ok) {{
      throw new Error(data.detail || data.error || ('HTTP ' + resp.status));
    }}
    setStatus('Đăng nhập thành công! Bạn có thể đóng tab này và quay lại Sora PC.', 'ok');
  }}

  auth.getRedirectResult().then(res => {{
    if (res && res.user) return finish(res.user);
  }}).catch(err => {{
    setStatus('Lỗi đăng nhập: ' + (err.message || err), 'err');
  }});

  btn.addEventListener('click', async () => {{
    btn.disabled = true;
    setStatus('Đang mở cửa sổ chọn tài khoản Google...');
    try {{
      const res = await auth.signInWithPopup(provider);
      await finish(res.user);
    }} catch (err) {{
      if (err && (err.code === 'auth/popup-blocked' || err.code === 'auth/operation-not-supported-in-this-environment')) {{
        setStatus('Popup bị chặn — đang chuyển hướng trực tiếp...');
        try {{
          await auth.signInWithRedirect(provider);
        }} catch (e2) {{
          btn.disabled = false;
          setStatus('Lỗi đăng nhập: ' + (e2.message || e2), 'err');
        }}
        return;
      }}
      btn.disabled = false;
      setStatus('Chưa hoàn tất: ' + (err.message || err), 'err');
    }}
  }});
}})();
</script>
</body>
</html>"""

    def complete_google_flow(self, flow_id: str, id_token: str, refresh_token: str) -> dict[str, Any]:
        with self._lock:
            self._prune_flows_unlocked()
            flow = self._google_flows.get(flow_id)
        if flow is None:
            raise ValueError("Lượt đăng nhập Google đã hết hạn. Hãy bấm lại trong Sora PC.")
        tok = (id_token or "").strip()
        ref = (refresh_token or "").strip()
        if not tok or not ref:
            raise ValueError("Thiếu token xác thực từ Google.")
        # Authoritative server-side verification via Firebase accounts:lookup (never trust client uid/email)
        lookup = self._identity_post("accounts:lookup", {"idToken": tok})
        users = lookup.get("users") or []
        if not users or not isinstance(users[0], dict):
            with self._lock:
                flow.status = "error"
                flow.error = "Token Google không hợp lệ."
            raise ValueError("Token Google không hợp lệ.")
        u = users[0]
        uid = str(u.get("localId") or "").strip()
        if not uid:
            raise ValueError("Firebase không trả về UID hợp lệ.")
        acct = self._save_new_session(
            {
                "localId": uid,
                "email": u.get("email") or "",
                "displayName": u.get("displayName") or "",
                "idToken": tok,
                "refreshToken": ref,
                "expiresIn": 3600,
            },
            provider="google",
        )
        with self._lock:
            flow.status = "done"
            flow.error = ""
        self.schedule_sync(delay_sec=0.3)
        return acct

    def poll_google_flow(self, flow_id: str) -> dict[str, Any]:
        with self._lock:
            self._prune_flows_unlocked()
            flow = self._google_flows.get(flow_id)
            if flow is None:
                return {"status": "expired", "error": "Lượt đăng nhập đã hết hạn."}
            if flow.status == "done":
                self._google_flows.pop(flow_id, None)
                return {"status": "done", "account": self._public_account(self._session)}
            if flow.status == "error":
                err = flow.error
                self._google_flows.pop(flow_id, None)
                return {"status": "error", "error": err}
            return {"status": "pending"}

    # --- Sync section encoding/decoding matching `sora_cloud.rs` ---
    def _read_section(self, uid: str, section: str, id_token: str) -> dict[str, Any] | None:
        doc = self._firestore_get(f"users/{uid}/sync/{section}", id_token)
        if not doc or not isinstance(doc.get("fields"), dict):
            return None
        payload_str = ((doc["fields"].get("payload") or {}).get("stringValue")) or ""
        if not payload_str:
            return None
        parsed = json.loads(payload_str)
        return parsed if isinstance(parsed, dict) else None

    def _write_section(self, uid: str, section: str, id_token: str, payload_obj: dict[str, Any]) -> None:
        payload_obj["schemaVersion"] = SCHEMA_VERSION
        encoded = _compact_json_bytes(payload_obj).decode("utf-8")
        if len(encoded.encode("utf-8")) > 400_000:
            raise RuntimeError(f"Dữ liệu {section} vượt giới hạn 400KB của Firestore.")
        fields = {
            "schemaVersion": {"integerValue": str(SCHEMA_VERSION)},
            "updatedAt": {"integerValue": str(int(payload_obj.get("updatedAt") or _now()))},
            "payload": {"stringValue": encoded},
        }
        self._firestore_patch(
            f"users/{uid}/sync/{section}",
            id_token,
            fields,
            ["schemaVersion", "updatedAt", "payload"],
        )

    def _build_track_lookup(self, st: dict[str, Any]) -> dict[str, dict[str, Any]]:
        lookup: dict[str, dict[str, Any]] = {}
        with self._lock:
            for t in (self._cache.get("likedTracks") or []) + (self._cache.get("homePicks") or []):
                c = _sanitize_track(t)
                if c:
                    lookup[c["id"]] = c
        for t in (st.get("queue") or []) + (st.get("recentTracks") or []):
            c = _sanitize_track(t)
            if c and c["id"] not in lookup:
                lookup[c["id"]] = c
        for pl in st.get("localPlaylists") or []:
            for t in pl.get("tracks") or []:
                c = _sanitize_track(t)
                if c and c["id"] not in lookup:
                    lookup[c["id"]] = c
        for ev in self.stats_service.export_sessions(limit=800):
            c = _sanitize_track(ev.get("track") or {})
            if c and c["id"] not in lookup:
                lookup[c["id"]] = c
        return lookup

    def _collect_ytm_mirror(self) -> tuple[list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]]]:
        liked: list[dict[str, Any]] = []
        playlists: list[dict[str, Any]] = []
        albums: list[dict[str, Any]] = []
        artists: list[dict[str, Any]] = []
        if not getattr(self.ytm_service, "is_authenticated", False):
            return liked, playlists, albums, artists
        try:
            res = self.ytm_service.get_liked_songs(limit=200) or {}
            liked.extend(_dedup_tracks(list(res.get("tracks") or []), MAX_CLOUD_LIKED))
        except Exception:
            pass
        try:
            raw_pls = self.ytm_service.get_library_playlists() or []
            for pl in raw_pls[:MAX_YTM_MIRROR_PLAYLISTS]:
                pid = str(pl.get("id") or "").strip()
                title = _clean_playlist_title(str(pl.get("title") or ""))
                if not pid or not title or pid in ("LM", "SE"):
                    continue
                try:
                    detail = self.ytm_service.get_playlist(pid) or {}
                    tracks = _dedup_tracks(list(detail.get("tracks") or []), MAX_CLOUD_PLAYLIST_TRACKS)
                except Exception:
                    tracks = []
                cloud_pid = pid if pid.startswith(("ytmpl_", "localpl_", "mobpl_")) else f"ytmpl_{pid}"
                playlists.append({"id": cloud_pid, "title": title, "tracks": tracks})
        except Exception:
            pass
        try:
            albums.extend(_dedup_collections(list(self.ytm_service.get_library_albums() or []), MAX_CLOUD_COLLECTIONS))
        except Exception:
            pass
        try:
            artists.extend(_dedup_collections(list(self.ytm_service.get_library_artists() or []), MAX_CLOUD_COLLECTIONS))
        except Exception:
            pass
        return liked, playlists, albums, artists

    def _collect_ytm_home(self) -> tuple[list[dict[str, Any]], list[dict[str, Any]], int]:
        picks: list[dict[str, Any]] = []
        featured: list[dict[str, Any]] = []
        if not getattr(self.ytm_service, "is_authenticated", False):
            return picks, featured, 0
        try:
            sections = self.ytm_service.get_home(limit=12, force_refresh=False) or []
        except Exception:
            return picks, featured, 0
        for sec in sections:
            if not isinstance(sec, dict):
                continue
            for it in sec.get("items") or []:
                if not isinstance(it, dict):
                    continue
                kind = str(it.get("kind") or "").lower()
                raw_id = str(it.get("id") or it.get("browseId") or "").strip()
                if not raw_id:
                    continue
                if kind in ("album", "playlist") or (kind != "track" and not _VIDEO_ID_RE.match(raw_id)):
                    if kind in ("album", "playlist") and _is_public_browsable_collection_id(raw_id):
                        featured.append({
                            "id": raw_id,
                            "title": str(it.get("title") or "").strip()[:200],
                            "subtitle": str(it.get("subtitle") or it.get("artist") or "").strip()[:200],
                            "thumbnail": str(it.get("thumbnail") or "").strip(),
                        })
                    continue
                clean = _sanitize_track(it)
                if clean is not None:
                    picks.append(clean)
        dedup_picks = _dedup_tracks(picks, MAX_CLOUD_HOME_PICKS)
        dedup_feat = _dedup_collections(featured, MAX_CLOUD_HOME_FEATURED)
        updated_at = _now() if (dedup_picks or dedup_feat) else 0
        return dedup_picks, dedup_feat, updated_at

    def _build_local_library(self, st: dict[str, Any], include_ytm: bool) -> dict[str, Any]:
        lookup = self._build_track_lookup(st)
        liked_tracks: list[dict[str, Any]] = []
        for tid in st.get("likedIds") or []:
            if tid in lookup:
                liked_tracks.append(lookup[tid])

        playlists: list[dict[str, Any]] = []
        for pl in st.get("localPlaylists") or []:
            pid = str(pl.get("id") or "").strip()
            title = _clean_playlist_title(str(pl.get("title") or ""))
            if not pid or not title:
                continue
            playlists.append({
                "id": pid,
                "title": title,
                "tracks": _dedup_tracks(list(pl.get("tracks") or []), MAX_CLOUD_PLAYLIST_TRACKS),
            })

        with self._lock:
            albums = list(self._cache.get("savedAlbums") or [])
            artists = list(self._cache.get("savedArtists") or [])
            home_picks = list(self._cache.get("homePicks") or [])
            home_featured = list(self._cache.get("homeFeatured") or [])
            home_updated_at = int(self._cache.get("homeUpdatedAt") or 0)

        if include_ytm:
            y_liked, y_pls, y_albums, y_artists = self._collect_ytm_mirror()
            liked_tracks = y_liked + liked_tracks
            playlists = playlists + y_pls
            albums = y_albums + albums
            artists = y_artists + artists
            y_picks, y_feat, y_home_ts = self._collect_ytm_home()
            if y_picks or y_feat:
                home_picks = y_picks
                home_featured = y_feat
                home_updated_at = y_home_ts

        doc = {
            "schemaVersion": SCHEMA_VERSION,
            "updatedAt": _now(),
            "liked": _dedup_tracks(liked_tracks, MAX_CLOUD_LIKED),
            "playlists": playlists[:MAX_CLOUD_PLAYLISTS],
            "savedAlbums": _dedup_collections(albums, MAX_CLOUD_COLLECTIONS),
            "savedArtists": _dedup_collections(artists, MAX_CLOUD_COLLECTIONS),
            "homePicks": _dedup_tracks(home_picks, MAX_CLOUD_HOME_PICKS),
            "homeFeatured": _dedup_collections(home_featured, MAX_CLOUD_HOME_FEATURED),
            "homeUpdatedAt": home_updated_at,
        }
        _cap_library_doc_bytes(doc)
        return doc

    def _build_local_history(self, st: dict[str, Any]) -> dict[str, Any]:
        doc = {
            "schemaVersion": SCHEMA_VERSION,
            "updatedAt": _now(),
            "recent": _dedup_tracks(list(st.get("recentTracks") or []), MAX_CLOUD_RECENT),
            "sessions": self.stats_service.export_sessions(limit=MAX_CLOUD_SESSIONS),
        }
        _cap_history_doc_bytes(doc)
        return doc

    def _build_local_settings(self, st: dict[str, Any], updated_at: int) -> dict[str, Any]:
        dsp = st.get("audioDsp") or {}
        bands_raw = list(dsp.get("eqBands") or [0] * 10)
        bands = [max(-12, min(12, int(b))) for b in (bands_raw + [0] * 10)[:10]]
        viz = str(dsp.get("visualizer") or "bars")
        mob_viz = "off" if viz == "off" else "wave" if viz == "glow" else "bars"
        speed = max(50, min(200, int(round(float(dsp.get("speed") or 1.0) * 100))))
        trans = str(st.get("lyricsBilingual") or "off").lower()
        if trans not in _SAFE_TRANSLATION:
            trans = "off"
        return {
            "schemaVersion": SCHEMA_VERSION,
            "updatedAt": int(updated_at or 0),
            "theme": str(st.get("theme") or "obsidian"),
            "eqPreset": str(dsp.get("eqPreset") or "flat"),
            "eqBands": bands,
            "bassBoost": 0,
            "reverb": max(0, min(100, int(dsp.get("reverb") or 0))),
            "crossfadeSec": max(0, min(12, int(dsp.get("crossfadeSec") or 0))),
            "normalize": bool(dsp.get("normalize", False)),
            "visualizerMode": mob_viz,
            "animeWallpaper": str((st.get("themeCustom") or {}).get("animeId") or ""),
            "speed": speed,
            "lyricsTranslation": trans,
            "searchHistory": [],
            "endless": bool(st.get("endlessPlayback", True)),
            "tasteGenres": _sanitize_taste_genres(st.get("tasteGenres")),
            "tasteExplore": _sanitize_taste_explore(st.get("tasteExplore"), 35),
            "profileAvatar": sanitize_profile_avatar(st.get("profileAvatar")),
        }

    def _apply_merged_library(self, merged: dict[str, Any]) -> None:
        liked = list(merged.get("liked") or [])
        liked_ids_merged = list(dict.fromkeys([t["id"] for t in liked] + list(self.state_store.get().get("likedIds") or [])))
        with self._lock:
            self._cache["likedTracks"] = liked
            self._cache["savedAlbums"] = list(merged.get("savedAlbums") or [])
            self._cache["savedArtists"] = list(merged.get("savedArtists") or [])
            self._cache["homePicks"] = list(merged.get("homePicks") or [])
            self._cache["homeFeatured"] = list(merged.get("homeFeatured") or [])
            self._cache["homeUpdatedAt"] = int(merged.get("homeUpdatedAt") or 0)
            self._save_cache_unlocked()

        st = self.state_store.get()
        local_pls = list(st.get("localPlaylists") or [])
        local_by_id = {str(p.get("id") or ""): i for i, p in enumerate(local_pls)}
        local_by_title = {_norm_title(str(p.get("title") or "")): i for i, p in enumerate(local_pls)}
        ytm_authed = bool(getattr(self.ytm_service, "is_authenticated", False))

        pls_changed = False
        for pl in merged.get("playlists") or []:
            pid = str(pl.get("id") or "")
            title = str(pl.get("title") or "").strip()
            tracks = list(pl.get("tracks") or [])
            if not pid or not title:
                continue
            # Avoid duplicating PC's own YTM playlists into localPlaylists when YTM cookies are already active
            if pid.startswith("ytmpl_") and ytm_authed:
                continue
            idx = local_by_id.get(pid)
            if idx is None:
                idx = local_by_title.get(_norm_title(title))
            if idx is not None:
                existing = local_pls[idx]
                combined = _dedup_tracks(list(existing.get("tracks") or []) + tracks, MAX_CLOUD_PLAYLIST_TRACKS)
                if len(combined) != len(existing.get("tracks") or []):
                    existing["tracks"] = combined
                    pls_changed = True
            else:
                local_id = pid if pid.startswith("localpl_") else f"localpl_{pid}"
                local_pls.append({
                    "id": local_id,
                    "title": title,
                    "description": "Đồng bộ từ Sora Cloud",
                    "createdAt": _now(),
                    "tracks": tracks,
                })
                local_by_id[local_id] = len(local_pls) - 1
                local_by_title[_norm_title(title)] = len(local_pls) - 1
                pls_changed = True

        patch: dict[str, Any] = {"likedIds": liked_ids_merged}
        if pls_changed:
            patch["localPlaylists"] = local_pls
        self.state_store.update(patch)

    def _apply_merged_history(self, merged: dict[str, Any]) -> None:
        recent = list(merged.get("recent") or [])
        if recent:
            cur_recent = list(self.state_store.get().get("recentTracks") or [])
            combined = _dedup_tracks(cur_recent + recent, MAX_CLOUD_RECENT)
            self.state_store.update({"recentTracks": combined})
        self.stats_service.merge_cloud_sessions(list(merged.get("sessions") or []))

    def _apply_remote_settings(self, winner: dict[str, Any], used_remote: bool) -> None:
        if not used_remote:
            return
        st = self.state_store.get()
        cur_dsp = dict(st.get("audioDsp") or {})
        preset = str(winner.get("eqPreset") or cur_dsp.get("eqPreset") or "flat")
        bands = list(winner.get("eqBands") or _EQ_PRESET_BANDS.get(preset, [0] * 10))
        cur_dsp["eqPreset"] = preset
        cur_dsp["eqBands"] = [max(-12, min(12, int(b))) for b in (bands + [0] * 10)[:10]]
        cur_dsp["reverb"] = max(0, min(100, int(winner.get("reverb") or 0)))
        cur_dsp["crossfadeSec"] = max(0, min(12, int(winner.get("crossfadeSec") or 0)))
        cur_dsp["normalize"] = bool(winner.get("normalize", False))
        cur_dsp["speed"] = round(max(50, min(200, int(winner.get("speed") or 100))) / 100.0, 2)
        viz = str(winner.get("visualizerMode") or "bars")
        cur_dsp["visualizer"] = "off" if viz == "off" else "glow" if viz == "wave" else "both"
        trans = str(winner.get("lyricsTranslation") or "off").lower()
        if trans not in _SAFE_TRANSLATION:
            trans = "off"
        patch: dict[str, Any] = {
            "theme": str(winner.get("theme") or st.get("theme") or "obsidian"),
            "audioDsp": cur_dsp,
            "lyricsBilingual": trans,
            "endlessPlayback": bool(winner.get("endless", True)),
        }
        if "tasteGenres" in winner or "taste_genres" in winner:
            raw_genres = winner["tasteGenres"] if "tasteGenres" in winner else winner["taste_genres"]
            patch["tasteGenres"] = _sanitize_taste_genres(raw_genres)
        if "tasteExplore" in winner or "taste_explore" in winner:
            raw_explore = winner["tasteExplore"] if "tasteExplore" in winner else winner["taste_explore"]
            patch["tasteExplore"] = _sanitize_taste_explore(raw_explore, int(st.get("tasteExplore", 35)))
        if "animeWallpaper" in winner or "anime_wallpaper" in winner:
            raw_anime = winner["animeWallpaper"] if "animeWallpaper" in winner else winner["anime_wallpaper"]
            cur_theme_custom = dict(st.get("themeCustom") or {})
            cur_theme_custom["animeId"] = str(raw_anime or "").strip()[:120]
            patch["themeCustom"] = cur_theme_custom
        if "profileAvatar" in winner or "profile_avatar" in winner:
            raw_avatar = winner["profileAvatar"] if "profileAvatar" in winner else winner["profile_avatar"]
            patch["profileAvatar"] = sanitize_profile_avatar(raw_avatar)
        self.state_store.update(patch)

    def note_settings_changed(self) -> None:
        with self._lock:
            if self._session is not None:
                self._session["settingsUpdatedAt"] = _now()
                self._save_session_unlocked()
        self.schedule_sync(delay_sec=3.0)

    def schedule_sync(self, delay_sec: float = 3.0) -> None:
        with self._lock:
            if self._session is None:
                return
            if self._sync_timer is not None:
                self._sync_timer.cancel()
            t = threading.Timer(max(0.1, float(delay_sec)), self._run_bg_sync)
            t.daemon = True
            t.name = "sora-cloud-autosync"
            self._sync_timer = t
            t.start()

    def _run_bg_sync(self) -> None:
        try:
            self.sync_now()
        except Exception:
            pass

    def sync_now(self, include_ytm: bool | None = None) -> dict[str, Any]:
        if not self._sync_lock.acquire(blocking=False):
            return {"ok": False, "busy": True, "status": self.status()}
        with self._lock:
            self._syncing = True
            self._last_error = ""
        try:
            sess = self._ensure_valid_token()
            uid = sess["uid"]
            id_token = sess["idToken"]
            mirror_ytm = bool(sess.get("autoMirrorYtm", True)) if include_ytm is None else bool(include_ytm)
            st = self.state_store.get()

            # 1. Library 2-way union merge (+ optional YTM library mirror)
            local_lib = self._build_local_library(st, include_ytm=mirror_ytm)
            remote_lib = self._read_section(uid, "library", id_token)
            merged_lib = merge_library_docs(local_lib, remote_lib, now_ts=_now())
            self._write_section(uid, "library", id_token, merged_lib)
            self._apply_merged_library(merged_lib)

            # 2. History 2-way union merge
            local_hist = self._build_local_history(self.state_store.get())
            remote_hist = self._read_section(uid, "history", id_token)
            merged_hist = merge_history_docs(local_hist, remote_hist, now_ts=_now())
            self._write_section(uid, "history", id_token, merged_hist)
            self._apply_merged_history(merged_hist)

            # 3. Settings LWW merge
            local_set = self._build_local_settings(self.state_store.get(), int(sess.get("settingsUpdatedAt") or 0))
            remote_set = self._read_section(uid, "settings", id_token)
            winner_set, used_remote = merge_settings_docs(local_set, remote_set)
            if used_remote:
                self._apply_remote_settings(winner_set, True)
            else:
                if int(winner_set.get("updatedAt") or 0) <= 0:
                    winner_set["updatedAt"] = _now()
                self._write_section(uid, "settings", id_token, winner_set)

            summary = (
                f"{len(merged_lib['liked'])} bài thích • "
                f"{len(merged_lib['playlists'])} playlist • "
                f"{len(merged_hist['sessions'])} lịch sử"
            )
            now_ts = _now()
            with self._lock:
                if self._session is not None and self._session.get("uid") == uid:
                    self._session["lastSyncAt"] = now_ts
                    self._session["lastSyncSummary"] = summary
                    self._session["settingsUpdatedAt"] = int(winner_set.get("updatedAt") or now_ts)
                    self._save_session_unlocked()
            return {
                "ok": True,
                "summary": summary,
                "counts": {
                    "liked": len(merged_lib["liked"]),
                    "playlists": len(merged_lib["playlists"]),
                    "albums": len(merged_lib["savedAlbums"]),
                    "artists": len(merged_lib["savedArtists"]),
                    "homePicks": len(merged_lib.get("homePicks") or []),
                    "homeFeatured": len(merged_lib.get("homeFeatured") or []),
                    "recent": len(merged_hist["recent"]),
                    "sessions": len(merged_hist["sessions"]),
                },
                "settingsApplied": used_remote,
                "status": self.status(),
            }
        except Exception as exc:
            err_msg = str(exc)
            with self._lock:
                self._last_error = err_msg
            raise
        finally:
            with self._lock:
                self._syncing = False
            self._sync_lock.release()
