"""FastAPI backend for Sora standalone desktop app."""
from __future__ import annotations

import json
import mimetypes
import os
import re
import time
from pathlib import Path
from typing import Any, Literal

import requests
from fastapi import Body, FastAPI, HTTPException, Query, Request
from fastapi.middleware.cors import CORSMiddleware
from fastapi.responses import FileResponse, HTMLResponse, JSONResponse, Response, StreamingResponse
from fastapi.staticfiles import StaticFiles
from pydantic import BaseModel, ConfigDict, Field

from .app_state import AUDIO_EXTS, AppState, extract_local_cover
from .audio_engine import MIME_MAP, AudioEngine
from .discord_rpc import DiscordRPCService
from .lyrics_service import LyricsService
from .mobile_bridge import PLAYLIST_EDITOR_SCOPE, RATING_ACCESS_SCOPE, RATING_EDITOR_SCOPE
from .mobile_google import router as mobile_google_router
from .mood_flow import MoodFlowService, list_genre_options, list_mood_presets
from .sora_cloud import SoraCloudService
from .sora_jam import SoraJamService
from .spotube_sync import clear_ytmusic_cookies, save_ytmusic_cookies
from .stats_service import StatsService
from .updater import apply_update, check_for_updates, get_local_info
from .ytm_service import YTMService

ROOT_DIR = Path(__file__).resolve().parent.parent
FRONTEND_DIR = ROOT_DIR / "frontend"
ASSETS_DIR = ROOT_DIR / "assets"
DATA_DIR = ROOT_DIR / "data"
WALLPAPER_CACHE_DIR = DATA_DIR / "theme_wallpapers"
CACHE_DIR = DATA_DIR / "music_cache"
DOWNLOADS_DIR = Path.home() / "Music" / "Sora"

app = FastAPI(title="Sora Backend")
app.include_router(mobile_google_router)
app.add_middleware(
    CORSMiddleware,
    allow_origin_regex=r"^https?://(127\.0\.0\.1|localhost)(:\d+)?$",
    allow_methods=["GET", "POST", "PUT", "DELETE", "OPTIONS"],
    allow_headers=["Content-Type", "Authorization", "Range", "X-Requested-With"],
)


def _is_path_in_allowed_roots(p: Path, extra_roots: list[Path] | None = None) -> bool:
    try:
        resolved = p.resolve()
    except OSError:
        return False
    roots: list[Path] = [DOWNLOADS_DIR, CACHE_DIR, WALLPAPER_CACHE_DIR]
    for folder in (state_store.get().get("localFolders") or []):
        if folder:
            roots.append(Path(str(folder)))
    if extra_roots:
        roots.extend(extra_roots)
    for root in roots:
        try:
            if resolved.is_relative_to(root.resolve()):
                return True
        except OSError:
            continue
    return False


class _CacheControlMiddleware:
    """Pure ASGI middleware to set Cache-Control without BaseHTTPMiddleware streaming overhead."""

    def __init__(self, asgi_app: Any) -> None:
        self.app = asgi_app

    async def __call__(self, scope: dict[str, Any], receive: Any, send: Any) -> None:
        if scope["type"] != "http":
            await self.app(scope, receive, send)
            return
        path = scope.get("path") or ""
        if path.startswith("/static/"):
            cache_val = b"no-cache, must-revalidate"
        elif path.startswith("/api/mobile/google/") or path.startswith("/api/cloud/") or path.startswith("/api/jam/"):
            cache_val = b"no-store"
        else:
            await self.app(scope, receive, send)
            return

        async def _send_wrapper(message: dict[str, Any]) -> None:
            if message["type"] == "http.response.start":
                headers = [
                    (k, v)
                    for (k, v) in message.get("headers", [])
                    if k.lower() != b"cache-control"
                ]
                headers.append((b"cache-control", cache_val))
                message["headers"] = headers
            await send(message)

        await self.app(scope, receive, _send_wrapper)


app.add_middleware(_CacheControlMiddleware)


state_store = AppState(DATA_DIR)
ytm_service = YTMService()
ytm_service.prewarm_async()
audio_engine = AudioEngine(CACHE_DIR, DOWNLOADS_DIR)
lyrics_service = LyricsService(data_dir=DATA_DIR, ytm_service=ytm_service)
stats_service = StatsService(DATA_DIR)
_desk_boot = (state_store.get().get("desktop") or {})
discord_rpc = DiscordRPCService(
    enabled=bool(_desk_boot.get("discordRpc", True)),
    client_id=str(_desk_boot.get("discordClientId") or ""),
)
sora_cloud = SoraCloudService(
    DATA_DIR,
    state_store=state_store,
    stats_service=stats_service,
    ytm_service=ytm_service,
)
sora_jam = SoraJamService(DATA_DIR, sora_cloud=sora_cloud, state_store=state_store)
mood_flow = MoodFlowService(
    state_store=state_store,
    stats_service=stats_service,
    ytm_service=ytm_service,
    sora_cloud=sora_cloud,
)
if sora_cloud.status().get("signedIn"):
    sora_cloud.schedule_sync(delay_sec=3.0)
# Seed offline cache metadata index from persisted queue & recent tracks
try:
    _st_boot = state_store.get()
    audio_engine.register_track_meta((_st_boot.get("queue") or []) + (_st_boot.get("recentTracks") or []))
except Exception:
    pass


class PrefetchBody(BaseModel):
    ids: list[str]


class PrewarmBody(BaseModel):
    ids: list[str]
    mode: str = "resolve"


class DownloadBody(BaseModel):
    id: str
    title: str
    artist: str
    album: str = ""
    thumbnail: str = ""


class BatchDownloadBody(BaseModel):
    name: str
    tracks: list[dict[str, Any]]


class RateBody(BaseModel):
    id: str
    liked: bool


class MobileRateBody(RateBody):
    model_config = ConfigDict(extra="forbid")

    id: str = Field(pattern=r"^[A-Za-z0-9_-]{11}$")


class LyricsTranslateBody(BaseModel):
    trackId: str = ""
    lines: list[str]
    mode: str = "vi"  # vi | en | roman


class PlaylistCreateBody(BaseModel):
    title: str
    description: str = ""
    syncYtm: bool = False
    privacy: str = "PRIVATE"


class PlaylistEditBody(BaseModel):
    title: str | None = None
    description: str | None = None


class PlaylistTrackBody(BaseModel):
    track: dict[str, Any]


class PlaylistRemoveTrackBody(BaseModel):
    trackId: str
    setVideoId: str = ""


class MobilePlaylistTrack(BaseModel):
    model_config = ConfigDict(extra="forbid")

    id: str = Field(pattern=r"^[A-Za-z0-9_-]{11}$")
    title: str = Field(min_length=1, max_length=300)
    artist: str = Field(default="", max_length=300)
    album: str = Field(default="", max_length=300)
    duration: int = Field(default=0, ge=0, le=86400)
    thumbnail: str = Field(default="", max_length=1200)


class MobilePlaylistChange(BaseModel):
    model_config = ConfigDict(extra="forbid")

    action: Literal["create", "rename", "add", "remove", "delete"]
    playlist_id: str | None = Field(default=None, pattern=r"^localpl_[A-Za-z0-9_-]{1,150}$")
    request_id: str | None = Field(default=None, pattern=r"^[a-f0-9]{32}$")
    title: str = Field(default="", max_length=120)
    track: MobilePlaylistTrack | None = None
    track_id: str = Field(default="", pattern=r"^[A-Za-z0-9_-]{11}$")


class StatsRecordBody(BaseModel):
    track: dict[str, Any]
    listenedSec: float = 0.0
    completed: bool = False


class DiscordPresenceBody(BaseModel):
    title: str = ""
    artist: str = ""
    album: str = ""
    thumbnail: str = ""
    trackId: str = ""
    duration: float = 0.0
    position: float = 0.0
    playing: bool = False


class DiscordConfigBody(BaseModel):
    enabled: bool | None = None
    clientId: str | None = None


class CacheMetaBody(BaseModel):
    tracks: list[dict[str, Any]]


@app.get("/api/health")
def health() -> dict[str, Any]:
    return {
        "ok": True,
        "version": get_local_info().get("version", "1.3.0"),
        "authenticated": ytm_service.is_authenticated,
        "cache": audio_engine.cache_stats(),
    }


@app.get("/api/update/check")
def api_update_check() -> dict[str, Any]:
    return check_for_updates()


