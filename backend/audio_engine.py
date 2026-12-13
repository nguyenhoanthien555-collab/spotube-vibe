"""High-speed audio stream resolver, proactive prefetcher, disk cache, and downloader."""
from __future__ import annotations

import concurrent.futures
import json
import os
import re
import threading
import time
import uuid
from collections import OrderedDict
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterator
from urllib.parse import quote

import certifi
import requests
import yt_dlp
from mutagen import File as MutagenFile
from mutagen.id3 import APIC, ID3, TALB, TIT2, TPE1
from mutagen.mp4 import MP4, MP4Cover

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


class _NullYdlLogger:
    """Suppress expected yt-dlp client fallback chatter from filling sora.log."""

    def debug(self, msg: str) -> None:
        pass

    def warning(self, msg: str) -> None:
        pass

    def error(self, msg: str) -> None:
        pass


_NULL_YDL_LOGGER = _NullYdlLogger()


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
    audio_format: str | None = None


HEAD_CHUNK_BYTES = 512 * 1024  # 512 KB (~30s of 135kbps audio, fetches in ~60ms)
MAX_HEAD_CACHE_ITEMS = 32


def _stream_key(video_id: str, audio_format: str | None) -> str:
    return f"{video_id}:{audio_format}" if audio_format else video_id


