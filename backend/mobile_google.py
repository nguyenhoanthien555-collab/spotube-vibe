"""Google OAuth and personal YouTube library for Sora Mobile."""

from __future__ import annotations

import base64
import hashlib
import hmac
import os
import re
import secrets
import sqlite3
import threading
import time
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import urlencode, urlsplit

import requests
from fastapi import APIRouter, Header, HTTPException, Query
from fastapi.responses import HTMLResponse
from pydantic import BaseModel, Field

router = APIRouter(prefix="/api/mobile/google")
_AUTH_URL = "https://accounts.google.com/o/oauth2/v2/auth"
_TOKEN_URL = "https://oauth2.googleapis.com/token"
_YOUTUBE_URL = "https://www.googleapis.com/youtube/v3/"
_SCOPE = "https://www.googleapis.com/auth/youtube.readonly"
_FLOW_LIFETIME = 600
_VIDEO_ID = re.compile(r"[A-Za-z0-9_-]{11}\Z")
_PLAYLIST_ID = re.compile(r"[A-Za-z0-9_-]{1,160}\Z")
_ID = re.compile(r"[A-Za-z0-9_-]{43}\Z")
_NO_STORE = {"Cache-Control": "no-store", "Referrer-Policy": "no-referrer"}


@dataclass(frozen=True)
class Config:
    client_id: str
    client_secret: str
    redirect: str


def _config() -> Config | None:
    client_id = os.getenv("SORA_GOOGLE_CLIENT_ID", "").strip()
    client_secret = os.getenv("SORA_GOOGLE_CLIENT_SECRET", "").strip()
    redirect = os.getenv("SORA_GOOGLE_REDIRECT_URI", "").strip()
    try:
        parts = urlsplit(redirect)
        port = parts.port
    except ValueError:
        return None
    if (
        client_id.endswith(".apps.googleusercontent.com")
        and client_secret
        and parts.scheme == "https"
        and parts.hostname
        and port in (None, 443)
        and not (parts.query or parts.fragment or parts.username or parts.password)
        and parts.path.endswith("/api/mobile/google/callback")
    ):
        return Config(client_id, client_secret, redirect)
    return None


def _require_config() -> Config:
    config = _config()
    if config is None:
        raise HTTPException(503, "Máy chủ Sora chưa cấu hình đăng nhập Google")
    return config


@dataclass
class Flow:
    state: str
    verifier: str
    expires: float
    confirmed: str = ""
    tokens: dict | None = None


_flows: dict[str, Flow] = {}
_flows_lock = threading.Lock()
_token_lock = threading.Lock()
_store = Path(__file__).resolve().parent.parent / "data" / "mobile_google.sqlite3"


def _prune_flows() -> None:
    now = time.monotonic()
    for key in [key for key, value in _flows.items() if value.expires <= now]:
        del _flows[key]


class Claim(BaseModel):
    flow: str = Field(min_length=43, max_length=43)
    confirmation: str = Field(min_length=12, max_length=12)


def _reply(html: str, status: int = 200) -> HTMLResponse:
    return HTMLResponse(
        '<!doctype html><html lang="vi"><meta charset="utf-8">'
        '<meta name="viewport" content="width=device-width, initial-scale=1">'
        '<title>Sora · Google</title>'
        '<main style="max-width:34rem;margin:12vh auto;padding:1rem;font:1.15rem system-ui">'
        + html
        + "</main></html>",
        status_code=status,
        headers={
            **_NO_STORE,
            "Content-Security-Policy": "default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'",
            "X-Content-Type-Options": "nosniff",
        },
    )


@router.get("/status")
def oauth_status() -> dict:
    return {"available": _config() is not None}


@router.post("/start")
def start_google() -> dict:
    config = _require_config()
    key = secrets.token_urlsafe(32)
    flow = Flow(secrets.token_urlsafe(32), secrets.token_urlsafe(48), time.monotonic() + _FLOW_LIFETIME)
    challenge = base64.urlsafe_b64encode(hashlib.sha256(flow.verifier.encode()).digest()).decode().rstrip("=")
    with _flows_lock:
        _prune_flows()
        if len(_flows) >= 128:
            raise HTTPException(429, "Máy chủ đang xử lý nhiều lượt đăng nhập")
        _flows[key] = flow
    query = urlencode({
        "client_id": config.client_id, "redirect_uri": config.redirect,
        "response_type": "code", "scope": _SCOPE, "state": flow.state,
        "code_challenge": challenge, "code_challenge_method": "S256",
        "access_type": "offline", "prompt": "consent select_account",
    })
    return {"flow": key, "authorizationUrl": f"{_AUTH_URL}?{query}"}


def _post_token(config: Config, form: dict) -> dict:
    response = requests.post(
        _TOKEN_URL,
        data={**form, "client_id": config.client_id, "client_secret": config.client_secret},
        timeout=(5, 10),
        allow_redirects=False,
    )
    response.raise_for_status()
    payload = response.json()
    if not isinstance(payload.get("access_token"), str) or not payload["access_token"]:
        raise ValueError("Google did not return an access token")
    payload["expires_at"] = int(time.time()) + int(payload["expires_in"])
    return payload