@app.post("/api/update/apply")
def api_update_apply() -> dict[str, Any]:
    global ytm_service, lyrics_service
    res = apply_update()
    if res.get("ok") and res.get("restarting"):
        # Give HTTP response ~0.6s to reach WebView before exiting so Spotube_Setup.exe swaps files cleanly
        def _delayed_exit() -> None:
            import time as _t

            _t.sleep(0.6)
            os._exit(0)

        import threading as _th

        _th.Thread(target=_delayed_exit, daemon=True).start()
        return res
    if res.get("ok"):
        # Hot-reload stateless service modules in-place so updates take effect with ZERO restart/interruption
        try:
            import importlib
            from . import lyrics_service as _ls_mod, updater as _up_mod, ytm_service as _ytm_mod

            importlib.reload(_up_mod)
            importlib.reload(_ytm_mod)
            importlib.reload(_ls_mod)
            old_auth = ytm_service._ytm_auth
            old_pub = ytm_service._ytm_public
            old_cache = ytm_service._cache
            new_ytm = _ytm_mod.YTMService()
            if old_auth is not None:
                new_ytm._ytm_auth = old_auth
                new_ytm._authenticated = True
            new_ytm._ytm_public = old_pub
            new_ytm._cache.update(old_cache)
            old_ls = lyrics_service
            ytm_service = new_ytm
            sora_cloud.ytm_service = new_ytm
            mood_flow.ytm_service = new_ytm
            lyrics_service = _ls_mod.LyricsService(data_dir=DATA_DIR, ytm_service=ytm_service)
            try:
                if getattr(old_ls, "_disk_save_timer", None):
                    old_ls._disk_save_timer.cancel()
                old_ls._resolve_pool.shutdown(wait=False)
                old_ls._prefetch_pool.shutdown(wait=False)
            except Exception:
                pass
            if any(
                f in ("backend/server.py", "backend/sora_jam.py", "backend/sora_cloud.py", "backend/audio_engine.py")
                for f in (res.get("updatedFiles") or [])
            ):
                res["needsRestart"] = True
        except Exception:
            pass
    return res


@app.get("/api/state")
def get_state() -> dict[str, Any]:
    st = state_store.get()
    st["authenticated"] = ytm_service.is_authenticated
    st["cache"] = audio_engine.cache_stats()
    return st


@app.post("/api/state")
def update_state(body: dict[str, Any] = Body(...)) -> dict[str, Any]:
    try:
        res = state_store.update(body)
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None
    if isinstance(body, dict):
        if isinstance(body.get("desktop"), dict):
            d = body["desktop"]
            if "discordRpc" in d or "discordClientId" in d:
                discord_rpc.configure(
                    enabled=d.get("discordRpc"),
                    client_id=d.get("discordClientId"),
                )
        tracks_to_idx: list[dict[str, Any]] = []
        if isinstance(body.get("queue"), list):
            tracks_to_idx.extend(body["queue"][:60])
        if isinstance(body.get("recentTracks"), list):
            tracks_to_idx.extend(body["recentTracks"][:30])
        if tracks_to_idx:
            audio_engine.register_track_meta(tracks_to_idx)
        _sync_keys = {
            "theme",
            "audioDsp",
            "lyricsBilingual",
            "endlessPlayback",
            "tasteGenres",
            "tasteExplore",
            "profileAvatar",
            "themeCustom",
        }
        if any(k in body for k in _sync_keys):
            sora_cloud.note_settings_changed()
        elif "likedIds" in body or "localPlaylists" in body or "recentTracks" in body:
            sora_cloud.schedule_sync(delay_sec=3.0)
        if "profileAvatar" in body and sora_jam.status().get("inRoom"):
            try:
                sora_jam.sync_my_profile(profile_avatar=res.get("profileAvatar", ""))
            except Exception:
                pass
    return res


@app.post("/api/sync-spotube")
def sync_spotube() -> dict[str, Any]:
    auth_ok = ytm_service.refresh_auth()
    st = state_store.import_spotube_queue()
    return {"ok": True, "authenticated": auth_ok, "queueCount": len(st.get("queue", [])), "state": st}


class CookieBody(BaseModel):
    cookies: str


@app.post("/api/auth/cookies")
def set_auth_cookies(body: CookieBody) -> dict[str, Any]:
    if not body.cookies.strip():
        raise HTTPException(status_code=400, detail="Cookies empty")
    save_ytmusic_cookies(body.cookies.strip())
    auth_ok = ytm_service.refresh_auth()
    return {"ok": True, "authenticated": auth_ok}


@app.post("/api/auth/logout")
def api_auth_logout() -> dict[str, Any]:
    clear_ytmusic_cookies()
    ytm_service.refresh_auth()
    return {"ok": True, "authenticated": ytm_service.is_authenticated}


@app.get("/api/auth/status")
def api_auth_status() -> dict[str, Any]:
    return {"authenticated": ytm_service.is_authenticated}


@app.get("/api/home")
def api_home(refresh: int = Query(0)) -> dict[str, Any]:
    authed = ytm_service.is_authenticated
    if refresh and authed and sora_cloud.status().get("signedIn"):
        sora_cloud.schedule_sync(delay_sec=4.0)
    try:
        sections = list(ytm_service.get_home(limit=12, force_refresh=bool(refresh)) or [])
    except Exception as exc:
        if not authed:
            overlay = sora_cloud.get_synced_library_overlay()
            fallback_secs: list[dict[str, Any]] = []
            if overlay.get("homePicks"):
                fallback_secs.append({"title": "Dành riêng cho bạn • Sora Cloud", "items": overlay["homePicks"]})
            if overlay.get("homeFeatured"):
                fallback_secs.append({
                    "title": "Tuyển tập từ YouTube của bạn",
                    "items": [
                        {
                            "kind": "album" if str(c.get("id") or "").startswith(("MPRE", "OLAK")) else "playlist",
                            "id": c.get("id", ""),
                            "browseId": c.get("id", ""),
                            "title": c.get("title", ""),
                            "subtitle": c.get("subtitle", ""),
                            "thumbnail": c.get("thumbnail", ""),
                        }
                        for c in overlay["homeFeatured"]
                    ],
                })
            if fallback_secs:
                return {"sections": fallback_secs, "authenticated": False}
        return {"sections": [], "authenticated": authed, "error": str(exc)}
    if not authed:
        overlay = sora_cloud.get_synced_library_overlay()
        cloud_secs: list[dict[str, Any]] = []
        if overlay.get("homePicks"):
            cloud_secs.append({"title": "Dành riêng cho bạn • Sora Cloud", "items": overlay["homePicks"]})
        if overlay.get("homeFeatured"):
            cloud_secs.append({
                "title": "Tuyển tập từ YouTube của bạn",
                "items": [
                    {
                        "kind": "album" if str(c.get("id") or "").startswith(("MPRE", "OLAK")) else "playlist",
                        "id": c.get("id", ""),
                        "browseId": c.get("id", ""),
                        "title": c.get("title", ""),
                        "subtitle": c.get("subtitle", ""),
                        "thumbnail": c.get("thumbnail", ""),
                    }
                    for c in overlay["homeFeatured"]
                ],
            })
        if cloud_secs:
            sections = cloud_secs + sections
    return {"sections": sections, "authenticated": authed}


@app.get("/api/search")
def api_search(q: str = Query(""), filter: str = Query("songs")) -> dict[str, Any]:
    try:
        return {"items": ytm_service.search(q, filter_type=filter, limit=25)}
    except Exception as exc:
        return {"items": [], "error": str(exc)}


@app.get("/api/library/playlists")
def api_lib_playlists() -> dict[str, Any]:
    local_pls = state_store.list_local_playlists()
    try:
        ytm_pls = ytm_service.get_library_playlists()
        for p in ytm_pls:
            p.setdefault("isLocal", False)
        return {
            "items": local_pls + ytm_pls,
            "localItems": local_pls,
            "ytmItems": ytm_pls,
            "authenticated": ytm_service.is_authenticated,
        }
    except Exception as exc:
        return {
            "items": local_pls,
            "localItems": local_pls,
            "ytmItems": [],
            "authenticated": ytm_service.is_authenticated,
            "error": str(exc),
        }


