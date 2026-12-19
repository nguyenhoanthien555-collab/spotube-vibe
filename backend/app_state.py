"""Persistent application state, local playlists, local tracks scanner, and Spotube 6.x auto-import."""
from __future__ import annotations

import base64
import json
import re
import threading
import time
import uuid
from pathlib import Path
from typing import Any

from mutagen import File as MutagenFile

from .spotube_sync import extract_spotube_queue

AUDIO_EXTS = {".mp3", ".flac", ".m4a", ".webm", ".opus", ".ogg", ".wav", ".aac"}
MAX_PROFILE_AVATAR_CHARS = 24_576
_PROFILE_AVATAR_RE = re.compile(r"^data:image/(?:jpeg|png|webp);base64,[A-Za-z0-9+/=]+$")


def validate_profile_avatar(value: Any, *, max_chars: int = MAX_PROFILE_AVATAR_CHARS) -> str:
    """Validate an empty string or compact JPEG/PNG/WebP data URI for profileAvatar."""
    if value is None:
        return ""
    raw = str(value).strip()
    if not raw:
        return ""
    if len(raw) > max_chars:
        raise ValueError(f"Ảnh đại diện vượt quá giới hạn dung lượng ({max_chars} ký tự).")
    if not _PROFILE_AVATAR_RE.fullmatch(raw):
        raise ValueError("Ảnh đại diện phải là data URI base64 định dạng JPEG, PNG hoặc WebP.")
    return raw


def sanitize_profile_avatar(value: Any, *, max_chars: int = MAX_PROFILE_AVATAR_CHARS) -> str:
    try:
        return validate_profile_avatar(value, max_chars=max_chars)
    except ValueError:
        return ""

