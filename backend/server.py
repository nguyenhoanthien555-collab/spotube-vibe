"""FastAPI backend for Spotube Vibe standalone desktop app."""
from __future__ import annotations

import json
import mimetypes
import os
import re
from pathlib import Path
from typing import Any

import requests
from fastapi import FastAPI, HTTPException, Query, Request
from fastapi.middleware.cors import CORSMiddleware
from fastapi.responses import FileResponse, JSONResponse, StreamingResponse
from fastapi.staticfiles import StaticFiles
from pydantic import BaseModel

from .app_state import AppState
from .audio_engine import MIME_MAP, AudioEngine
from .lyrics_service import LyricsService
from .spotube_sync import clear_ytmusic_cookies, save_ytmusic_cookies
from .updater import apply_update, check_for_updates, get_local_info
from .ytm_service import YTMService

ROOT_DIR = Path(__file__).resolve().parent.parent
FRONTEND_DIR = ROOT_DIR / "frontend"
ASSETS_DIR = ROOT_DIR / "assets"
DATA_DIR = ROOT_DIR / "data"
WALLPAPER_CACHE_DIR = DATA_DIR / "theme_wallpapers"
CACHE_DIR = DATA_DIR / "music_cache"
DOWNLOADS_DIR = Path.home() / "Music" / "Spotube"

app = FastAPI(title="Spotube Vibe Backend")
app.add_middleware(
    CORSMiddleware,
    allow_origins=["*"],
    allow_methods=["*"],
    allow_headers=["*"],
)

state_store = AppState(DATA_DIR)
ytm_service = YTMService()
ytm_service.prewarm_async()
audio_engine = AudioEngine(CACHE_DIR, DOWNLOADS_DIR)
lyrics_service = LyricsService(data_dir=DATA_DIR, ytm_service=ytm_service)


class PrefetchBody(BaseModel):
    ids: list[str]


class PrewarmBody(BaseModel):
    ids: list[str]
    mode: str = "resolve"


class DownloadBody(BaseModel):
    id: str
    title: str
    artist: str


class RateBody(BaseModel):
    id: str
    liked: bool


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
            ytm_service = new_ytm
            lyrics_service = _ls_mod.LyricsService(data_dir=DATA_DIR, ytm_service=ytm_service)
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
async def update_state(req: Request) -> dict[str, Any]:
    body = await req.json()
    return state_store.update(body)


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
    try:
        return {
            "sections": ytm_service.get_home(limit=12, force_refresh=bool(refresh)),
            "authenticated": ytm_service.is_authenticated,
        }
    except Exception as exc:
        return {"sections": [], "authenticated": ytm_service.is_authenticated, "error": str(exc)}


@app.get("/api/search")
def api_search(q: str = Query(""), filter: str = Query("songs")) -> dict[str, Any]:
    try:
        return {"items": ytm_service.search(q, filter_type=filter, limit=25)}
    except Exception as exc:
        return {"items": [], "error": str(exc)}


@app.get("/api/library/playlists")
def api_lib_playlists() -> dict[str, Any]:
    try:
        return {"items": ytm_service.get_library_playlists(), "authenticated": ytm_service.is_authenticated}
    except Exception as exc:
        return {"items": [], "authenticated": ytm_service.is_authenticated, "error": str(exc)}


@app.get("/api/library/liked")
def api_lib_liked() -> dict[str, Any]:
    try:
        return ytm_service.get_liked_songs(limit=120)
    except Exception as exc:
        return {"title": "Liked Songs", "subtitle": "Error", "thumbnail": "", "tracks": [], "error": str(exc)}


@app.get("/api/library/albums")
def api_lib_albums() -> dict[str, Any]:
    try:
        return {"items": ytm_service.get_library_albums(), "authenticated": ytm_service.is_authenticated}
    except Exception as exc:
        return {"items": [], "authenticated": ytm_service.is_authenticated, "error": str(exc)}


@app.get("/api/library/artists")
def api_lib_artists() -> dict[str, Any]:
    try:
        return {"items": ytm_service.get_library_artists(), "authenticated": ytm_service.is_authenticated}
    except Exception as exc:
        return {"items": [], "authenticated": ytm_service.is_authenticated, "error": str(exc)}


@app.get("/api/playlist/{playlist_id}")
def api_playlist(playlist_id: str) -> dict[str, Any]:
    return ytm_service.get_playlist(playlist_id)


@app.get("/api/album/{browse_id}")
def api_album(browse_id: str) -> dict[str, Any]:
    return ytm_service.get_album(browse_id)


@app.get("/api/artist/{channel_id}")
def api_artist(channel_id: str) -> dict[str, Any]:
    return ytm_service.get_artist(channel_id)