@app.get("/api/library/liked")
def api_lib_liked() -> dict[str, Any]:
    cloud_liked = sora_cloud.get_synced_library_overlay().get("likedTracks") or []
    try:
        res = ytm_service.get_liked_songs(limit=120)
        base_tracks = list(res.get("tracks") or [])
        seen = {str(t.get("id") or "") for t in base_tracks}
        for ct in cloud_liked:
            cid = str(ct.get("id") or "")
            if cid and cid not in seen:
                seen.add(cid)
                base_tracks.append(ct)
        res["tracks"] = base_tracks
        return res
    except Exception as exc:
        if cloud_liked:
            return {"title": "Liked Songs", "subtitle": f"Sora Cloud • {len(cloud_liked)} bài hát", "thumbnail": cloud_liked[0].get("thumbnail", ""), "tracks": cloud_liked}
        return {"title": "Liked Songs", "subtitle": "Error", "thumbnail": "", "tracks": [], "error": str(exc)}


@app.get("/api/library/albums")
def api_lib_albums() -> dict[str, Any]:
    cloud_albums = sora_cloud.get_synced_library_overlay().get("savedAlbums") or []
    try:
        items = list(ytm_service.get_library_albums() or [])
        seen = {str(i.get("id") or i.get("browseId") or "") for i in items}
        for ca in cloud_albums:
            cid = str(ca.get("id") or "")
            if cid and cid not in seen:
                seen.add(cid)
                items.append({"kind": "album", "id": cid, "browseId": cid, "title": ca.get("title", ""), "subtitle": ca.get("subtitle", ""), "thumbnail": ca.get("thumbnail", "")})
        return {"items": items, "authenticated": ytm_service.is_authenticated or bool(cloud_albums)}
    except Exception as exc:
        return {"items": cloud_albums, "authenticated": ytm_service.is_authenticated or bool(cloud_albums), "error": str(exc)}


@app.get("/api/library/artists")
def api_lib_artists() -> dict[str, Any]:
    cloud_artists = sora_cloud.get_synced_library_overlay().get("savedArtists") or []
    try:
        items = list(ytm_service.get_library_artists() or [])
        seen = {str(i.get("id") or i.get("channelId") or "") for i in items}
        for ca in cloud_artists:
            cid = str(ca.get("id") or "")
            if cid and cid not in seen:
                seen.add(cid)
                items.append({"kind": "artist", "id": cid, "channelId": cid, "title": ca.get("title", ""), "name": ca.get("title", ""), "subtitle": ca.get("subtitle", ""), "thumbnail": ca.get("thumbnail", "")})
        return {"items": items, "authenticated": ytm_service.is_authenticated or bool(cloud_artists)}
    except Exception as exc:
        return {"items": cloud_artists, "authenticated": ytm_service.is_authenticated or bool(cloud_artists), "error": str(exc)}


def _ytm_http_error(exc: Exception) -> HTTPException:
    if isinstance(exc, HTTPException):
        return exc
    msg = str(exc or "YouTube Music upstream error")
    low = msg.lower()
    if isinstance(exc, LookupError) or "404" in low or "not found" in low or "unable to find" in low:
        return HTTPException(status_code=404, detail=msg)
    return HTTPException(status_code=502, detail=msg)


@app.get("/api/playlist/{playlist_id}")
def api_playlist(playlist_id: str) -> dict[str, Any]:
    if playlist_id.startswith("localpl_"):
        pl = state_store.get_local_playlist(playlist_id)
        if pl is None:
            raise HTTPException(status_code=404, detail="Local playlist not found")
        return pl
    try:
        return ytm_service.get_playlist(playlist_id)
    except Exception as exc:
        raise _ytm_http_error(exc) from None


@app.get("/api/mobile/playlist/{playlist_id}")
def api_mobile_local_playlist(playlist_id: str) -> dict[str, Any]:
    playlist = state_store.get_local_playlist(playlist_id)
    if playlist is None:
        raise HTTPException(status_code=404, detail="Local playlist not found")
    tracks = []
    for entry in playlist["tracks"]:
        if entry.get("path") or not re.fullmatch(r"[A-Za-z0-9_-]{11}", str(entry.get("id") or "")):
            continue
        track = {name: entry[name] for name in ("id", "title", "artist", "album", "duration") if name in entry}
        thumbnail = str(entry.get("thumbnail") or "")
        if thumbnail.startswith("https://"):
            track["thumbnail"] = thumbnail
        tracks.append(track)
    subtitle = " • ".join(filter(None, ("Playlist cục bộ", playlist["description"], f"{len(tracks)} bài phát được")))
    return {"title": playlist["title"], "subtitle": subtitle, "tracks": tracks}


@app.post("/api/mobile/edit-playlist")
def api_mobile_edit_playlist(request: Request, body: MobilePlaylistChange) -> dict[str, str]:
    if not request.scope.get(PLAYLIST_EDITOR_SCOPE):
        raise HTTPException(status_code=404, detail="Playlist editing unavailable")
    title = body.title.strip()
    if body.action == "create" and title and body.request_id:
        playlist = state_store.create_local_playlist(title, request_id=body.request_id)
        return {"id": playlist["id"]}

    playlist_id = body.playlist_id
    if not playlist_id:
        raise HTTPException(status_code=422, detail="Missing playlist")
    match body.action:
        case "rename" if title:
            changed = state_store.edit_local_playlist(playlist_id, title) is not None
        case "add" if body.track:
            track = body.track.model_dump()
            if not track["thumbnail"].startswith("https://"):
                track["thumbnail"] = ""
            changed = state_store.add_track_to_local_playlist(playlist_id, track)
        case "remove" if body.track_id:
            changed = state_store.remove_track_from_local_playlist(playlist_id, body.track_id)
        case "delete":
            changed = state_store.delete_local_playlist(playlist_id)
        case _:
            raise HTTPException(status_code=422, detail="Missing playlist edit details")
    if not changed:
        raise HTTPException(status_code=404, detail="Playlist or track not found")
    return {"id": playlist_id}


@app.post("/api/playlists/create")
def api_playlist_create(body: PlaylistCreateBody) -> dict[str, Any]:
    title = body.title.strip()
    if not title:
        raise HTTPException(status_code=400, detail="Tên playlist không được để trống")
    if body.syncYtm:
        res = ytm_service.create_playlist(title, body.description, body.privacy)
        sora_cloud.schedule_sync(delay_sec=3.0)
        return res
    pl = state_store.create_local_playlist(title, body.description)
    sora_cloud.schedule_sync(delay_sec=3.0)
    return {"ok": True, "id": pl["id"], "title": pl["title"], "isLocal": True, "playlist": pl}


@app.patch("/api/playlists/{playlist_id}")
def api_playlist_edit(playlist_id: str, body: PlaylistEditBody) -> dict[str, Any]:
    if playlist_id.startswith("localpl_"):
        updated = state_store.edit_local_playlist(playlist_id, body.title, body.description)
        if updated is None:
            raise HTTPException(status_code=404, detail="Local playlist not found")
        sora_cloud.schedule_sync(delay_sec=3.0)
        return {"ok": True, "playlist": updated}
    res = ytm_service.edit_playlist(playlist_id, body.title, body.description)
    sora_cloud.schedule_sync(delay_sec=3.0)
    return res


@app.delete("/api/playlists/{playlist_id}")
def api_playlist_delete(playlist_id: str) -> dict[str, Any]:
    if playlist_id.startswith("localpl_"):
        ok = state_store.delete_local_playlist(playlist_id)
        sora_cloud.schedule_sync(delay_sec=3.0)
        return {"ok": ok}
    res = ytm_service.delete_playlist(playlist_id)
    sora_cloud.schedule_sync(delay_sec=3.0)
    return res


@app.post("/api/playlists/{playlist_id}/tracks")
def api_playlist_add_track(playlist_id: str, body: PlaylistTrackBody) -> dict[str, Any]:
    if playlist_id.startswith("localpl_"):
        ok = state_store.add_track_to_local_playlist(playlist_id, body.track)
        sora_cloud.schedule_sync(delay_sec=3.0)
        return {"ok": ok}
    vid = str(body.track.get("id") or "")
    res = ytm_service.add_playlist_items(playlist_id, [vid])
    sora_cloud.schedule_sync(delay_sec=3.0)
    return res


@app.post("/api/playlists/{playlist_id}/tracks/remove")
def api_playlist_remove_track(playlist_id: str, body: PlaylistRemoveTrackBody) -> dict[str, Any]:
    if playlist_id.startswith("localpl_"):
        ok = state_store.remove_track_from_local_playlist(playlist_id, body.trackId)
        sora_cloud.schedule_sync(delay_sec=3.0)
        return {"ok": ok}
    res = ytm_service.remove_playlist_items(playlist_id, body.trackId, body.setVideoId)
    sora_cloud.schedule_sync(delay_sec=3.0)
    return res