DEFAULT_AUDIO_DSP: dict[str, Any] = {
    "crossfadeSec": 0,
    "normalize": False,
    "eqPreset": "flat",
    "eqBands": [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    "speed": 1.0,
    "preservePitch": True,
    "reverb": 0,
    "visualizer": "both",  # off | glow | bars | both
}

DEFAULT_DESKTOP_CFG: dict[str, Any] = {
    "closeToTray": False,
    "discordRpc": True,
    "discordClientId": "",
    "offlineMode": False,
}


def extract_local_cover(file_path: Path) -> tuple[bytes, str] | None:
    """Extract embedded cover art bytes + mime type from mp3/m4a/flac/ogg/opus using mutagen."""
    try:
        mf = MutagenFile(str(file_path))
        if mf is None:
            return None
        # MP4 / M4A (covr atom)
        tags = getattr(mf, "tags", None)
        if tags is not None:
            if "covr" in tags and tags["covr"]:
                cov = tags["covr"][0]
                raw = bytes(cov)
                fmt = getattr(cov, "imageformat", None)
                mime = "image/png" if fmt == 14 or raw[:4] == b"\x89PNG" else "image/jpeg"
                return raw, mime
            # ID3 (MP3 / APIC)
            for k in list(tags.keys()):
                if str(k).startswith("APIC"):
                    apic = tags[k]
                    if getattr(apic, "data", None):
                        return bytes(apic.data), (getattr(apic, "mime", None) or "image/jpeg")
            # Vorbis / Opus (METADATA_BLOCK_PICTURE)
            if "metadata_block_picture" in tags and tags["metadata_block_picture"]:
                from mutagen.flac import Picture

                pic_bytes = base64.b64decode(tags["metadata_block_picture"][0])
                pic = Picture(pic_bytes)
                if pic.data:
                    return bytes(pic.data), (pic.mime or "image/jpeg")
        # FLAC native pictures
        pics = getattr(mf, "pictures", None)
        if pics:
            p0 = pics[0]
            if getattr(p0, "data", None):
                return bytes(p0.data), (p0.mime or "image/jpeg")
    except Exception:
        pass
    return None


class AppState:
    def __init__(self, data_dir: Path) -> None:
        self.data_dir = data_dir
        self.data_dir.mkdir(parents=True, exist_ok=True)
        self.state_path = self.data_dir / "state.json"
        self._lock = threading.RLock()
        self.state = self._load()

    def _default_state(self) -> dict[str, Any]:
        queue, active_idx = extract_spotube_queue()
        music_dir = Path.home() / "Music"
        local_folders = [str(music_dir)] if music_dir.exists() else []
        return {
            "queue": queue,
            "currentIndex": active_idx,
            "volume": 0.85,
            "muted": False,
            "shuffle": False,
            "repeat": "off",  # off | all | one
            "endlessPlayback": True,
            "prefetchCount": 2,
            "theme": "obsidian",
            "themeCustom": {
                "blur": 6,
                "dim": 58,
                "customPath": "",
                "accent": "#38bdf8",
                "accent2": "#a78bfa",
                "bgTint": "#0b1120",
                "glow": "56, 189, 248",
            },
            "audioDsp": dict(DEFAULT_AUDIO_DSP),
            "desktop": dict(DEFAULT_DESKTOP_CFG),
            "lyricsBilingual": "off",  # off | vi | roman | en
            "tasteGenres": [],
            "tasteExplore": 35,
            "profileAvatar": "",
            "likedIds": [],
            "localFolders": local_folders,
            "localPlaylists": [],
            "recentTracks": [],
            "window": {"width": 1340, "height": 840},
        }

    def _load(self) -> dict[str, Any]:
        if self.state_path.exists():
            try:
                loaded = json.loads(self.state_path.read_text(encoding="utf-8"))
                base = self._default_state()
                base.update(loaded)
                # Deep-merge nested config dicts for full backward compatibility
                dsp = dict(DEFAULT_AUDIO_DSP)
                if isinstance(loaded.get("audioDsp"), dict):
                    dsp.update(loaded["audioDsp"])
                base["audioDsp"] = dsp
                desk = dict(DEFAULT_DESKTOP_CFG)
                if isinstance(loaded.get("desktop"), dict):
                    desk.update(loaded["desktop"])
                base["desktop"] = desk
                if not isinstance(base.get("localPlaylists"), list):
                    base["localPlaylists"] = []
                if not isinstance(base.get("recentTracks"), list):
                    base["recentTracks"] = []
                if not isinstance(base.get("tasteGenres"), list):
                    base["tasteGenres"] = []
                try:
                    base["tasteExplore"] = max(0, min(100, int(base.get("tasteExplore", 35))))
                except (TypeError, ValueError):
                    base["tasteExplore"] = 35
                base["profileAvatar"] = sanitize_profile_avatar(base.get("profileAvatar"))
                # If queue is still empty, try importing from Spotube once
                if not base.get("queue"):
                    q, idx = extract_spotube_queue()
                    if q:
                        base["queue"] = q
                        base["currentIndex"] = idx
                return base
            except Exception:
                pass
        st = self._default_state()
        self._save_unlocked(st)
        return st

    def _save_unlocked(self, st: dict[str, Any]) -> None:
        tmp = self.state_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(st, ensure_ascii=False, indent=2), encoding="utf-8")
        tmp.replace(self.state_path)

    def get(self) -> dict[str, Any]:
        with self._lock:
            return dict(self.state)

    def set_liked(self, track_id: str, liked: bool) -> None:
        with self._lock:
            ids = dict.fromkeys(self.state.get("likedIds") or [])
            if liked:
                ids[track_id] = None
            else:
                ids.pop(track_id, None)
            self.state["likedIds"] = list(ids)
            self._save_unlocked(self.state)

    def update(self, patch: dict[str, Any]) -> dict[str, Any]:
        with self._lock:
            allowed = {
                "queue",
                "currentIndex",
                "volume",
                "muted",
                "shuffle",
                "repeat",
                "endlessPlayback",
                "prefetchCount",
                "theme",
                "themeCustom",
                "audioDsp",
                "desktop",
                "lyricsBilingual",
                "tasteGenres",
                "tasteExplore",
                "profileAvatar",
                "likedIds",
                "localFolders",
                "localPlaylists",
                "recentTracks",
                "window",
            }
            for k, v in patch.items():
                if k in allowed:
                    if k == "audioDsp" and isinstance(v, dict):
                        cur = dict(self.state.get("audioDsp") or DEFAULT_AUDIO_DSP)
                        cur.update(v)
                        self.state[k] = cur
                    elif k == "desktop" and isinstance(v, dict):
                        cur = dict(self.state.get("desktop") or DEFAULT_DESKTOP_CFG)
                        cur.update(v)
                        self.state[k] = cur
                    elif k == "tasteGenres" and isinstance(v, list):
                        self.state[k] = list(dict.fromkeys(str(g).strip() for g in v if str(g).strip()))[:9]
                    elif k == "tasteExplore":
                        try:
                            self.state[k] = max(0, min(100, int(v)))
                        except (TypeError, ValueError):
                            self.state[k] = 35
                    elif k == "profileAvatar":
                        self.state[k] = validate_profile_avatar(v)
                    else:
                        self.state[k] = v
            self._save_unlocked(self.state)
            return dict(self.state)

    # --- Local Playlists CRUD ---
    def list_local_playlists(self) -> list[dict[str, Any]]:
        with self._lock:
            pls = self.state.get("localPlaylists") or []
            out = []
            for p in pls:
                tracks = p.get("tracks") or []
                thumb = p.get("thumbnail") or (tracks[0].get("thumbnail", "") if tracks else "")
                out.append(
                    {
                        "kind": "playlist",
                        "id": p["id"],
                        "title": p.get("title", "Playlist"),
                        "description": p.get("description", ""),
                        "subtitle": f"Local • {len(tracks)} bài hát",
                        "thumbnail": thumb,
                        "isLocal": True,
                        "trackCount": len(tracks),
                    }
                )
            return out

    def get_local_playlist(self, playlist_id: str) -> dict[str, Any] | None:
        with self._lock:
            for p in self.state.get("localPlaylists") or []:
                if p.get("id") == playlist_id:
                    tracks = list(p.get("tracks") or [])
                    thumb = p.get("thumbnail") or (tracks[0].get("thumbnail", "") if tracks else "")
                    desc = p.get("description") or ""
                    sub = " • ".join(filter(None, ["Playlist cục bộ", desc, f"{len(tracks)} bài hát"]))
                    return {
                        "id": p["id"],
                        "title": p.get("title", "Playlist"),
                        "description": desc,
                        "subtitle": sub,
                        "thumbnail": thumb,
                        "tracks": tracks,
                        "isLocal": True,
                        "editable": True,
                    }
            return None

    def create_local_playlist(self, title: str, description: str = "", *, request_id: str | None = None) -> dict[str, Any]:
        with self._lock:
            pls = list(self.state.get("localPlaylists") or [])
            playlist_id = f"localpl_{request_id or uuid.uuid4().hex[:10]}"
            if request_id:
                for playlist in pls:
                    if playlist["id"] == playlist_id:
                        return playlist
            pl = {
                "id": playlist_id,
                "title": title.strip() or "Playlist mới",
                "description": description.strip(),
                "createdAt": int(time.time()),
                "tracks": [],
            }
            pls.insert(0, pl)
            self.state["localPlaylists"] = pls
            self._save_unlocked(self.state)
            return pl

    def edit_local_playlist(self, playlist_id: str, title: str | None = None, description: str | None = None) -> dict[str, Any] | None:
        with self._lock:
            pls = list(self.state.get("localPlaylists") or [])
            for p in pls:
                if p.get("id") == playlist_id:
                    if title is not None and title.strip():
                        p["title"] = title.strip()
                    if description is not None:
                        p["description"] = description.strip()
                    self.state["localPlaylists"] = pls
                    self._save_unlocked(self.state)
                    return dict(p)
            return None

    def delete_local_playlist(self, playlist_id: str) -> bool:
        with self._lock:
            pls = list(self.state.get("localPlaylists") or [])
            new_pls = [p for p in pls if p.get("id") != playlist_id]
            if len(new_pls) == len(pls):
                return False
            self.state["localPlaylists"] = new_pls
            self._save_unlocked(self.state)
            return True

    def add_track_to_local_playlist(self, playlist_id: str, track: dict[str, Any]) -> bool:
        with self._lock:
            pls = list(self.state.get("localPlaylists") or [])
            for p in pls:
                if p.get("id") == playlist_id:
                    tracks = list(p.get("tracks") or [])
                    tid = track.get("id")
                    if tid and any(t.get("id") == tid for t in tracks):
                        return True
                    clean = {
                        "id": str(track.get("id") or ""),
                        "title": str(track.get("title") or "Unknown"),
                        "artist": str(track.get("artist") or "Unknown"),
                        "album": str(track.get("album") or ""),
                        "duration": int(track.get("duration") or 0),
                        "thumbnail": str(track.get("thumbnail") or ""),
                        "source": str(track.get("source") or "ytm"),
                    }
                    if track.get("path"):
                        clean["path"] = str(track["path"])
                    tracks.append(clean)
                    p["tracks"] = tracks
                    self.state["localPlaylists"] = pls
                    self._save_unlocked(self.state)
                    return True
            return False

    def remove_track_from_local_playlist(self, playlist_id: str, track_id: str) -> bool:
        with self._lock:
            pls = list(self.state.get("localPlaylists") or [])
            for p in pls:
                if p.get("id") == playlist_id:
                    tracks = list(p.get("tracks") or [])
                    new_tracks = [t for t in tracks if t.get("id") != track_id]
                    if len(new_tracks) == len(tracks):
                        return False
                    p["tracks"] = new_tracks
                    self.state["localPlaylists"] = pls
                    self._save_unlocked(self.state)
                    return True
            return False

    def import_spotube_queue(self) -> dict[str, Any]:
        q, idx = extract_spotube_queue()
        if q:
            return self.update({"queue": q, "currentIndex": idx})
        return self.get()

    def scan_local_tracks(self) -> list[dict[str, Any]]:
        from urllib.parse import quote

        folders = self.state.get("localFolders") or []
        tracks: list[dict[str, Any]] = []
        seen: set[str] = set()
        for folder in folders:
            root = Path(folder)
            if not root.exists():
                continue
            for p in root.rglob("*"):
                if not p.is_file() or p.suffix.lower() not in AUDIO_EXTS:
                    continue
                key = str(p.resolve())
                if key in seen:
                    continue
                seen.add(key)
                title = p.stem
                artist = "Local File"
                album = p.parent.name
                duration = 0
                has_cover = False
                try:
                    mf = MutagenFile(str(p), easy=True)
                    if mf is not None:
                        if mf.info and hasattr(mf.info, "length"):
                            duration = int(mf.info.length)
                        if "title" in mf and mf["title"]:
                            title = str(mf["title"][0])
                        if "artist" in mf and mf["artist"]:
                            artist = str(mf["artist"][0])
                        if "album" in mf and mf["album"]:
                            album = str(mf["album"][0])
                    has_cover = extract_local_cover(p) is not None
                except Exception:
                    pass
                tracks.append(
                    {
                        "id": f"local::{key}",
                        "title": title,
                        "artist": artist,
                        "album": album,
                        "duration": duration,
                        "thumbnail": f"/api/local-cover?path={quote(key)}" if has_cover else "",
                        "source": "local",
                        "path": key,
                    }
                )
        tracks.sort(key=lambda t: t["title"].lower())
        return tracks