class AudioEngine:
    def __init__(self, cache_dir: Path, downloads_dir: Path, max_cache_mb: int = 1500) -> None:
        self.cache_dir = cache_dir
        self.downloads_dir = downloads_dir
        self.max_cache_mb = max_cache_mb
        self.cache_dir.mkdir(parents=True, exist_ok=True)
        self.downloads_dir.mkdir(parents=True, exist_ok=True)

        self._url_cache: dict[str, StreamInfo] = {}
        self._head_cache: OrderedDict[str, tuple[bytes, int, StreamInfo]] = OrderedDict()
        self._head_lock = threading.Lock()
        self._locks_guard = threading.Lock()
        self._video_locks: dict[str, threading.Lock] = {}
        self._tls = threading.local()
        self._stats_lock = threading.Lock()
        self._stats_cache: tuple[float, dict[str, Any]] | None = None
        self._prefetch_state: dict[str, str] = {}  # video_id -> "queued"|"caching"|"ready"|"error"
        self._prewarm_inflight: set[str] = set()
        self._executor = concurrent.futures.ThreadPoolExecutor(max_workers=4, thread_name_prefix="prefetch")
        self._prewarm_executor = concurrent.futures.ThreadPoolExecutor(max_workers=4, thread_name_prefix="prewarm")
        self._dl_executor = concurrent.futures.ThreadPoolExecutor(max_workers=2, thread_name_prefix="batch-dl")
        self._http = requests.Session()
        adapter = requests.adapters.HTTPAdapter(pool_connections=20, pool_maxsize=40)
        self._http.mount("https://", adapter)
        self._http.mount("http://", adapter)

        self._meta_index_path = self.cache_dir / "cache_index.json"
        self._meta_lock = threading.RLock()
        self._cache_meta: dict[str, dict[str, Any]] = self._load_cache_index()
        self._jobs_lock = threading.RLock()
        self._dl_jobs: dict[str, dict[str, Any]] = {}

    def _get_ydl(self, client: list[str] | None, audio_format: str | None = None) -> yt_dlp.YoutubeDL:
        pool = getattr(self._tls, "ydl_pool", None)
        if pool is None:
            pool = {}
            self._tls.ydl_pool = pool
        key = _stream_key(",".join(client) if client else "default", audio_format)
        ydl = pool.get(key)
        if ydl is None:
            opts: dict[str, Any] = {
                "format": (
                    "bestaudio[ext=m4a]" if audio_format == "m4a"
                    else "bestaudio[ext=webm]/bestaudio[ext=m4a]/bestaudio/best"
                ),
                "quiet": True,
                "no_warnings": True,
                "logger": _NULL_YDL_LOGGER,
                "skip_download": True,
                "noplaylist": True,
                "socket_timeout": 8,
            }
            if client is not None:
                opts["extractor_args"] = {
                    "youtube": {"player_client": client, "skip": ["translated_subs", "hls", "dash"]}
                }
            ydl = yt_dlp.YoutubeDL(opts)
            pool[key] = ydl
        return ydl

    def _get_lock(self, video_id: str) -> threading.Lock:
        with self._locks_guard:
            lock = self._video_locks.get(video_id)
            if lock is None:
                lock = threading.Lock()
                self._video_locks[video_id] = lock
            return lock

    def get_cached_file(self, video_id: str, audio_format: str | None = None) -> Path | None:
        safe = re.sub(r"[^a-zA-Z0-9_\-]", "", video_id)
        extensions = ("m4a",) if audio_format == "m4a" else ("webm", "m4a", "mp4", "opus", "mp3")
        for ext in extensions:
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
        with self._head_lock:
            if video_id in self._head_cache:
                return "warm"
        info = self._url_cache.get(video_id)
        if info and (time.time() - info.resolved_at) < 10800:
            return "resolved"
        return "idle"

    def get_head_chunk(self, video_id: str, audio_format: str | None = None) -> tuple[bytes, int, StreamInfo] | None:
        key = _stream_key(video_id, audio_format)
        with self._head_lock:
            hit = self._head_cache.get(key)
            if hit is None:
                return None
            if (time.time() - hit[2].resolved_at) >= 10800:
                self._head_cache.pop(key, None)
                return None
            self._head_cache.move_to_end(key)
            return hit

    def _put_head_chunk(self, video_id: str, data: bytes, total_len: int, si: StreamInfo) -> None:
        if not data:
            return
        key = _stream_key(video_id, si.audio_format)
        with self._head_lock:
            self._head_cache[key] = (data, total_len, si)
            self._head_cache.move_to_end(key)
            while len(self._head_cache) > MAX_HEAD_CACHE_ITEMS:
                self._head_cache.popitem(last=False)

    def resolve_stream(
        self, video_id: str, force_refresh: bool = False, audio_format: str | None = None,
    ) -> StreamInfo:
        """Resolve direct audio stream URL using pooled YoutubeDL instances with thread-safe deduplication."""
        now = time.time()
        key = _stream_key(video_id, audio_format)
        if not force_refresh:
            cached = self._url_cache.get(key)
            if cached and (now - cached.resolved_at) < 10800:  # 3h TTL
                return cached

        lock = self._get_lock(key)
        with lock:
            if not force_refresh:
                cached = self._url_cache.get(key)
                if cached and (time.time() - cached.resolved_at) < 10800:
                    return cached

            last_err: Exception | None = None
            url_target = f"https://www.youtube.com/watch?v={video_id}"
            for client in PLAYER_CLIENTS:
                ydl = self._get_ydl(client, audio_format)
                try:
                    info = ydl.extract_info(url_target, download=False)
                    stream_url = info.get("url")
                    if not stream_url:
                        continue
                    ext = (info.get("ext") or "webm").lower()
                    if audio_format is not None and ext != audio_format:
                        continue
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
                        content_length=int(info.get("filesize") or 0),
                        http_headers=hdrs,
                        resolved_at=time.time(),
                        client_used=",".join(client) if client else "default",
                        audio_format=audio_format,
                    )
                    self._url_cache[key] = si
                    return si
                except Exception as exc:
                    last_err = exc
                    continue

            raise RuntimeError(f"Could not resolve stream for {video_id}: {last_err}")

    def prewarm_tracks(self, video_ids: list[str], mode: str = "resolve") -> dict[str, str]:
        """Fast non-blocking prewarm for tracks outside the queue (Search, Home, Playlists).
        mode='resolve': resolves stream URLs in parallel (0 MB disk/RAM).
        mode='head': resolves stream URL + fetches first 512 KB into RAM for <10ms cold start on click.
        """
        statuses: dict[str, str] = {}
        clean = [v for v in video_ids[:4] if v and not v.startswith("local::")]
        for vid in clean:
            if self.get_cached_file(vid) is not None:
                statuses[vid] = "ready"
                continue
            if mode == "head" and self.get_head_chunk(vid) is not None:
                statuses[vid] = "warm"
                continue
            if mode == "resolve" and vid in self._url_cache and (time.time() - self._url_cache[vid].resolved_at) < 10800:
                statuses[vid] = "resolved"
                continue
            key = f"{mode}:{vid}"
            with self._head_lock:
                if key in self._prewarm_inflight:
                    statuses[vid] = "warming"
                    continue
                self._prewarm_inflight.add(key)
            statuses[vid] = "warming"
            self._prewarm_executor.submit(self._prewarm_worker, vid, mode, key)
        return statuses

    def _prewarm_worker(self, video_id: str, mode: str, inflight_key: str) -> None:
        try:
            si = self.resolve_stream(video_id)
            if mode == "head" and self.get_head_chunk(video_id) is None and self.get_cached_file(video_id) is None:
                hdrs = dict(si.http_headers)
                end_b = min(HEAD_CHUNK_BYTES - 1, si.content_length - 1) if si.content_length > 0 else (HEAD_CHUNK_BYTES - 1)
                hdrs["Range"] = f"bytes=0-{end_b}"
                resp = self._http.get(si.url, headers=hdrs, timeout=(5, 10))
                if resp.status_code in (403, 410):
                    resp.close()
                    si = self.resolve_stream(video_id, force_refresh=True)
                    hdrs = dict(si.http_headers)
                    hdrs["Range"] = f"bytes=0-{end_b}"
                    resp = self._http.get(si.url, headers=hdrs, timeout=(5, 10))
                if resp.status_code in (200, 206):
                    total_len = si.content_length
                    cr = resp.headers.get("Content-Range", "")
                    if "/" in cr:
                        try:
                            total_len = int(cr.split("/")[-1])
                        except ValueError:
                            pass
                    elif resp.status_code == 200:
                        total_len = len(resp.content)
                    if total_len > 0 and si.content_length <= 0:
                        si.content_length = total_len
                    self._put_head_chunk(video_id, resp.content, total_len or len(resp.content), si)
                resp.close()
        except Exception:
            pass
        finally:
            with self._head_lock:
                self._prewarm_inflight.discard(inflight_key)

    def iter_range_windows(
        self,
        si: StreamInfo,
        start: int,
        end: int | None,
        window_size: int = 1572864,
        use_head: bool = True,
    ) -> Iterator[bytes]:
        """Yield bytes from [start..end] using chunked Range requests (immune to YouTube single-GET throttling)."""
        orig_si = si
        offset = start
        target_end = end if end is not None else (si.content_length - 1 if si.content_length > 0 else None)

        # Serve from RAM head chunk immediately if range starts inside [0..len(head))
        head = self.get_head_chunk(si.video_id, si.audio_format) if use_head else None
        if head is not None and offset < len(head[0]):
            head_bytes, head_total, _ = head
            if target_end is None and head_total > 0:
                target_end = head_total - 1
            slice_end = len(head_bytes) if target_end is None else min(len(head_bytes), target_end + 1)
            if slice_end > offset:
                yield head_bytes[offset:slice_end]
                offset = slice_end
                if target_end is not None and offset > target_end:
                    return

        while target_end is None or offset <= target_end:
            win_end = offset + window_size - 1
            if target_end is not None:
                win_end = min(win_end, target_end)
            hdrs = dict(si.http_headers)
            hdrs["Range"] = f"bytes={offset}-{win_end}"
            resp = None
            for attempt in range(2):
                try:
                    resp = self._http.get(si.url, headers=hdrs, stream=True, timeout=(6, 15))
                    if resp.status_code in (403, 410) and attempt == 0:
                        resp.close()
                        resp = None
                        si = self.resolve_stream(si.video_id, force_refresh=True, audio_format=si.audio_format)
                        hdrs = dict(si.http_headers)
                        hdrs["Range"] = f"bytes={offset}-{win_end}"
                        continue
                    break
                except requests.RequestException:
                    if resp is not None:
                        try:
                            resp.close()
                        except Exception:
                            pass
                        resp = None
                    if attempt == 0:
                        si = self.resolve_stream(si.video_id, force_refresh=True, audio_format=si.audio_format)
                        hdrs = dict(si.http_headers)
                        hdrs["Range"] = f"bytes={offset}-{win_end}"
                    else:
                        return
            if resp is None:
                break
            if resp.status_code == 416:
                resp.close()
                break
            if resp.status_code not in (200, 206):
                resp.close()
                break
            cr = resp.headers.get("Content-Range", "")
            if "/" in cr:
                try:
                    parsed_total = int(cr.split("/")[-1])
                    if parsed_total > 0:
                        if si.content_length <= 0:
                            si.content_length = parsed_total
                        if orig_si.content_length <= 0:
                            orig_si.content_length = parsed_total
                            orig_si.mime = si.mime
                            orig_si.abr = si.abr
                            orig_si.client_used = si.client_used
                        if target_end is None or target_end >= parsed_total:
                            target_end = parsed_total - 1
                except ValueError:
                    pass
            got = 0
            first_capture = bytearray() if offset == 0 and not head else None
            try:
                for chunk in resp.iter_content(chunk_size=65536):
                    if not chunk:
                        continue
                    got += len(chunk)
                    if first_capture is not None and len(first_capture) < HEAD_CHUNK_BYTES:
                        first_capture.extend(chunk)
                    yield chunk
            finally:
                resp.close()
            if first_capture and len(first_capture) >= 16384:
                self._put_head_chunk(
                    si.video_id,
                    bytes(first_capture[:HEAD_CHUNK_BYTES]),
                    si.content_length or (target_end + 1 if target_end is not None else 0),
                    si,
                )
            if got == 0:
                break
            offset += got
            if target_end is None and got < window_size:
                break

    def open_range(
        self, si: StreamInfo, start: int, end: int | None, *, use_head: bool = True,
    ) -> Iterator[bytes]:
        """Start reading the upstream before the HTTP response commits its status and length."""
        stream = self.iter_range_windows(si, start, end, use_head=use_head)
        first = next(stream, None)
        if not first:
            raise OSError("Nguồn nhạc không trả dữ liệu âm thanh")

        def body() -> Iterator[bytes]:
            yield first
            yield from stream

        return body()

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
                self._invalidate_stats_cache()
                self._enforce_cache_limit()
            else:
                part_path.unlink(missing_ok=True)
                self._prefetch_state[video_id] = "error"
        except Exception:
            self._prefetch_state[video_id] = "error"

    def _load_cache_index(self) -> dict[str, dict[str, Any]]:
        if self._meta_index_path.exists():
            try:
                raw = json.loads(self._meta_index_path.read_text(encoding="utf-8"))
                if isinstance(raw, dict):
                    return raw
            except Exception:
                pass
        return {}

    def _save_cache_index_locked(self) -> None:
        try:
            tmp = self._meta_index_path.with_suffix(".tmp")
            tmp.write_text(json.dumps(self._cache_meta, ensure_ascii=False, indent=2), encoding="utf-8")
            tmp.replace(self._meta_index_path)
        except Exception:
            pass

    def register_track_meta(self, tracks: list[dict[str, Any]]) -> None:
        """Record track metadata so offline mode can browse & play all cached tracks in music_cache."""
        changed = False
        now = int(time.time())
        with self._meta_lock:
            for tr in tracks or []:
                tid = str(tr.get("id") or "").strip()
                if not tid or tid.startswith("local::"):
                    continue
                title = str(tr.get("title") or "").strip()
                if not title:
                    continue
                prev = self._cache_meta.get(tid)
                entry = {
                    "id": tid,
                    "title": title,
                    "artist": str(tr.get("artist") or "Unknown Artist"),
                    "album": str(tr.get("album") or ""),
                    "duration": int(tr.get("duration") or 0),
                    "thumbnail": str(tr.get("thumbnail") or ""),
                    "source": str(tr.get("source") or "ytm"),
                    "updatedAt": now,
                }
                if prev != entry:
                    self._cache_meta[tid] = entry
                    changed = True
            if changed:
                self._save_cache_index_locked()

    def list_offline_cached(self, fallback_tracks: list[dict[str, Any]] | None = None) -> list[dict[str, Any]]:
        """List all complete cached audio files in data/music_cache playable completely offline."""
        fallback_map: dict[str, dict[str, Any]] = {}
        for tr in fallback_tracks or []:
            tid = str(tr.get("id") or "")
            if tid and tid not in fallback_map:
                fallback_map[tid] = tr

        out: list[dict[str, Any]] = []
        seen: set[str] = set()
        files = sorted(
            [p for p in self.cache_dir.glob("*.*") if p.is_file() and not p.name.endswith((".part", ".json", ".tmp"))],
            key=lambda x: x.stat().st_mtime,
            reverse=True,
        )
        with self._meta_lock:
            for p in files:
                if p.suffix.lower() not in (".webm", ".m4a", ".mp4", ".opus", ".mp3"):
                    continue
                if p.stat().st_size <= 16384:
                    continue
                vid = p.stem
                if vid in seen:
                    continue
                seen.add(vid)
                meta = self._cache_meta.get(vid) or fallback_map.get(vid) or {}
                out.append(
                    {
                        "id": vid,
                        "title": meta.get("title") or f"Cached Track ({vid})",
                        "artist": meta.get("artist") or "Offline Cache",
                        "album": meta.get("album") or "Music Cache",
                        "duration": int(meta.get("duration") or 0),
                        "thumbnail": meta.get("thumbnail") or f"https://i.ytimg.com/vi/{vid}/hqdefault.jpg",
                        "source": "ytm",
                        "offlineCached": True,
                        "ext": p.suffix.lstrip("."),
                        "sizeMb": round(p.stat().st_size / (1024 * 1024), 2),
                    }
                )
        return out

    def _invalidate_stats_cache(self) -> None:
        with self._stats_lock:
            self._stats_cache = None

    def _enforce_cache_limit(self) -> None:
        limit_bytes = self.max_cache_mb * 1024 * 1024
        files = [p for p in self.cache_dir.glob("*.*") if not p.name.endswith((".part", ".json", ".tmp")) and p.is_file()]
        total = sum(p.stat().st_size for p in files)
        if total <= limit_bytes:
            return
        files.sort(key=lambda p: p.stat().st_atime)
        removed_any = False
        for p in files:
            if total <= limit_bytes * 0.8:
                break
            sz = p.stat().st_size
            try:
                p.unlink()
                total -= sz
                removed_any = True
            except OSError:
                pass
        if removed_any:
            self._invalidate_stats_cache()

    def cache_stats(self) -> dict[str, Any]:
        now = time.monotonic()
        with self._stats_lock:
            if self._stats_cache is not None and (now - self._stats_cache[0]) < 4.0:
                return dict(self._stats_cache[1])
        files = [p for p in self.cache_dir.glob("*.*") if not p.name.endswith((".part", ".json", ".tmp")) and p.is_file()]
        total_bytes = sum(p.stat().st_size for p in files)
        res = {
            "count": len(files),
            "sizeMb": round(total_bytes / (1024 * 1024), 2),
            "maxMb": self.max_cache_mb,
            "cacheDir": str(self.cache_dir),
        }
        with self._stats_lock:
            self._stats_cache = (time.monotonic(), res)
        return dict(res)

    def clear_cache(self) -> int:
        removed = 0
        for p in self.cache_dir.glob("*"):
            if p.is_file() and p.name != self._meta_index_path.name:
                try:
                    p.unlink()
                    removed += 1
                except OSError:
                    pass
        self._prefetch_state.clear()
        self._invalidate_stats_cache()
        return removed

    def _resolve_m4a_preferred(self, video_id: str) -> StreamInfo:
        """Prefer M4A (MP4 container) for downloads so mutagen can embed full Title/Artist/Album + Cover Art."""
        url_target = f"https://www.youtube.com/watch?v={video_id}"
        for client in (["android_music"], ["mediaconnect"], None):
            opts: dict[str, Any] = {
                "format": "bestaudio[ext=m4a]/bestaudio[ext=mp4]/bestaudio[ext=webm]/bestaudio/best",
                "quiet": True,
                "no_warnings": True,
                "logger": _NULL_YDL_LOGGER,
                "skip_download": True,
                "noplaylist": True,
                "socket_timeout": 8,
            }
            if client is not None:
                opts["extractor_args"] = {"youtube": {"player_client": client, "skip": ["translated_subs", "hls", "dash"]}}
            try:
                with yt_dlp.YoutubeDL(opts) as ydl:
                    info = ydl.extract_info(url_target, download=False)
                stream_url = info.get("url")
                if not stream_url:
                    continue
                ext = (info.get("ext") or "m4a").lower()
                mime = MIME_MAP.get(ext, "audio/mp4")
                hdrs = dict(info.get("http_headers") or {})
                hdrs.setdefault("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
                return StreamInfo(
                    video_id=video_id,
                    url=stream_url,
                    ext=ext,
                    mime=mime,
                    abr=float(info.get("abr") or 128.0),
                    duration=int(info.get("duration") or 0),
                    content_length=int(info.get("filesize") or 0),
                    http_headers=hdrs,
                    resolved_at=time.time(),
                    client_used=",".join(client) if client else "default",
                )
            except Exception:
                continue
        return self.resolve_stream(video_id)

    def _embed_tags_and_cover(
        self,
        file_path: Path,
        title: str,
        artist: str,
        album: str = "",
        thumbnail_url: str = "",
        video_id: str = "",
    ) -> bool:
        """Embed Title/Artist/Album tags and high-res album cover art using mutagen."""
        ext = file_path.suffix.lower()
        cover_bytes: bytes | None = None
        cover_mime = "image/jpeg"
        urls = []
        if thumbnail_url and thumbnail_url.startswith("http"):
            urls.append(thumbnail_url)
        if video_id and not video_id.startswith("local::"):
            urls.append(f"https://i.ytimg.com/vi/{video_id}/hqdefault.jpg")
        for u in urls:
            try:
                r = self._http.get(u, timeout=(4, 8))
                if r.status_code == 200 and len(r.content) > 1024:
                    cover_bytes = r.content
                    ct = (r.headers.get("content-type") or "").lower()
                    if "png" in ct or cover_bytes[:4] == b"\x89PNG":
                        cover_mime = "image/png"
                    break
            except Exception:
                continue

        try:
            if ext in (".m4a", ".mp4"):
                audio = MP4(str(file_path))
                audio["\xa9nam"] = [title]
                audio["\xa9ART"] = [artist]
                if album:
                    audio["\xa9alb"] = [album]
                if cover_bytes:
                    fmt = MP4Cover.FORMAT_PNG if cover_mime == "image/png" else MP4Cover.FORMAT_JPEG
                    audio["covr"] = [MP4Cover(cover_bytes, imageformat=fmt)]
                audio.save()
                return True
            if ext == ".mp3":
                try:
                    tags = ID3(str(file_path))
                except Exception:
                    tags = ID3()
                tags.add(TIT2(encoding=3, text=title))
                tags.add(TPE1(encoding=3, text=artist))
                if album:
                    tags.add(TALB(encoding=3, text=album))
                if cover_bytes:
                    tags.add(APIC(encoding=3, mime=cover_mime, type=3, desc="Cover", data=cover_bytes))
                tags.save(str(file_path))
                return True
        except Exception:
            pass
        return False

    def download_track(
        self,
        video_id: str,
        title: str,
        artist: str,
        album: str = "",
        thumbnail: str = "",
        dest_dir: Path | None = None,
    ) -> Path:
        """Save audio track to Downloads folder and embed full metadata tags & cover art via mutagen."""
        target_dir = dest_dir or self.downloads_dir
        target_dir.mkdir(parents=True, exist_ok=True)
        clean_name = re.sub(r'[<>:"/\\|?*]', "", f"{artist} - {title}").strip()[:140] or video_id

        # Reuse cached m4a directly if available; otherwise resolve M4A preferred for mutagen cover support
        cached = self.get_cached_file(video_id)
        if cached and cached.suffix.lower() in (".m4a", ".mp4", ".mp3"):
            dest = target_dir / f"{clean_name}{cached.suffix}"
            if not dest.exists():
                dest.write_bytes(cached.read_bytes())
            self._embed_tags_and_cover(dest, title, artist, album=album, thumbnail_url=thumbnail, video_id=video_id)
            return dest

        si = self._resolve_m4a_preferred(video_id)
        dest = target_dir / f"{clean_name}.{si.ext}"
        tmp = target_dir / f"{clean_name}.{si.ext}.part"
        try:
            self._download_chunked_range(si, tmp)
            tmp.replace(dest)
        except Exception:
            tmp.unlink(missing_ok=True)
            if cached:
                dest = target_dir / f"{clean_name}{cached.suffix}"
                dest.write_bytes(cached.read_bytes())
            else:
                raise
        self._embed_tags_and_cover(dest, title, artist, album=album, thumbnail_url=thumbnail, video_id=video_id)
        return dest

    def start_batch_download(self, name: str, tracks: list[dict[str, Any]]) -> dict[str, Any]:
        """Queue a background playlist/album batch download with real-time progress tracking."""
        clean_tracks = [t for t in (tracks or []) if t.get("id") and not str(t.get("id")).startswith("local::")]
        job_id = f"dl_{uuid.uuid4().hex[:8]}"
        safe_folder = re.sub(r'[<>:"/\\|?*]', "", (name or "Playlist").strip())[:80] or "Playlist"
        dest_dir = self.downloads_dir / safe_folder
        job = {
            "id": job_id,
            "name": name or "Playlist",
            "folder": str(dest_dir),
            "total": len(clean_tracks),
            "done": 0,
            "failed": 0,
            "currentTitle": "",
            "status": "running" if clean_tracks else "done",  # running | done | cancelled
            "cancelled": False,
            "startedAt": int(time.time()),
            "finishedAt": 0 if clean_tracks else int(time.time()),
        }
        with self._jobs_lock:
            self._dl_jobs[job_id] = job
            # Keep only last 12 jobs in memory
            if len(self._dl_jobs) > 12:
                oldest = sorted(self._dl_jobs.keys(), key=lambda k: self._dl_jobs[k]["startedAt"])[:-12]
                for k in oldest:
                    if self._dl_jobs[k]["status"] != "running":
                        self._dl_jobs.pop(k, None)

        if clean_tracks:
            self._dl_executor.submit(self._run_batch_job, job_id, dest_dir, clean_tracks)
        return dict(job)

    def _run_batch_job(self, job_id: str, dest_dir: Path, tracks: list[dict[str, Any]]) -> None:
        dest_dir.mkdir(parents=True, exist_ok=True)
        for tr in tracks:
            with self._jobs_lock:
                job = self._dl_jobs.get(job_id)
                if not job or job["cancelled"]:
                    if job:
                        job["status"] = "cancelled"
                        job["finishedAt"] = int(time.time())
                    return
                job["currentTitle"] = str(tr.get("title") or "")
            try:
                self.download_track(
                    video_id=str(tr["id"]),
                    title=str(tr.get("title") or tr["id"]),
                    artist=str(tr.get("artist") or "Unknown"),
                    album=str(tr.get("album") or job["name"]),
                    thumbnail=str(tr.get("thumbnail") or ""),
                    dest_dir=dest_dir,
                )
            except Exception:
                with self._jobs_lock:
                    if job_id in self._dl_jobs:
                        self._dl_jobs[job_id]["failed"] += 1
            with self._jobs_lock:
                if job_id in self._dl_jobs:
                    self._dl_jobs[job_id]["done"] += 1
        with self._jobs_lock:
            if job_id in self._dl_jobs and not self._dl_jobs[job_id]["cancelled"]:
                self._dl_jobs[job_id]["status"] = "done"
                self._dl_jobs[job_id]["currentTitle"] = ""
                self._dl_jobs[job_id]["finishedAt"] = int(time.time())

    def get_download_jobs(self) -> list[dict[str, Any]]:
        with self._jobs_lock:
            return [dict(j) for j in sorted(self._dl_jobs.values(), key=lambda x: x["startedAt"], reverse=True)]

    def cancel_download_job(self, job_id: str) -> bool:
        with self._jobs_lock:
            job = self._dl_jobs.get(job_id)
            if not job:
                return False
            job["cancelled"] = True
            if job["status"] == "running":
                job["status"] = "cancelled"
                job["finishedAt"] = int(time.time())
            return True

    def list_downloads(self) -> list[dict[str, Any]]:
        from .app_state import extract_local_cover

        out = []
        scan_roots = [self.downloads_dir]
        legacy_dir = Path.home() / "Music" / "Spotube"
        if legacy_dir.exists() and legacy_dir.resolve() != self.downloads_dir.resolve():
            scan_roots.append(legacy_dir)
        audio_files = []
        for root in scan_roots:
            if root.exists():
                audio_files.extend(
                    p
                    for p in root.rglob("*")
                    if p.is_file() and p.suffix.lower() in (".webm", ".m4a", ".mp3", ".opus", ".flac", ".ogg", ".wav")
                )
        for p in sorted(audio_files, key=lambda x: x.stat().st_mtime, reverse=True):
            stem = p.stem
            if " - " in stem:
                artist, title = stem.split(" - ", 1)
            else:
                artist, title = "Downloaded", stem
            album = p.parent.name if p.parent != self.downloads_dir else "Downloads"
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
            p_str = str(p)
            out.append(
                {
                    "id": f"local::{p_str}",
                    "title": title,
                    "artist": artist,
                    "album": album,
                    "duration": duration,
                    "thumbnail": f"/api/local-cover?path={quote(p_str)}" if has_cover else "",
                    "source": "local",
                    "path": p_str,
                    "sizeMb": round(p.stat().st_size / (1024 * 1024), 2),
                }
            )
        return out