@app.get("/api/album/{browse_id}")
def api_album(browse_id: str) -> dict[str, Any]:
    try:
        return ytm_service.get_album(browse_id)
    except Exception as exc:
        raise _ytm_http_error(exc) from None


@app.get("/api/artist/{channel_id}")
def api_artist(channel_id: str) -> dict[str, Any]:
    try:
        return ytm_service.get_artist(channel_id)
    except Exception as exc:
        raise _ytm_http_error(exc) from None


def _early_skipped_track_ids(limit: int = 600) -> set[str]:
    try:
        events = stats_service.list_events(limit=limit)
    except Exception:
        return set()
    completed_ids: set[str] = set()
    skipped_ids: set[str] = set()
    for ev in events:
        tid = str(ev.get("id") or "").strip()
        if not tid:
            continue
        sec = float(ev.get("sec") or 0.0)
        dur = int(ev.get("duration") or 0)
        if ev.get("completed") or (dur > 0 and sec >= dur * 0.8) or sec >= 60.0:
            completed_ids.add(tid)
        elif 0.0 < sec < 25.0:
            skipped_ids.add(tid)
    return skipped_ids - completed_ids


@app.get("/api/radio/{video_id}")
def api_radio(
    video_id: str,
    limit: int = Query(18),
    mode: str = Query("radio"),
    title: str = Query(""),
    artist: str = Query(""),
    duration: int = Query(0),
    exclude_ids: str = Query(""),
) -> dict[str, Any]:
    try:
        excl = {s.strip() for s in (exclude_ids or "").split(",") if s.strip()}
        bad_ids = audio_engine.get_bad_stream_ids()
        skipped_ids = _early_skipped_track_ids()
        if mode == "hybrid":
            return {
                "tracks": ytm_service.get_hybrid_radio(
                    video_id,
                    title=title,
                    artist=artist,
                    limit=limit,
                    duration=duration,
                    exclude_ids=excl,
                    early_skipped_ids=skipped_ids,
                    bad_ids=bad_ids,
                )
            }
        return {
            "tracks": ytm_service.get_radio_tracks(
                video_id,
                limit=limit,
                title=title,
                artist=artist,
                duration=duration,
                exclude_ids=excl,
                early_skipped_ids=skipped_ids,
                bad_ids=bad_ids,
            )
        }
    except Exception as exc:
        return {"tracks": [], "error": str(exc)}


@app.get("/api/ratings")
def api_ratings() -> dict[str, Any]:
    return {"likedIds": state_store.get().get("likedIds") or []}


@app.post("/api/rate")
def api_rate(body: RateBody) -> dict[str, Any]:
    state_store.set_liked(body.id, body.liked)
    remote_ok = ytm_service.rate_song(body.id, "LIKE" if body.liked else "INDIFFERENT")
    sora_cloud.schedule_sync(delay_sec=3.0)
    return {"ok": True, "liked": body.liked, "remoteSynced": remote_ok}


@app.get("/api/mobile/rating")
def api_mobile_rating(request: Request, id: str = Query(pattern=r"^[A-Za-z0-9_-]{11}$")) -> dict[str, bool]:
    if not request.scope.get(RATING_ACCESS_SCOPE):
        raise HTTPException(status_code=404, detail="Rating unavailable")
    return {
        "liked": id in (state_store.get().get("likedIds") or []),
        "editable": bool(request.scope.get(RATING_EDITOR_SCOPE)),
    }


@app.post("/api/mobile/rating")
def api_mobile_rate(request: Request, body: MobileRateBody) -> dict[str, Any]:
    if not request.scope.get(RATING_EDITOR_SCOPE):
        raise HTTPException(status_code=404, detail="Rating unavailable")
    return api_rate(body)


class LyricsOverrideBody(BaseModel):
    trackId: str
    synced: list[dict[str, Any]] | None = None
    plain: str | None = None
    source: str | None = None
    offset: float | None = None


class LyricsPrefetchTrack(BaseModel):
    id: str = ""
    title: str = ""
    artist: str = ""
    duration: int = 0


class LyricsPrefetchBody(BaseModel):
    tracks: list[LyricsPrefetchTrack]


@app.get("/api/lyrics")
def api_lyrics(
    title: str = Query(""),
    artist: str = Query(""),
    duration: int = Query(0),
    track_id: str = Query(""),
) -> dict[str, Any]:
    return lyrics_service.fetch(title, artist, duration, track_id=track_id)


@app.post("/api/lyrics/prefetch")
def api_lyrics_prefetch(body: LyricsPrefetchBody) -> dict[str, Any]:
    payload = [t.model_dump() for t in body.tracks[:3]]
    statuses = lyrics_service.prefetch_tracks(payload)
    return {"statuses": statuses}


@app.get("/api/lyrics/search")
def api_lyrics_search(q: str = Query(""), duration: int = Query(0)) -> dict[str, Any]:
    return {"items": lyrics_service.search_candidates(q, duration=duration)}


@app.post("/api/lyrics/override")
def api_lyrics_override(body: LyricsOverrideBody) -> dict[str, Any]:
    saved = lyrics_service.save_override(
        track_id=body.trackId,
        synced=body.synced,
        plain=body.plain,
        source=body.source,
        offset=body.offset,
    )
    return {"ok": True, "saved": saved}


@app.delete("/api/lyrics/override/{track_id}")
def api_lyrics_override_delete(track_id: str) -> dict[str, Any]:
    removed = lyrics_service.clear_override(track_id)
    return {"ok": True, "removed": removed}


@app.post("/api/lyrics/translate")
def api_lyrics_translate(body: LyricsTranslateBody) -> dict[str, Any]:
    return lyrics_service.translate_lines(body.trackId, body.lines, mode=body.mode)


@app.post("/api/prefetch")
def api_prefetch(body: PrefetchBody) -> dict[str, Any]:
    clean_ids = [vid for vid in body.ids if vid and not vid.startswith("local::")]
    statuses = audio_engine.prefetch_tracks(clean_ids)
    return {"statuses": statuses}


@app.post("/api/prewarm")
def api_prewarm(body: PrewarmBody) -> dict[str, Any]:
    mode = "head" if body.mode == "head" else "resolve"
    statuses = audio_engine.prewarm_tracks(body.ids, mode=mode)
    return {"statuses": statuses}


@app.get("/api/prefetch/status")
def api_prefetch_status(ids: str = Query("")) -> dict[str, Any]:
    out: dict[str, str] = {}
    for vid in [x.strip() for x in ids.split(",") if x.strip()]:
        if vid.startswith("local::"):
            out[vid] = "ready"
        else:
            out[vid] = audio_engine.get_status(vid)
    return {"statuses": out, "cache": audio_engine.cache_stats()}


