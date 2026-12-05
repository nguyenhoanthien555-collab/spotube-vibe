"""High-speed audio stream resolver, proactive prefetcher, disk cache, and downloader."""
from __future__ import annotations

import concurrent.futures
import os
import re
import threading
import time
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import certifi
import requests
import yt_dlp

# Respect environment SSL_CERT_FILE if present (e.g. corporate/local proxy)
_CA_FILE = os.environ.get("SSL_CERT_FILE")
if _CA_FILE and os.path.exists(_CA_FILE):
    certifi.where = lambda: _CA_FILE

# Ordered fastest -> most compatible clients
PLAYER_CLIENTS = [
    ["mediaconnect"],
    ["android_music"],
    ["android"],
    None,  # yt-dlp default fallback
]

MIME_MAP = {
    "webm": "audio/webm",
    "opus": "audio/webm",
    "m4a": "audio/mp4",
    "mp4": "audio/mp4",
    "mp3": "audio/mpeg",
    "ogg": "audio/ogg",
    "flac": "audio/flac",
    "wav": "audio/wav",
}


@dataclass
class StreamInfo:
    video_id: str
    url: str
    ext: str
    mime: str
    abr: float
    duration: int
    content_length: int
    http_headers: dict[str, str]
    resolved_at: float
    client_used: str