def _youtube(access_token: str, resource: str, params: dict) -> dict:
    response = requests.get(
        _YOUTUBE_URL + resource,
        headers={"Authorization": f"Bearer {access_token}"},
        params=params,
        timeout=(5, 10),
        allow_redirects=False,
    )
    response.raise_for_status()
    return response.json()


@router.get("/callback", response_class=HTMLResponse)
def google_callback(
    state: str = Query("", max_length=43),
    code: str = Query("", max_length=2048),
    error: str = Query("", max_length=128),
) -> HTMLResponse:
    config = _require_config()
    if not _ID.fullmatch(state):
        return _reply("<h1>Lượt đăng nhập không hợp lệ</h1><p>Quay lại Sora và thử lại.</p>", 400)
    with _flows_lock:
        _prune_flows()
        flow = next((flow for flow in _flows.values() if flow.state and hmac.compare_digest(flow.state, state)), None)
        if flow is None:
            return _reply("<h1>Lượt đăng nhập đã hết hạn</h1><p>Quay lại Sora và thử lại.</p>", 400)
        flow.state = ""
    if error or not code:
        return _reply("<h1>Đã hủy đăng nhập</h1><p>Quay lại Sora để thử lại.</p>", 400)
    try:
        tokens = _post_token(config, {
            "grant_type": "authorization_code", "code": code, "redirect_uri": config.redirect,
            "code_verifier": flow.verifier,
        })
        if _SCOPE not in tokens.get("scope", "").split() or not tokens.get("refresh_token"):
            return _reply("<h1>Chưa cấp quyền thư viện YouTube</h1><p>Quay lại Sora và thử lại.</p>", 403)
        channels = _youtube(tokens["access_token"], "channels", {"part": "snippet", "mine": "true"})
        items = channels.get("items") or []
        if not items:
            return _reply("<h1>Tài khoản chưa có kênh YouTube</h1><p>Chọn tài khoản khác trong Sora.</p>", 403)
        tokens["name"] = str(items[0]["snippet"]["title"])[:160]
    except (requests.RequestException, ValueError, KeyError, TypeError):
        return _reply("<h1>Không hoàn tất được đăng nhập</h1><p>Quay lại Sora và thử lại.</p>", 502)
    confirmation = secrets.token_hex(6).upper()
    with _flows_lock:
        if flow.expires <= time.monotonic():
            return _reply("<h1>Lượt đăng nhập đã hết hạn</h1><p>Quay lại Sora và thử lại.</p>", 400)
        flow.confirmed = confirmation
        flow.tokens = tokens
    return _reply(
        "<h1>Google đã cấp quyền</h1>"
        f'<p><a href="app.soravibe.mobile://google/return?confirmation={confirmation}">Quay lại Sora</a></p>'
        "<p>Nếu trình duyệt chưa mở Sora, quay lại app rồi nhập mã sau.</p>"
        f"<p><strong style=\"font-size:1.65rem;letter-spacing:.12em\">{confirmation}</strong></p>"
    )


