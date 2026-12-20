"""Import session cookies and playback queue from an existing Spotube 6.x installation."""
from __future__ import annotations

import hashlib
import json
import os
import re
import time
from pathlib import Path
from typing import Any

SPOTUBE_DATA_DIR = Path(os.environ.get("LOCALAPPDATA", "")) / "Spotube" / "Spotube"
LOCAL_SESSION_FILE = Path(__file__).resolve().parent.parent / "data" / "ytmusic_session.json"


def save_ytmusic_cookies(cookie_str: str) -> None:
    """Persist YouTube Music cookies locally so Spotube Vibe works independently of old Spotube."""
    LOCAL_SESSION_FILE.parent.mkdir(parents=True, exist_ok=True)
    LOCAL_SESSION_FILE.write_text(
        json.dumps({"cookies": cookie_str, "savedAt": int(time.time())}, ensure_ascii=False, indent=2),
        encoding="utf-8",
    )


def clear_ytmusic_cookies() -> None:
    """Sign out by recording an explicit signed-out marker so legacy Spotube doesn't auto-relogin."""
    try:
        LOCAL_SESSION_FILE.parent.mkdir(parents=True, exist_ok=True)
        LOCAL_SESSION_FILE.write_text(
            json.dumps({"signedOut": True, "savedAt": int(time.time())}, ensure_ascii=False, indent=2),
            encoding="utf-8",
        )
    except Exception:
        pass


def extract_ytmusic_cookies() -> str | None:
    """Read YouTube Music cookies from our own persisted session first, falling back to legacy Spotube."""
    if LOCAL_SESSION_FILE.exists():
        try:
            obj = json.loads(LOCAL_SESSION_FILE.read_text(encoding="utf-8"))
            if isinstance(obj, dict):
                if obj.get("signedOut"):
                    return None
                if obj.get("cookies"):
                    return str(obj["cookies"])
        except Exception:
            pass

    pb_path = SPOTUBE_DATA_DIR / "spotube_plugins.preferences_pb"
    if not pb_path.exists():
        return None
    try:
        raw = pb_path.read_bytes().decode("utf-8", errors="ignore")
        m = re.search(r'\{"cookies":"([^"]+)"', raw)
        if m and m.group(1):
            save_ytmusic_cookies(m.group(1))
            return m.group(1)
    except Exception:
        pass
    return None


def build_ytmusic_headers(cookie_str: str) -> dict[str, str]:
    """Build valid ytmusicapi browser-auth headers from raw YouTube Music cookies."""
    sapisid_m = re.search(r"(?:__Secure-3PAPISID|SAPISID)=([^;\s]+)", cookie_str)
    auth_header = ""
    if sapisid_m:
        ts = str(int(time.time()))
        sha1 = hashlib.sha1(
            f"{ts} {sapisid_m.group(1)} https://music.youtube.com".encode("utf-8")
        ).hexdigest()
        auth_header = f"SAPISIDHASH {ts}_{sha1}"

    headers = {
        "user-agent": (
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
            "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
        ),
        "accept": "*/*",
        "accept-language": "vi-VN,vi;q=0.9,en-US;q=0.8,en;q=0.7",
        "content-type": "application/json",
        "x-goog-authuser": "0",
        "x-origin": "https://music.youtube.com",
        "origin": "https://music.youtube.com",
        "cookie": cookie_str,
        "x-goog-visitor-id": "CgtzM1d3S2V3",
    }
    if auth_header:
        headers["authorization"] = auth_header
    return headers


def extract_spotube_queue() -> tuple[list[dict[str, Any]], int]:
    """Read Spotube 6.x saved queue and active index so user picks up right where they left off."""
    pb_path = SPOTUBE_DATA_DIR / "spotube_audio_player_queue.preferences_pb"
    if not pb_path.exists():
        return [], 0
    try:
        raw = pb_path.read_bytes().decode("utf-8", errors="ignore")
        start = raw.find('{"entries":')
        if start == -1:
            return [], 0
        # Decode balanced JSON object starting at `start`
        decoder = json.JSONDecoder()
        obj, _ = decoder.raw_decode(raw[start:])
        entries = obj.get("entries", [])
        active_idx = int(obj.get("activeIndex", 0) or 0)

        tracks: list[dict[str, Any]] = []
        for entry in entries:
            tr = entry.get("track") if isinstance(entry, dict) else None
            if not isinstance(tr, dict):
                continue
            vid = tr.get("id")
            if not vid:
                continue
            artists = [a.get("name", "") for a in (tr.get("artists") or []) if isinstance(a, dict) and a.get("name")]
            thumbs = tr.get("thumbnails") or []
            thumb_url = ""
            if thumbs:
                # Pick highest-res thumbnail and upgrade Google lh3/yt3 size
                best = sorted(thumbs, key=lambda t: int(t.get("width", 0) or 0), reverse=True)[0]
                thumb_url = upgrade_thumb_url(best.get("url", ""))
            dur_ms = int(tr.get("durationMs", 0) or 0)
            album_obj = tr.get("album")
            album_name = album_obj.get("name", "") if isinstance(album_obj, dict) else ""
            tracks.append(
                {
                    "id": vid,
                    "title": tr.get("title", "Unknown Track"),
                    "artist": ", ".join(artists) if artists else "Unknown Artist",
                    "album": album_name,
                    "duration": max(0, dur_ms // 1000),
                    "thumbnail": thumb_url,
                    "source": "ytm",
                }
            )
        if active_idx < 0 or active_idx >= len(tracks):
            active_idx = 0
        return tracks, active_idx
    except Exception:
        return [], 0


def upgrade_thumb_url(url: str, size: int = 544) -> str:
    """Upgrade YouTube/Google thumbnail URLs to sharp high-res artwork."""
    if not url:
        return ""
    if "googleusercontent.com" in url or "ggpht.com" in url:
        return re.sub(r"=w\d+-h\d+[^&]*", f"=w{size}-h{size}-l90-rj", url)
    return url