@app.get("/api/radio/{video_id}")
def api_radio(
    video_id: str,
    limit: int = Query(18),
    mode: str = Query("radio"),
    title: str = Query(""),
    artist: str = Query(""),
) -> dict[str, Any]:
    try:
        if mode == "hybrid":
            return {"tracks": ytm_service.get_hybrid_radio(video_id, title=title, artist=artist, limit=limit)}
        return {"tracks": ytm_service.get_radio_tracks(video_id, limit=limit)}
    except Exception as exc:
        return {"tracks": [], "error": str(exc)}


@app.post("/api/rate")
def api_rate(body: RateBody) -> dict[str, Any]:
    st = state_store.get()
    liked = set(st.get("likedIds") or [])
    if body.liked:
        liked.add(body.id)
    else:
        liked.discard(body.id)
    state_store.update({"likedIds": list(liked)})
    remote_ok = ytm_service.rate_song(body.id, "LIKE" if body.liked else "INDIFFERENT")
    return {"ok": True, "liked": body.liked, "remoteSynced": remote_ok}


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
def api_stream(video_id: str, request: Request, refresh: int = Query(0)):
    """Serve cached audio instantly (0-5ms), RAM head-chunk (<10ms), or fast unthrottled Range windows."""
    if not refresh:
        cached = audio_engine.get_cached_file(video_id)
        if cached is not None:
            ext = cached.suffix.lstrip(".").lower()
            media_type = MIME_MAP.get(ext, "audio/webm")
            return FileResponse(
                path=str(cached),
                media_type=media_type,
                headers={"X-Spotube-Cache": "HIT"},
            )

    try:
        si = audio_engine.resolve_stream(video_id, force_refresh=bool(refresh))
    except Exception as exc:
        raise HTTPException(status_code=502, detail=str(exc))

    # Background cache ONLY after serving or if not already in head-cache race
    audio_engine.prefetch_tracks([video_id])

    head = None if refresh else audio_engine.get_head_chunk(video_id)
    total_len = (head[1] if head and head[1] > 0 else si.content_length)
    range_header = request.headers.get("range")
    start = 0
    end: int | None = None
    is_partial = False

    if range_header and range_header.startswith("bytes="):
        is_partial = True
        spec = range_header[6:].split(",")[0].strip()
        parts = spec.split("-", 1)
        if parts[0]:
            start = max(0, int(parts[0]))
            if len(parts) > 1 and parts[1]:
                end = int(parts[1])
        elif len(parts) > 1 and parts[1] and total_len > 0:
            # Suffix range bytes=-N
            suffix = int(parts[1])
            start = max(0, total_len - suffix)
            end = total_len - 1

    if total_len > 0:
        if end is None or end >= total_len:
            end = total_len - 1
        if start >= total_len:
            raise HTTPException(status_code=416, detail="Requested Range Not Satisfiable")

    out_headers: dict[str, str] = {
        "Accept-Ranges": "bytes",
        "X-Spotube-Cache": "HEAD-HIT" if (head is not None and start < len(head[0])) else "MISS",
        "X-Spotube-Client": si.client_used,
        "X-Spotube-Bitrate": str(int(si.abr)),
    }
    status_code = 206 if is_partial else 200
    if total_len > 0 and end is not None:
        out_headers["Content-Length"] = str(end - start + 1)
        if is_partial:
            out_headers["Content-Range"] = f"bytes {start}-{end}/{total_len}"
    elif is_partial:
        # Upstream unknown total_len fallback: probe first Range window directly
        status_code = 206

    return StreamingResponse(
        audio_engine.iter_range_windows(si, start, end),
        status_code=status_code,
        media_type=si.mime,
        headers=out_headers,
    )


@app.get("/api/local-stream")
def api_local_stream(path: str = Query(...)):
    p = Path(path)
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
    return {"tracks": audio_engine.list_downloads(), "folder": str(DOWNLOADS_DIR)}


@app.post("/api/download")
def api_download(body: DownloadBody) -> dict[str, Any]:
    try:
        dest = audio_engine.download_track(body.id, body.title, body.artist)
        return {"ok": True, "path": str(dest), "filename": dest.name}
    except Exception as exc:
        raise HTTPException(status_code=500, detail=str(exc))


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
        tmp = cached.with_suffix(".tmp")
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
    mime = mimetypes.guess_type(str(p))[0] or "image/jpeg"
    return FileResponse(path=str(p), media_type=mime)


# Serve frontend assets
app.mount("/static", StaticFiles(directory=str(FRONTEND_DIR)), name="static")


@app.get("/")
def serve_index():
    return FileResponse(
        str(FRONTEND_DIR / "index.html"),
        headers={"Cache-Control": "no-store, no-cache, must-revalidate"},
    )