@app.get("/api/stream/{video_id}")
def api_stream(
    video_id: str,
    request: Request,
    refresh: int = Query(0),
    audio_format: Literal["m4a"] | None = Query(None, alias="format"),
    title: str = Query(""),
    artist: str = Query(""),
    duration: int = Query(0),
):
    """Serve cached audio instantly (0-5ms), RAM head-chunk (<10ms), Range windows, HLS remux, or alternate audio."""
    if not refresh:
        cached = audio_engine.get_cached_file(video_id, audio_format=audio_format)
        if cached is not None:
            ext = cached.suffix.lstrip(".").lower()
            media_type = MIME_MAP.get(ext, "audio/webm")
            return FileResponse(
                path=str(cached),
                media_type=media_type,
                headers={"X-Sora-Cache": "HIT"},
            )

    si = None
    fallback_id: str | None = None
    last_exc: Exception | None = None
    try:
        si = audio_engine.resolve_stream(video_id, force_refresh=bool(refresh), audio_format=audio_format)
    except Exception as exc:
        last_exc = exc

    def _log_stream(msg: str) -> None:
        try:
            print(f"[{time.strftime('%H:%M:%S')}] STREAM: {msg}", flush=True)
        except Exception:
            pass

    def _try_alternates(exclude_id: str, exc_so_far: Exception | None):
        if not title.strip():
            return None, None, exc_so_far
        bad_ids = audio_engine.get_bad_stream_ids()
        bad_ids.add(exclude_id)
        for alt in ytm_service.find_playable_alternates(
            video_id, title=title, artist=artist, duration=duration, exclude_ids=bad_ids, limit=3
        ):
            alt_id = str(alt.get("id") or "").strip()
            if not alt_id:
                continue
            try:
                alt_si = audio_engine.resolve_stream(alt_id, force_refresh=False, audio_format=audio_format)
                alt_si.fallback_id = alt_id
                return alt_si, alt_id, None
            except Exception as alt_exc:
                exc_so_far = alt_exc
                continue
        return None, None, exc_so_far

    def _serve_hls(hls_si: Any, fb_id: str | None) -> tuple[StreamingResponse | None, Exception | None]:
        try:
            hls_iter = audio_engine.iter_hls_audio(hls_si)
            first_hls = next(hls_iter, None)
            if first_hls:
                out_headers_hls = {
                    "X-Sora-Cache": "MISS",
                    "X-Sora-Client": hls_si.client_used,
                    "X-Sora-Proto": "hls",
                    "X-Sora-Bitrate": str(int(hls_si.abr)),
                }
                if fb_id:
                    out_headers_hls["X-Sora-Fallback-Id"] = fb_id

                def _hls_body():
                    yield first_hls
                    yield from hls_iter

                return (
                    StreamingResponse(_hls_body(), status_code=200, media_type="audio/mp4", headers=out_headers_hls),
                    None,
                )
            return None, OSError("Nguồn HLS không trả dữ liệu âm thanh")
        except (OSError, requests.RequestException) as exc:
            return None, exc

    if si is None:
        si, fallback_id, last_exc = _try_alternates(video_id, last_exc)

    if si is None:
        _log_stream(f"502 resolve failed id={video_id} err={last_exc}")
        raise HTTPException(status_code=502, detail=str(last_exc or "Không phát được luồng âm thanh"))

    tried_refresh = bool(refresh)
    if si.is_hls:
        hls_resp, hls_failed = _serve_hls(si, fallback_id)
        if hls_resp is not None:
            return hls_resp
        _log_stream(f"HLS failed id={fallback_id or video_id} client={si.client_used} err={hls_failed}")

        if not fallback_id and not tried_refresh:
            tried_refresh = True
            try:
                ref_si = audio_engine.resolve_stream(video_id, force_refresh=True, audio_format=audio_format)
                if ref_si.is_hls:
                    hls_resp, hls_failed = _serve_hls(ref_si, None)
                    if hls_resp is not None:
                        return hls_resp
                else:
                    si = ref_si
                    hls_failed = None
            except Exception as ref_exc:
                hls_failed = ref_exc

        if hls_failed is not None:
            if not fallback_id:
                alt_si, alt_id, alt_exc = _try_alternates(video_id, hls_failed)
                if alt_si is not None and not alt_si.is_hls:
                    si = alt_si
                    fallback_id = alt_id
                    _log_stream(f"fallback HLS->direct id={video_id} alt={alt_id} client={alt_si.client_used}")
                elif alt_si is not None and alt_si.is_hls:
                    alt_hls_resp, alt_hls_err = _serve_hls(alt_si, alt_id)
                    if alt_hls_resp is not None:
                        _log_stream(f"fallback HLS->HLS id={video_id} alt={alt_id} client={alt_si.client_used}")
                        return alt_hls_resp
                    _log_stream(f"502 alt HLS failed id={video_id} alt={alt_id} err={alt_hls_err}")
                    raise HTTPException(status_code=502, detail=str(alt_hls_err or hls_failed))
                else:
                    _log_stream(f"502 no alt after HLS fail id={video_id} err={alt_exc or hls_failed}")
                    raise HTTPException(status_code=502, detail=str(alt_exc or hls_failed))
            else:
                raise HTTPException(status_code=502, detail=str(hls_failed))

    effective_id = fallback_id or video_id
    head = None if refresh else audio_engine.get_head_chunk(effective_id, audio_format=audio_format)
    total_len = (head[1] if head and head[1] > 0 else si.content_length)
    range_header = request.headers.get("range")
    start = 0
    end: int | None = None
    is_partial = False
    is_suffix_range = False

    if range_header and range_header.startswith("bytes="):
        is_partial = True
        spec = range_header[6:].split(",")[0].strip()
        if "-" not in spec:
            raise HTTPException(status_code=400, detail="Invalid Range header")
        parts = spec.split("-", 1)
        try:
            if parts[0]:
                start = int(parts[0])
                if start < 0:
                    raise HTTPException(status_code=416, detail="Requested Range Not Satisfiable")
                if len(parts) > 1 and parts[1]:
                    end = int(parts[1])
                    if end < start:
                        raise HTTPException(status_code=416, detail="Requested Range Not Satisfiable")
            elif len(parts) > 1 and parts[1]:
                # Suffix range bytes=-N
                suffix = int(parts[1])
                if suffix <= 0:
                    raise HTTPException(status_code=416, detail="Requested Range Not Satisfiable")
                if total_len > 0:
                    start = max(0, total_len - suffix)
                    end = total_len - 1
                else:
                    # Unknown total length: serve full 200 instead of broken 206 without Content-Range
                    is_partial = False
                    is_suffix_range = True
            else:
                raise HTTPException(status_code=400, detail="Invalid Range header")
        except ValueError:
            raise HTTPException(status_code=400, detail="Invalid Range header") from None

    if total_len > 0:
        if end is None or end >= total_len:
            end = total_len - 1
        if start >= total_len:
            raise HTTPException(status_code=416, detail="Requested Range Not Satisfiable")

    chunks = None
    open_exc: Exception | None = None
    try:
        chunks = audio_engine.open_range(si, start, end, use_head=not refresh)
    except (OSError, requests.RequestException) as exc:
        open_exc = exc

    if chunks is None and not fallback_id and not tried_refresh:
        tried_refresh = True
        _log_stream(f"open_range failed id={video_id} client={si.client_used} start={start} err={open_exc} -> refreshing")
        try:
            ref_si = audio_engine.resolve_stream(video_id, force_refresh=True, audio_format=audio_format)
            if ref_si.is_hls:
                hls_resp, hls_err = _serve_hls(ref_si, None)
                if hls_resp is not None:
                    return hls_resp
                open_exc = hls_err or open_exc
            else:
                si = ref_si
                head = None
                total_len = si.content_length
                if total_len > 0 and (end is None or end >= total_len):
                    end = total_len - 1
                if total_len > 0 and start >= total_len:
                    raise HTTPException(status_code=416, detail="Requested Range Not Satisfiable")
                chunks = audio_engine.open_range(si, start, end, use_head=False)
        except HTTPException:
            raise
        except Exception as ref_exc:
            open_exc = ref_exc

    if chunks is None and not fallback_id:
        alt_si, alt_id, alt_exc = _try_alternates(video_id, open_exc)
        if alt_si is not None:
            if alt_si.is_hls:
                alt_hls_resp, alt_hls_err = _serve_hls(alt_si, alt_id)
                if alt_hls_resp is not None:
                    _log_stream(f"fallback range->HLS id={video_id} alt={alt_id} client={alt_si.client_used}")
                    return alt_hls_resp
                open_exc = alt_hls_err or alt_exc or open_exc
            else:
                try:
                    alt_total = alt_si.content_length
                    alt_end = end
                    if alt_total > 0 and (alt_end is None or alt_end >= alt_total):
                        alt_end = alt_total - 1
                    if not (alt_total > 0 and start >= alt_total):
                        chunks = audio_engine.open_range(alt_si, start, alt_end, use_head=False)
                        si = alt_si
                        fallback_id = alt_id
                        effective_id = alt_id or video_id
                        head = None
                        total_len = alt_si.content_length
                        end = alt_end
                        _log_stream(f"fallback range->alt id={video_id} alt={alt_id} client={alt_si.client_used}")
                except (OSError, requests.RequestException) as alt_open_exc:
                    open_exc = alt_open_exc

    if chunks is None:
        _log_stream(f"502 stream read failed id={video_id} start={start} err={open_exc}")
        raise HTTPException(status_code=502, detail="Không đọc được luồng âm thanh từ nguồn nhạc")

    if not audio_format:
        audio_engine.prefetch_tracks([effective_id])

    resolved_total = head[1] if (head and head[1] > 0) else si.content_length
    if resolved_total > 0:
        total_len = resolved_total
        if end is None or end >= total_len:
            end = total_len - 1

    out_headers: dict[str, str] = {
        "Accept-Ranges": "bytes",
        "X-Sora-Cache": "HEAD-HIT" if (head is not None and start < len(head[0])) else "MISS",
        "X-Sora-Client": si.client_used,
        "X-Sora-Bitrate": str(int(si.abr)),
    }
    if fallback_id:
        out_headers["X-Sora-Fallback-Id"] = fallback_id
    status_code = 206 if (is_partial and not is_suffix_range) else 200
    if total_len > 0 and end is not None and end >= start:
        out_headers["Content-Length"] = str(end - start + 1)
        if status_code == 206:
            out_headers["Content-Range"] = f"bytes {start}-{end}/{total_len}"
    elif status_code == 206:
        # Unknown total_len cannot form a valid Content-Range header; return 200 stream cleanly
        status_code = 200

    return StreamingResponse(
        chunks,
        status_code=status_code,
        media_type=si.mime,
        headers=out_headers,
    )