@contextmanager
def _connection():
    _store.parent.mkdir(parents=True, exist_ok=True)
    try:
        fd = os.open(_store, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    except FileExistsError:
        pass
    else:
        os.close(fd)
    conn = sqlite3.connect(_store)
    try:
        with conn:
            conn.execute(
                "CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, name TEXT NOT NULL, "
                "access TEXT NOT NULL, refresh TEXT NOT NULL, expires INTEGER NOT NULL)"
            )
            yield conn
    finally:
        conn.close()


def _session_id(authorization: str) -> str:
    scheme, _, token = authorization.partition(" ")
    if scheme.lower() != "bearer" or not _ID.fullmatch(token):
        raise HTTPException(401, "Đăng nhập Google để mở thư viện")
    return hashlib.sha256(token.encode()).hexdigest()


@router.post("/claim")
def claim_google(body: Claim) -> dict:
    _require_config()
    if not _ID.fullmatch(body.flow) or not re.fullmatch(r"[0-9a-fA-F]{12}", body.confirmation):
        raise HTTPException(400, "Mã xác nhận không hợp lệ")
    with _flows_lock:
        _prune_flows()
        flow = _flows.get(body.flow)
        if flow is None:
            raise HTTPException(400, "Lượt đăng nhập đã hết hạn")
        if flow.tokens is None or not hmac.compare_digest(flow.confirmed, body.confirmation.upper()):
            raise HTTPException(400, "Mã xác nhận không khớp")
        tokens = flow.tokens
        session = secrets.token_urlsafe(32)
        with _connection() as conn:
            conn.execute("INSERT INTO sessions VALUES (?, ?, ?, ?, ?)", (
                _session_id(f"Bearer {session}"), tokens["name"], tokens["access_token"],
                tokens["refresh_token"], tokens["expires_at"],
            ))
        del _flows[body.flow]
    return {"session": session, "name": tokens["name"]}


def _credentials(config: Config, session_id: str) -> tuple[str, str]:
    with _token_lock, _connection() as conn:
        row = conn.execute("SELECT name, access, refresh, expires FROM sessions WHERE id = ?", (session_id,)).fetchone()
        if row is None:
            raise HTTPException(401, "Phiên Google đã kết thúc")
        name, access, refresh, expires = row
        if expires <= time.time() + 60:
            try:
                tokens = _post_token(config, {"grant_type": "refresh_token", "refresh_token": refresh})
            except requests.HTTPError as exc:
                if exc.response is not None and exc.response.status_code in (400, 401):
                    conn.execute("DELETE FROM sessions WHERE id = ?", (session_id,))
                    conn.commit()
                    raise HTTPException(401, "Google yêu cầu đăng nhập lại") from None
                raise HTTPException(502, "Không kết nối được với Google") from None
            except (requests.RequestException, TypeError, ValueError, KeyError):
                raise HTTPException(502, "Không kết nối được với Google") from None
            access = tokens["access_token"]
            conn.execute("UPDATE sessions SET access = ?, refresh = ?, expires = ? WHERE id = ?", (
                access, tokens.get("refresh_token") or refresh, tokens["expires_at"], session_id,
            ))
    return name, access


@router.get("/account")
def mobile_google_account(authorization: str = Header(default="", max_length=64)) -> dict:
    name, _ = _credentials(_require_config(), _session_id(authorization))
    return {"name": name}


@router.post("/logout")
def logout_mobile_google(authorization: str = Header(default="", max_length=64)) -> dict:
    session_id = _session_id(authorization)
    with _token_lock, _connection() as conn:
        conn.execute("DELETE FROM sessions WHERE id = ?", (session_id,))
    return {"ok": True}


def _thumbnail(snippet: dict) -> str:
    thumbs = snippet.get("thumbnails") or {}
    return next((thumbs[key]["url"] for key in ("high", "medium", "default") if thumbs.get(key, {}).get("url")), "")


def _music_tracks(items: list[dict]) -> list[dict]:
    tracks = []
    for item in items:
        snippet = item.get("snippet") or {}
        if snippet.get("categoryId") != "10" or not _VIDEO_ID.fullmatch(item.get("id", "")):
            continue
        tracks.append({
            "id": item["id"], "title": snippet.get("title", ""), "artist": snippet.get("channelTitle", ""),
            "thumbnail": _thumbnail(snippet), "source": "youtube-web",
        })
    return tracks


def _get_library_page(access: str, resource: str, params: dict, limit: int) -> list[dict]:
    items = []
    while len(items) < limit:
        data = _youtube(access, resource, {"maxResults": min(50, limit - len(items)), **params})
        items.extend(data.get("items") or [])
        token = data.get("nextPageToken")
        if not token or token == params.get("pageToken") or not data.get("items"):
            break
        params = {**params, "pageToken": token}
    return items[:limit]


@router.get("/library/{kind}")
def mobile_google_library(
    kind: str,
    playlist_id: str = Query("", max_length=160),
    authorization: str = Header(default="", max_length=64),
) -> dict:
    if kind not in ("playlists", "liked", "playlist") or (kind == "playlist" and not _PLAYLIST_ID.fullmatch(playlist_id)):
        raise HTTPException(400, "Mục thư viện Google không hợp lệ")
    _, access = _credentials(_require_config(), _session_id(authorization))
    try:
        if kind == "playlists":
            items = _get_library_page(access, "playlists", {"part": "snippet", "mine": "true"}, 100)
            return {"authenticated": True, "items": [{
                "id": item["id"], "title": item["snippet"]["title"], "thumbnail": _thumbnail(item["snippet"]),
            } for item in items]}
        if kind == "liked":
            videos = _get_library_page(access, "videos", {"part": "snippet", "myRating": "like"}, 120)
            return {"title": "Liked Songs", "tracks": _music_tracks(videos)}
        playlist = _youtube(access, "playlists", {"part": "snippet", "id": playlist_id}).get("items") or []
        if not playlist:
            raise HTTPException(404, "Không tìm thấy playlist")
        items = _get_library_page(access, "playlistItems", {"part": "contentDetails", "playlistId": playlist_id}, 120)
        ids = [item["contentDetails"]["videoId"] for item in items]
        tracks = {}
        for start in range(0, len(ids), 50):
            chunk = _youtube(access, "videos", {"part": "snippet", "id": ",".join(ids[start:start + 50])})
            tracks.update({track["id"]: track for track in _music_tracks(chunk.get("items") or [])})
        return {"title": playlist[0]["snippet"]["title"], "tracks": [tracks[id] for id in ids if id in tracks]}
    except requests.HTTPError as exc:
        if exc.response is not None and exc.response.status_code == 401:
            raise HTTPException(401, "Google yêu cầu đăng nhập lại") from None
        raise HTTPException(502, "YouTube chưa trả được thư viện") from None
    except (requests.RequestException, KeyError, TypeError, ValueError):
        raise HTTPException(502, "YouTube chưa trả được thư viện") from None