class AudioEngine:
    def __init__(self, cache_dir: Path, downloads_dir: Path, max_cache_mb: int = 1500) -> None:
        self.cache_dir = cache_dir
        self.downloads_dir = downloads_dir
        self.max_cache_mb = max_cache_mb
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        self.downloads_dir.mkdir(parents=True, exist_ok=True)

        self._url_cache: dict[str, StreamInfo] = {}
        self._locks_guard = threading.Lock()
        self._video_locks: dict[str, threading.Lock] = {}
        self._prefetch_state: dict[str, str] = {}  # video_id -> "queued"|"caching"|"ready"|"error"
        self._executor = concurrent.futures.ThreadPoolExecutor(max_workers=3, thread_name_prefix="prefetch")
        self._http = requests.Session()
        adapter = requests.adapters.HTTPAdapter(pool_connections=16, pool_maxsize=32)
        self._http.mount("https://", adapter)
        self._http.mount("http://", adapter)

    def _get_lock(self, video_id: str) -> threading.Lock:
        with self._locks_guard:
            lock = self._video_locks.get(video_id)
            if lock is None:
                lock = threading.Lock()
                self._video_locks[video_id] = lock
            return lock

    def get_cached_file(self, video_id: str) -> Path | None:
        safe = re.sub(r"[^a-zA-Z0-9_\-]", "", video_id)
        for ext in ("webm", "m4a", "mp4", "opus", "mp3"):
            p = self.cache_dir / f"{safe}.{ext}"
            if p.exists() and p.stat().st_size > 16384:
                return p
        return None

    def get_status(self, video_id: str) -> str:
        if self.get_cached_file(video_id) is not None:
            return "ready"
        st = self._prefetch_state.get(video_id)
        if st:
            return st
        info = self._url_cache.get(video_id)
        if info and (time.time() - info.resolved_at) < 10800:
            return "resolved"
        return "idle"

    def resolve_stream(self, video_id: str, force_refresh: bool = False) -> StreamInfo:
        """Resolve direct audio stream URL in ~0.8-1.0s with thread-safe deduplication."""
        now = time.time()
        if not force_refresh:
            cached = self._url_cache.get(video_id)
            if cached and (now - cached.resolved_at) < 10800:  # 3h TTL
                return cached

        lock = self._get_lock(video_id)
        with lock:
            if not force_refresh:
                cached = self._url_cache.get(video_id)
                if cached and (time.time() - cached.resolved_at) < 10800:
                    return cached

            last_err: Exception | None = None
            url_target = f"https://www.youtube.com/watch?v={video_id}"
            for client in PLAYER_CLIENTS:
                opts: dict[str, Any] = {
                    "format": "bestaudio[ext=webm]/bestaudio[ext=m4a]/bestaudio/best",
                    "quiet": True,
                    "no_warnings": True,
                    "skip_download": True,
                    "noplaylist": True,
                    "socket_timeout": 10,
                }
                if client is not None:
                    opts["extractor_args"] = {
                        "youtube": {"player_client": client, "skip": ["translated_subs", "hls", "dash"]}
                    }
                try:
                    with yt_dlp.YoutubeDL(opts) as ydl:
                        info = ydl.extract_info(url_target, download=False)
                    stream_url = info.get("url")
                    if not stream_url:
                        continue
                    ext = (info.get("ext") or "webm").lower()
                    mime = MIME_MAP.get(ext, "audio/webm")
                    hdrs = dict(info.get("http_headers") or {})
                    if "User-Agent" not in hdrs:
                        hdrs["User-Agent"] = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)"
                    si = StreamInfo(
                        video_id=video_id,
                        url=stream_url,
                        ext=ext,
                        mime=mime,
                        abr=float(info.get("abr") or 128.0),
                        duration=int(info.get("duration") or 0),
                        content_length=int(info.get("filesize") or info.get("filesize_approx") or 0),
                        http_headers=hdrs,
                        resolved_at=time.time(),
                        client_used=",".join(client) if client else "default",
                    )
                    self._url_cache[video_id] = si
                    return si
                except Exception as exc:
                    last_err = exc
                    continue

            raise RuntimeError(f"Could not resolve stream for {video_id}: {last_err}")

    def prefetch_tracks(self, video_ids: list[str]) -> dict[str, str]:
        """Proactively resolve and download upcoming tracks into local disk cache."""
        statuses: dict[str, str] = {}
        for vid in video_ids[:3]:
            if not vid:
                continue
            if self.get_cached_file(vid) is not None:
                self._prefetch_state[vid] = "ready"
                statuses[vid] = "ready"
                continue
            cur = self._prefetch_state.get(vid)
            if cur in ("queued", "caching"):
                statuses[vid] = cur
                continue
            self._prefetch_state[vid] = "queued"
            statuses[vid] = "queued"
            self._executor.submit(self._prefetch_worker, vid)
        return statuses

    def _download_chunked_range(self, si: StreamInfo, dest_part: Path, chunk_size: int = 2 * 1024 * 1024) -> int:
        """Download full audio at wire speed (20-40 MB/s) via HTTP Range chunks to avoid YouTube single-GET throttling."""
        total_written = 0
        offset = 0
        max_len = si.content_length if si.content_length > 0 else (30 * 1024 * 1024)
        with open(dest_part, "wb") as f:
            while offset < max_len:
                end = min(offset + chunk_size - 1, max_len - 1)
                hdrs = dict(si.http_headers)
                hdrs["Range"] = f"bytes={offset}-{end}"
                resp = self._http.get(si.url, headers=hdrs, timeout=(8, 15))
                if resp.status_code in (403, 410) and offset == 0:
                    resp.close()
                    raise PermissionError(f"HTTP {resp.status_code}")
                if resp.status_code == 416:
                    resp.close()
                    break
                if resp.status_code not in (200, 206):
                    code = resp.status_code
                    resp.close()
                    raise RuntimeError(f"Upstream HTTP {code}")
                data = resp.content
                cr = resp.headers.get("Content-Range", "")
                if "/" in cr:
                    try:
                        parsed_total = int(cr.split("/")[-1])
                        if parsed_total > 0:
                            max_len = parsed_total
                    except ValueError:
                        pass
                elif resp.status_code == 200:
                    f.write(data)
                    total_written += len(data)
                    resp.close()
                    break
                resp.close()
                if not data:
                    break
                f.write(data)
                total_written += len(data)
                offset += len(data)
                if len(data) < (end - (offset - len(data)) + 1):
                    break
        return total_written

    def _prefetch_worker(self, video_id: str) -> None:
        if self.get_cached_file(video_id) is not None:
            self._prefetch_state[video_id] = "ready"
            return
        self._prefetch_state[video_id] = "caching"
        try:
            si = self.resolve_stream(video_id)
            safe = re.sub(r"[^a-zA-Z0-9_\-]", "", video_id)
            part_path = self.cache_dir / f"{safe}.{si.ext}.part"
            final_path = self.cache_dir / f"{safe}.{si.ext}"
            if final_path.exists() and final_path.stat().st_size > 16384:
                self._prefetch_state[video_id] = "ready"
                return

            try:
                written = self._download_chunked_range(si, part_path)
            except PermissionError:
                si = self.resolve_stream(video_id, force_refresh=True)
                written = self._download_chunked_range(si, part_path)

            if part_path.exists() and written > 16384:
                part_path.replace(final_path)
                self._prefetch_state[video_id] = "ready"
                self._enforce_cache_limit()
            else:
                part_path.unlink(missing_ok=True)
                self._prefetch_state[video_id] = "error"
        except Exception:
            self._prefetch_state[video_id] = "error"

    def _enforce_cache_limit(self) -> None:
        limit_bytes = self.max_cache_mb * 1024 * 1024
        files = [p for p in self.cache_dir.glob("*.*") if not p.name.endswith(".part") and p.is_file()]
        total = sum(p.stat().st_size for p in files)
        if total <= limit_bytes:
            return
        files.sort(key=lambda p: p.stat().st_atime)
        for p in files:
            if total <= limit_bytes * 0.8:
                break
            sz = p.stat().st_size
            try:
                p.unlink()
                total -= sz
            except OSError:
                pass

    def cache_stats(self) -> dict[str, Any]:
        files = [p for p in self.cache_dir.glob("*.*") if not p.name.endswith(".part") and p.is_file()]
        total_bytes = sum(p.stat().st_size for p in files)
        return {
            "count": len(files),
            "sizeMb": round(total_bytes / (1024 * 1024), 2),
            "maxMb": self.max_cache_mb,
            "cacheDir": str(self.cache_dir),
        }

    def clear_cache(self) -> int:
        removed = 0
        for p in self.cache_dir.glob("*"):
            if p.is_file():
                try:
                    p.unlink()
                    removed += 1
                except OSError:
                    pass
        self._prefetch_state.clear()
        return removed

    def download_track(self, video_id: str, title: str, artist: str) -> Path:
        """Save audio track to Downloads folder (reuses disk cache instantly if already cached!)."""
        clean_name = re.sub(r'[<>:"/\\|?*]', "", f"{artist} - {title}").strip()[:140] or video_id
        cached = self.get_cached_file(video_id)
        if cached:
            dest = self.downloads_dir / f"{clean_name}{cached.suffix}"
            if not dest.exists():
                dest.write_bytes(cached.read_bytes())
            return dest

        si = self.resolve_stream(video_id)
        dest = self.downloads_dir / f"{clean_name}.{si.ext}"
        tmp = self.downloads_dir / f"{clean_name}.{si.ext}.part"
        self._download_chunked_range(si, tmp)
        tmp.replace(dest)
        return dest

    def list_downloads(self) -> list[dict[str, Any]]:
        out = []
        for p in sorted(self.downloads_dir.glob("*"), key=lambda x: x.stat().st_mtime, reverse=True):
            if p.is_file() and p.suffix.lower() in (".webm", ".m4a", ".mp3", ".opus", ".flac", ".ogg", ".wav"):
                stem = p.stem
                if " - " in stem:
                    artist, title = stem.split(" - ", 1)
                else:
                    artist, title = "Downloaded", stem
                out.append(
                    {
                        "id": f"local::{p}",
                        "title": title,
                        "artist": artist,
                        "album": "Downloads",
                        "duration": 0,
                        "thumbnail": "",
                        "source": "local",
                        "path": str(p),
                        "sizeMb": round(p.stat().st_size / (1024 * 1024), 2),
                    }
                )
        return out