@app.get("/api/local-stream")
def api_local_stream(path: str = Query(...)):
    p = Path(path)
    if p.suffix.lower() not in AUDIO_EXTS:
        raise HTTPException(status_code=403, detail="Unsupported audio file type")
    if not _is_path_in_allowed_roots(p):
        raise HTTPException(status_code=403, detail="Access outside allowed media folders")
    if not p.exists() or not p.is_file():
        raise HTTPException(status_code=404, detail="Local audio file not found")
    ext = p.suffix.lstrip(".").lower()
    mime = MIME_MAP.get(ext) or mimetypes.guess_type(str(p))[0] or "audio/mpeg"
    return FileResponse(path=str(p), media_type=mime)


@app.get("/api/local-tracks")
def api_local_tracks() -> dict[str, Any]:
    return {"tracks": state_store.scan_local_tracks(), "folders": state_store.get().get("localFolders") or []}


@app.get("/api/downloads")
def api_downloads() -> dict[str, Any]:
    return {
        "tracks": audio_engine.list_downloads(),
        "jobs": audio_engine.get_download_jobs(),
        "folder": str(DOWNLOADS_DIR),
    }


@app.post("/api/download")
def api_download(body: DownloadBody) -> dict[str, Any]:
    try:
        dest = audio_engine.download_track(
            body.id,
            body.title,
            body.artist,
            album=body.album,
            thumbnail=body.thumbnail,
        )
        return {"ok": True, "path": str(dest), "filename": dest.name}
    except Exception as exc:
        raise HTTPException(status_code=500, detail=str(exc))


@app.post("/api/download/batch")
def api_download_batch(body: BatchDownloadBody) -> dict[str, Any]:
    job = audio_engine.start_batch_download(body.name, body.tracks)
    return {"ok": True, "job": job}


@app.get("/api/download/jobs")
def api_download_jobs() -> dict[str, Any]:
    return {"jobs": audio_engine.get_download_jobs()}


@app.post("/api/download/jobs/{job_id}/cancel")
def api_download_job_cancel(job_id: str) -> dict[str, Any]:
    return {"ok": audio_engine.cancel_download_job(job_id)}


@app.get("/api/local-cover")
def api_local_cover(path: str = Query(...)):
    p = Path(path)
    if not _is_path_in_allowed_roots(p):
        raise HTTPException(status_code=403, detail="Access outside allowed media folders")
    if not p.exists() or not p.is_file():
        raise HTTPException(status_code=404, detail="File not found")
    res = extract_local_cover(p)
    if res is None:
        raise HTTPException(status_code=404, detail="No embedded cover")
    raw, mime = res
    return Response(content=raw, media_type=mime, headers={"Cache-Control": "public, max-age=86400"})


@app.get("/api/offline/tracks")
def api_offline_tracks() -> dict[str, Any]:
    st = state_store.get()
    fallback = list(st.get("queue") or []) + list(st.get("recentTracks") or [])
    for pl in st.get("localPlaylists") or []:
        fallback.extend(pl.get("tracks") or [])
    cached_tracks = audio_engine.list_offline_cached(fallback_tracks=fallback)
    return {"tracks": cached_tracks, "cache": audio_engine.cache_stats()}


@app.post("/api/cache/register-meta")
def api_cache_register_meta(body: CacheMetaBody) -> dict[str, Any]:
    audio_engine.register_track_meta(body.tracks)
    return {"ok": True}


@app.post("/api/stats/record")
def api_stats_record(body: StatsRecordBody) -> dict[str, Any]:
    res = stats_service.record(body.track, body.listenedSec, completed=body.completed)
    if res.get("ok"):
        sora_cloud.schedule_sync(delay_sec=8.0)
    return res


@app.get("/api/stats/summary")
def api_stats_summary(period: str = Query("week")) -> dict[str, Any]:
    clean_p = period if period in ("week", "month", "all") else "week"
    return stats_service.get_summary(clean_p)


@app.post("/api/stats/clear")
def api_stats_clear() -> dict[str, Any]:
    stats_service.clear()
    return {"ok": True}


@app.post("/api/discord/presence")
def api_discord_presence(body: DiscordPresenceBody) -> dict[str, Any]:
    if not body.title:
        discord_rpc.clear_presence()
    else:
        discord_rpc.update_presence(
            title=body.title,
            artist=body.artist,
            album=body.album,
            thumbnail=body.thumbnail,
            track_id=body.trackId,
            duration=body.duration,
            position=body.position,
            playing=body.playing,
        )
    return {"ok": True, "status": discord_rpc.status()}


@app.get("/api/discord/status")
def api_discord_status() -> dict[str, Any]:
    return discord_rpc.status()


@app.post("/api/discord/test")
def api_discord_test() -> dict[str, Any]:
    st = discord_rpc.test_connection(timeout_sec=1.5)
    return {"ok": bool(st.get("connected")), "status": st}


# --- Sora Cloud Account & Unified PC <-> Mobile Sync ---
class CloudEmailAuthBody(BaseModel):
    email: str
    password: str
    displayName: str = ""


class CloudResetBody(BaseModel):
    email: str


class CloudGoogleCompleteBody(BaseModel):
    flow: str
    idToken: str
    refreshToken: str


class CloudSyncBody(BaseModel):
    includeYtm: bool | None = None


class CloudConfigBody(BaseModel):
    autoMirrorYtm: bool | None = None


class CloudProfileBody(BaseModel):
    displayName: str | None = None
    profileAvatar: str | None = None


@app.get("/api/cloud/status")
def api_cloud_status() -> dict[str, Any]:
    return sora_cloud.status()


@app.post("/api/cloud/config")
def api_cloud_config(body: CloudConfigBody) -> dict[str, Any]:
    return sora_cloud.set_config(auto_mirror_ytm=body.autoMirrorYtm)


@app.post("/api/cloud/profile")
def api_cloud_profile(body: CloudProfileBody) -> dict[str, Any]:
    try:
        res = sora_cloud.update_profile(
            display_name=body.displayName,
            profile_avatar=body.profileAvatar,
        )
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None
    except Exception as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None
    if sora_jam.status().get("inRoom"):
        try:
            sora_jam.sync_my_profile(
                display_name=body.displayName,
                profile_avatar=body.profileAvatar,
            )
        except Exception:
            pass
    return res


@app.post("/api/cloud/signup")
def api_cloud_signup(body: CloudEmailAuthBody) -> dict[str, Any]:
    try:
        acct = sora_cloud.sign_up_email(body.email, body.password, body.displayName)
        return {"ok": True, "account": acct, "status": sora_cloud.status()}
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None
    except Exception as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None


@app.post("/api/cloud/login")
def api_cloud_login(body: CloudEmailAuthBody) -> dict[str, Any]:
    try:
        acct = sora_cloud.sign_in_email(body.email, body.password)
        return {"ok": True, "account": acct, "status": sora_cloud.status()}
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None
    except Exception as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None


@app.post("/api/cloud/reset-password")
def api_cloud_reset_password(body: CloudResetBody) -> dict[str, Any]:
    try:
        sora_cloud.send_password_reset(body.email)
        return {"ok": True}
    except Exception as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None


@app.post("/api/cloud/google/start")
def api_cloud_google_start(request: Request, open: int = Query(1)) -> dict[str, Any]:
    port = request.url.port or 17491
    data = sora_cloud.start_google_flow(port=port, open_browser=bool(open))
    return {"ok": True, **data}


@app.get("/api/cloud/google/page", response_class=HTMLResponse)
def api_cloud_google_page(flow: str = Query("")) -> HTMLResponse:
    if not flow or not sora_cloud.has_valid_flow(flow):
        return HTMLResponse(
            "<!doctype html><meta charset='utf-8'><body style='background:#090b10;color:#fca5a5;font-family:system-ui;display:grid;place-items:center;min-height:100vh'><div>Lượt đăng nhập đã hết hạn. Quay lại Sora PC và thử lại.</div></body>",
            status_code=400,
        )
    return HTMLResponse(sora_cloud.render_google_auth_page(flow))


@app.post("/api/cloud/google/complete")
def api_cloud_google_complete(body: CloudGoogleCompleteBody) -> dict[str, Any]:
    try:
        acct = sora_cloud.complete_google_flow(body.flow, body.idToken, body.refreshToken)
        return {"ok": True, "account": acct}
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None
    except Exception as exc:
        raise HTTPException(status_code=502, detail=str(exc)) from None


@app.get("/api/cloud/google/poll")
def api_cloud_google_poll(flow: str = Query("")) -> dict[str, Any]:
    return sora_cloud.poll_google_flow(flow)


@app.post("/api/cloud/sync")
def api_cloud_sync(body: CloudSyncBody = Body(default_factory=CloudSyncBody)) -> dict[str, Any]:
    try:
        return sora_cloud.sync_now(include_ytm=body.includeYtm)
    except Exception as exc:
        raise HTTPException(status_code=502, detail=str(exc)) from None


@app.post("/api/cloud/logout")
def api_cloud_logout() -> dict[str, Any]:
    sora_cloud.sign_out()
    return {"ok": True, "status": sora_cloud.status()}


@app.post("/api/cloud/delete")
def api_cloud_delete() -> dict[str, Any]:
    try:
        sora_cloud.delete_account()
        return {"ok": True, "status": sora_cloud.status()}
    except Exception as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None


# --- Sora Jam (Shared Listening Rooms — No Login Required) ---
class JamCreateBody(BaseModel):
    name: str = "Phòng nghe Sora"
    displayName: str | None = None
    initialTrack: dict[str, Any] | None = None
    positionMs: int = 0
    isPlaying: bool = False


class JamJoinBody(BaseModel):
    roomCode: str
    displayName: str | None = None


class JamLeaveBody(BaseModel):
    deleteRoom: bool = False


class JamPlaybackBody(BaseModel):
    action: str
    track: dict[str, Any] | None = None
    positionMs: int | None = None
    isPlaying: bool | None = None
    playbackRate: float | None = None
    lyricOffsetMs: int | None = None


class JamQueueAddBody(BaseModel):
    track: dict[str, Any]


class JamQueueRemoveBody(BaseModel):
    queueId: str


class JamQueueRadioBody(BaseModel):
    seedTrack: dict[str, Any] | None = None
    count: int = 8


class JamRoleCreateBody(BaseModel):
    name: str
    color: str = "#38BDF8"
    permissions: dict[str, bool] = Field(default_factory=dict)


class JamRoleUpdateBody(BaseModel):
    id: str
    name: str | None = None
    color: str | None = None
    permissions: dict[str, bool] | None = None


class JamRoleDeleteBody(BaseModel):
    id: str


class JamMemberRoleBody(BaseModel):
    uid: str
    roleId: str


class JamMemberKickBody(BaseModel):
    uid: str


class JamReactBody(BaseModel):
    emoji: str


class JamChatBody(BaseModel):
    text: str


class JamChatDeleteBody(BaseModel):
    messageId: str


class JamVoiceJoinBody(BaseModel):
    sessionId: str = ""
    muted: bool = False
    deafened: bool = False


class JamVoiceStateBody(BaseModel):
    muted: bool | None = None
    deafened: bool | None = None
    speaking: bool | None = None


class JamSyncReadyBody(BaseModel):
    epoch: str = ""
    status: str = "r"
    resolvedTrackId: str = ""


class JamSyncModeBody(BaseModel):
    mode: str = "auto"


class JamVoiceSignalBody(BaseModel):
    toUid: str
    sessionId: str
    kind: str
    sdp: str


def _jam_error(exc: Exception) -> HTTPException:
    if isinstance(exc, PermissionError):
        return HTTPException(status_code=403, detail=str(exc))
    if isinstance(exc, LookupError):
        return HTTPException(status_code=404, detail=str(exc))
    if isinstance(exc, ValueError):
        return HTTPException(status_code=400, detail=str(exc))
    return HTTPException(status_code=502, detail=str(exc))


@app.get("/api/jam/status")
def api_jam_status() -> dict[str, Any]:
    return sora_jam.status()


@app.post("/api/jam/create")
def api_jam_create(body: JamCreateBody = Body(default_factory=JamCreateBody)) -> dict[str, Any]:
    try:
        return sora_jam.create_room(
            body.name,
            display_name=body.displayName,
            initial_track=body.initialTrack,
            position_ms=body.positionMs,
            is_playing=body.isPlaying,
        )
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/join")
def api_jam_join(body: JamJoinBody) -> dict[str, Any]:
    try:
        return sora_jam.join_room(body.roomCode, display_name=body.displayName)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/leave")
def api_jam_leave(body: JamLeaveBody = Body(default_factory=JamLeaveBody)) -> dict[str, Any]:
    return sora_jam.leave_room(delete_room=body.deleteRoom)


@app.get("/api/jam/state")
def api_jam_state() -> dict[str, Any]:
    try:
        return sora_jam.get_state()
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/playback")
def api_jam_playback(body: JamPlaybackBody) -> dict[str, Any]:
    try:
        return sora_jam.control_playback(
            body.action,
            track=body.track,
            position_ms=body.positionMs,
            is_playing=body.isPlaying,
            playback_rate=body.playbackRate,
            lyric_offset_ms=body.lyricOffsetMs,
        )
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/sync/ready")
def api_jam_sync_ready(body: JamSyncReadyBody) -> dict[str, Any]:
    try:
        return sora_jam.report_sync_ready(body.epoch, body.status, body.resolvedTrackId)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/sync/mode")
def api_jam_sync_mode(body: JamSyncModeBody) -> dict[str, Any]:
    try:
        return sora_jam.set_sync_mode(body.mode)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/queue/add")
def api_jam_queue_add(body: JamQueueAddBody) -> dict[str, Any]:
    try:
        return sora_jam.add_queue(body.track)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/queue/remove")
def api_jam_queue_remove(body: JamQueueRemoveBody) -> dict[str, Any]:
    try:
        return sora_jam.remove_queue(body.queueId)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/queue/radio")
def api_jam_queue_radio(body: JamQueueRadioBody = Body(default_factory=JamQueueRadioBody)) -> dict[str, Any]:
    try:
        room, _me = sora_jam.assert_can_add_queue()
        count = max(5, min(10, int(body.count or 8)))
        pb_track = (room.get("state") or {}).get("playback", {}).get("track")
        existing_queue = (room.get("state") or {}).get("queue") or []
        tracks = mood_flow.build_jam_radio_tracks(
            seed_track=body.seedTrack,
            playback_track=pb_track,
            existing_queue=existing_queue,
            count=count,
        )
        if not tracks:
            raise LookupError("Không tìm thấy bài hát Radio phù hợp lúc này.")
        return sora_jam.add_queue_batch(tracks)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/queue/clear")
def api_jam_queue_clear() -> dict[str, Any]:
    try:
        return sora_jam.clear_queue()
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/roles")
def api_jam_role_create(body: JamRoleCreateBody) -> dict[str, Any]:
    try:
        return sora_jam.create_role(body.name, body.color, body.permissions)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.put("/api/jam/roles")
def api_jam_role_update(body: JamRoleUpdateBody) -> dict[str, Any]:
    try:
        return sora_jam.update_role(body.id, name=body.name, color=body.color, permissions=body.permissions)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.delete("/api/jam/roles")
def api_jam_role_delete(
    id: str = Query(""),
    body: JamRoleDeleteBody | None = Body(default=None),
) -> dict[str, Any]:
    role_id = (id or (body.id if body else "")).strip()
    if not role_id:
        raise HTTPException(status_code=400, detail="Thiếu id role cần xóa.")
    try:
        return sora_jam.delete_role(role_id)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/members/role")
def api_jam_member_role(body: JamMemberRoleBody) -> dict[str, Any]:
    try:
        return sora_jam.assign_member_role(body.uid, body.roleId)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/members/kick")
def api_jam_member_kick(body: JamMemberKickBody) -> dict[str, Any]:
    try:
        return sora_jam.kick_member(body.uid)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/react")
def api_jam_react(body: JamReactBody) -> dict[str, Any]:
    try:
        return sora_jam.send_reaction(body.emoji)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/chat")
def api_jam_chat_send(body: JamChatBody) -> dict[str, Any]:
    try:
        return sora_jam.send_chat(body.text)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/chat/delete")
def api_jam_chat_delete(body: JamChatDeleteBody) -> dict[str, Any]:
    try:
        return sora_jam.delete_chat(body.messageId)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/voice/join")
def api_jam_voice_join(body: JamVoiceJoinBody = Body(default_factory=JamVoiceJoinBody)) -> dict[str, Any]:
    try:
        return sora_jam.join_voice(body.sessionId, muted=body.muted, deafened=body.deafened)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/voice/state")
def api_jam_voice_state(body: JamVoiceStateBody) -> dict[str, Any]:
    try:
        return sora_jam.update_voice_state(muted=body.muted, deafened=body.deafened, speaking=body.speaking)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.post("/api/jam/voice/leave")
def api_jam_voice_leave() -> dict[str, Any]:
    return sora_jam.leave_voice()


@app.post("/api/jam/voice/signal")
def api_jam_voice_signal(body: JamVoiceSignalBody) -> dict[str, Any]:
    try:
        return sora_jam.send_voice_signal(body.toUid, body.sessionId, body.kind, body.sdp)
    except Exception as exc:
        raise _jam_error(exc) from None


@app.get("/api/jam/voice/poll")
def api_jam_voice_poll() -> dict[str, Any]:
    try:
        return sora_jam.poll_voice()
    except Exception as exc:
        raise _jam_error(exc) from None


# --- Sora Mood Flow & Taste Onboarding ---
class MoodTasteBody(BaseModel):
    tasteGenres: list[str] | None = None
    tasteExplore: int | None = None


class MoodStartBody(BaseModel):
    mood: str
    hour: int | None = None
    targetSize: int = 22


@app.get("/api/mood/presets")
def api_mood_presets() -> dict[str, Any]:
    return {
        "presets": list_mood_presets(),
        "genres": list_genre_options(),
        "taste": mood_flow.get_taste(),
    }


@app.get("/api/mood/taste")
def api_mood_taste_get() -> dict[str, Any]:
    return mood_flow.get_taste()


@app.post("/api/mood/taste")
def api_mood_taste_save(body: MoodTasteBody) -> dict[str, Any]:
    try:
        return {"ok": True, **mood_flow.save_taste(taste_genres=body.tasteGenres, taste_explore=body.tasteExplore)}
    except ValueError as exc:
        raise HTTPException(status_code=400, detail=str(exc)) from None


@app.post("/api/mood/start")
def api_mood_start(body: MoodStartBody) -> dict[str, Any]:
    try:
        return mood_flow.start_mood(body.mood, hour=body.hour, target_size=body.targetSize)
    except Exception as exc:
        raise HTTPException(status_code=500, detail=str(exc)) from None


@app.post("/api/discord/config")
def api_discord_config(body: DiscordConfigBody) -> dict[str, Any]:
    st = discord_rpc.configure(enabled=body.enabled, client_id=body.clientId)
    patch_desk: dict[str, Any] = {}
    if body.enabled is not None:
        patch_desk["discordRpc"] = bool(body.enabled)
    if body.clientId is not None:
        patch_desk["discordClientId"] = body.clientId.strip()
    if patch_desk:
        state_store.update({"desktop": patch_desk})
    return {"ok": True, "status": st}


@app.post("/api/cache/clear")
def api_clear_cache() -> dict[str, Any]:
    removed = audio_engine.clear_cache()
    return {"ok": True, "removed": removed, "cache": audio_engine.cache_stats()}


@app.get("/api/stream-meta/{video_id}")
def api_stream_meta(video_id: str) -> dict[str, Any]:
    cached = audio_engine.get_cached_file(video_id)
    if cached:
        return {"cached": True, "ext": cached.suffix.lstrip("."), "status": "ready"}
    info = audio_engine._url_cache.get(video_id)
    if info:
        return {"cached": False, "ext": info.ext, "abr": int(info.abr), "status": audio_engine.get_status(video_id)}
    return {"cached": False, "status": audio_engine.get_status(video_id)}


_ANIME_MANIFEST_CACHE: dict[str, Any] | None = None
_WALLPAPER_HTTP = requests.Session()


@app.get("/api/themes/anime")
def api_themes_anime() -> dict[str, Any]:
    global _ANIME_MANIFEST_CACHE
    if _ANIME_MANIFEST_CACHE is not None:
        return _ANIME_MANIFEST_CACHE
    manifest = ASSETS_DIR / "anime_themes.json"
    if not manifest.exists():
        return {"collections": [], "items": [], "total": 0}
    try:
        data = json.loads(manifest.read_text(encoding="utf-8"))
        _ANIME_MANIFEST_CACHE = data
        return data
    except Exception as exc:
        return {"collections": [], "items": [], "total": 0, "error": str(exc)}


@app.get("/api/themes/wallpaper/{file_id}")
def api_theme_wallpaper(file_id: str, sz: int = Query(1600)):
    if not re.fullmatch(r"[A-Za-z0-9_-]{10,80}", file_id):
        raise HTTPException(status_code=400, detail="Invalid wallpaper id")
    req_sz = 400 if sz <= 500 else 1600
    WALLPAPER_CACHE_DIR.mkdir(parents=True, exist_ok=True)
    cached = WALLPAPER_CACHE_DIR / f"{file_id}_w{req_sz}.img"
    if cached.exists() and cached.stat().st_size > 2048:
        return FileResponse(
            path=str(cached),
            media_type="image/jpeg",
            headers={"Cache-Control": "public, max-age=604800"},
        )
    try:
        r = _WALLPAPER_HTTP.get(
            f"https://drive.google.com/thumbnail?id={file_id}&sz=w{req_sz}",
            timeout=(6, 15),
        )
        if r.status_code != 200 or not r.content or "image" not in (r.headers.get("content-type") or ""):
            raise HTTPException(status_code=502, detail="Could not fetch wallpaper")
        tmp = cached.with_suffix(f".{os.getpid()}.{id(r)}.tmp")
        tmp.write_bytes(r.content)
        tmp.replace(cached)
        # Keep disk wallpaper cache bounded (<= 160 files)
        try:
            files = sorted(WALLPAPER_CACHE_DIR.glob("*.img"), key=lambda p: p.stat().st_mtime)
            while len(files) > 160:
                files.pop(0).unlink(missing_ok=True)
        except Exception:
            pass
        mime = r.headers.get("content-type", "image/jpeg").split(";")[0]
        return FileResponse(
            path=str(cached),
            media_type=mime,
            headers={"Cache-Control": "public, max-age=604800"},
        )
    except HTTPException:
        raise
    except Exception as exc:
        raise HTTPException(status_code=502, detail=str(exc))


@app.get("/api/themes/custom-wallpaper")
def api_custom_wallpaper(path: str = Query(...)):
    p = Path(path)
    if not p.exists() or not p.is_file() or p.suffix.lower() not in (".png", ".jpg", ".jpeg", ".webp", ".gif"):
        raise HTTPException(status_code=404, detail="Wallpaper image not found")
    saved_custom = str((state_store.get().get("themeCustom") or {}).get("customPath") or "")
    extra = [Path(saved_custom)] if saved_custom else []
    if not _is_path_in_allowed_roots(p, extra_roots=extra):
        raise HTTPException(status_code=403, detail="Access outside allowed wallpaper path")
    mime = mimetypes.guess_type(str(p))[0] or "image/jpeg"
    return FileResponse(path=str(p), media_type=mime)


# Serve frontend assets
app.mount("/static", StaticFiles(directory=str(FRONTEND_DIR)), name="static")


@app.get("/favicon.ico")
def serve_favicon():
    for name in ("sora.ico", "spotube_vibe.ico"):
        ico = ASSETS_DIR / name
        if ico.exists():
            return FileResponse(str(ico), media_type="image/x-icon")
    raise HTTPException(status_code=404)


@app.get("/")
def serve_index():
    return FileResponse(
        str(FRONTEND_DIR / "index.html"),
        headers={"Cache-Control": "no-store, no-cache, must-revalidate"},
    )
