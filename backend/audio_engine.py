"""High-speed audio stream resolver, proactive prefetcher, disk cache, and downloader."""
from __future__ import annotations

import concurrent.futures
import contextlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import threading
import time
import uuid
from collections import OrderedDict
from dataclasses import dataclass
from pathlib import Path
from typing import Any, Iterator
from urllib.parse import quote, urljoin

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

# Ordered fastest -> most compatible anonymous clients
PLAYER_CLIENTS: list[list[str] | None] = [
    ["android_music"],
    ["mediaconnect"],
    ["android_vr"],
    ["ios"],
    ["android"],
    None,  # yt-dlp default fallback
]

# Authenticated fallback clients (used with temp Netscape cookiefile + JS runtime)
AUTH_PLAYER_CLIENTS: list[list[str] | None] = [
    None,  # default web + EJS returns 251/140/250/249/18 + 91/92/93 HLS!
    ["android_music"],  # frequently returns 206 when web returns 403
    ["web_safari"],  # reliable m3u8_native HLS fallback
    ["mweb"],
    ["tv"],
]

BAD_STREAM_TTL = 1800.0  # 30m negative cache for unplayable video IDs
PREFER_AUTH_TTL = 900.0  # 15m sticky switch when anonymous IP hits bot-check
GVS_WALL_PROBE_OFFSET = 1_048_576
_JS_RUNTIMES_CACHE: dict[str, dict[str, Any]] | None = None
_FFMPEG_BIN_CACHE: str | None = None
_FFMPEG_CHECKED = False


def detect_js_runtimes() -> dict[str, dict[str, Any]]:
    """Detect available JS runtimes for yt-dlp EJS signature/n-challenge solving."""
    global _JS_RUNTIMES_CACHE
    if _JS_RUNTIMES_CACHE is not None:
        return dict(_JS_RUNTIMES_CACHE)
    found: dict[str, dict[str, Any]] = {}
    for name in ("deno", "node", "bun"):
        if shutil.which(name):
            found[name] = {}
            break
    _JS_RUNTIMES_CACHE = found
    return dict(found)


def detect_ffmpeg() -> str | None:
    global _FFMPEG_BIN_CACHE, _FFMPEG_CHECKED
    if not _FFMPEG_CHECKED:
        _FFMPEG_BIN_CACHE = shutil.which("ffmpeg")
        _FFMPEG_CHECKED = True
    return _FFMPEG_BIN_CACHE


def _hidden_subprocess_kwargs() -> dict[str, Any]:
    """Ensure child console executables (e.g. ffmpeg.exe) never flash a terminal window on Windows."""
    if os.name != "nt":
        return {}
    kwargs: dict[str, Any] = {
        "creationflags": getattr(subprocess, "CREATE_NO_WINDOW", 0x08000000),
    }
    startupinfo_cls = getattr(subprocess, "STARTUPINFO", None)
    if startupinfo_cls is not None:
        si = startupinfo_cls()
        si.dwFlags |= getattr(subprocess, "STARTF_USESHOWWINDOW", 1)
        si.wShowWindow = 0  # SW_HIDE
        kwargs["startupinfo"] = si
    return kwargs


def _parse_m3u8_media_segments(base_url: str, playlist_text: str) -> tuple[list[str], str | None]:
    """Parse an M3U8 playlist into (segment_urls, nested_variant_url)."""
    lines = [ln.strip() for ln in (playlist_text or "").splitlines() if ln.strip()]
    if any(ln.startswith("#EXT-X-STREAM-INF") for ln in lines):
        # Master playlist: pick the first/lowest-bandwidth variant URL
        best_bw = float("inf")
        best_url: str | None = None
        for idx, ln in enumerate(lines):
            if not ln.startswith("#EXT-X-STREAM-INF"):
                continue
            bw_m = re.search(r"BANDWIDTH=(\d+)", ln)
            bw = int(bw_m.group(1)) if bw_m else 9_999_999
            for j in range(idx + 1, len(lines)):
                cand = lines[j]
                if cand.startswith("#"):
                    continue
                if bw < best_bw:
                    best_bw = bw
                    best_url = urljoin(base_url, cand)
                break
        if best_url:
            return [], best_url
    segs: list[str] = []
    for ln in lines:
        if ln.startswith("#EXT-X-MAP:"):
            m = re.search(r'URI="([^"]+)"', ln)
            if m and m.group(1):
                segs.insert(0, urljoin(base_url, m.group(1)))
            continue
        if not ln.startswith("#"):
            segs.append(urljoin(base_url, ln))
    return segs, None


def _parse_cookie_header_pairs(cookie_header: str) -> list[tuple[str, str]]:
    pairs: list[tuple[str, str]] = []
    for part in str(cookie_header or "").split(";"):
        part = part.strip()
        if "=" not in part:
            continue
        k, v = part.split("=", 1)
        k, v = k.strip(), v.strip()
        if k and v and "\t" not in k and "\t" not in v and "\r" not in k and "\r" not in v and "\n" not in k and "\n" not in v:
            pairs.append((k, v))
    return pairs


@contextlib.contextmanager
def _temp_cookiefile() -> Iterator[Path | None]:
    """Create a short-lived Netscape cookiefile from ytmusic_session.json; always unlink in finally."""
    try:
        from .spotube_sync import extract_ytmusic_cookies
        raw = extract_ytmusic_cookies()
    except Exception:
        raw = ""
    pairs = _parse_cookie_header_pairs(raw)
    if not pairs:
        yield None
        return
    cpath: Path | None = None
    try:
        fd, name = tempfile.mkstemp(prefix="sora_ck_", suffix=".txt")
        cpath = Path(name)
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write("# Netscape HTTP Cookie File\n")
            for k, v in pairs:
                fh.write(f".youtube.com\tTRUE\t/\tTRUE\t0\t{k}\t{v}\n")
        try:
            os.chmod(cpath, 0o600)
        except OSError:
            pass
        yield cpath
    except Exception:
        yield None
    finally:
        if cpath is not None:
            try:
                cpath.unlink(missing_ok=True)
            except OSError:
                pass


def _is_bot_or_auth_error(exc: Exception | str) -> bool:
    msg = str(exc or "").lower()
    return any(
        needle in msg
        for needle in (
            "not a bot",
            "sign in to confirm",
            "login_required",
            "please sign in",
            "age-restricted",
            "confirm your age",
            "http error 403",
            "http error 429",
        )
    )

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
    protocol: str = "https"
    is_hls: bool = False
    fallback_id: str | None = None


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
        self._bad_streams_lock = threading.Lock()
        self._bad_streams: dict[str, float] = {}
        self._prefer_auth_until: float = 0.0
        self._locks_guard = threading.Lock()
        self._video_locks: dict[str, threading.Lock] = {}
        self._tls = threading.local()
        self._owner_thread_id = threading.get_ident()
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

    def _get_http(self) -> requests.Session:
        """Return a thread-safe requests.Session (preserving self._http on the owning thread for test patches)."""
        if threading.get_ident() == self._owner_thread_id:
            return self._http
        sess = getattr(self._tls, "http_session", None)
        if sess is None:
            sess = requests.Session()
            adapter = requests.adapters.HTTPAdapter(pool_connections=10, pool_maxsize=20)
            sess.mount("https://", adapter)
            sess.mount("http://", adapter)
            self._tls.http_session = sess
        return sess

    def _log_stream(self, msg: str) -> None:
        try:
            print(f"[{time.strftime('%H:%M:%S')}] STREAM: {msg}", flush=True)
        except Exception:
            pass

    def mark_bad_stream(self, video_id: str) -> None:
        if not video_id:
            return
        with self._bad_streams_lock:
            self._bad_streams[video_id] = time.time() + BAD_STREAM_TTL
            if len(self._bad_streams) > 512:
                now = time.time()
                self._bad_streams = {k: v for k, v in self._bad_streams.items() if v > now}

    def clear_bad_stream(self, video_id: str) -> None:
        with self._bad_streams_lock:
            self._bad_streams.pop(video_id, None)

    def get_bad_stream_ids(self) -> set[str]:
        now = time.time()
        with self._bad_streams_lock:
            expired = [k for k, v in self._bad_streams.items() if v <= now]
            for k in expired:
                self._bad_streams.pop(k, None)
            return set(self._bad_streams.keys())

    def _build_ydl_opts(
        self,
        client: list[str] | None,
        audio_format: str | None = None,
        *,
        cookiefile: Path | None = None,
        allow_muxed_or_hls: bool = False,
    ) -> dict[str, Any]:
        if audio_format == "m4a":
            fmt = "bestaudio[ext=m4a]/140/18" if allow_muxed_or_hls else "bestaudio[ext=m4a]"
        elif allow_muxed_or_hls:
            fmt = "bestaudio[ext=webm]/bestaudio[ext=m4a]/bestaudio/18/best[ext=mp4]/best"
        else:
            fmt = "bestaudio[ext=webm]/bestaudio[ext=m4a]/bestaudio/best"
        opts: dict[str, Any] = {
            "format": fmt,
            "quiet": True,
            "no_warnings": True,
            "logger": _NULL_YDL_LOGGER,
            "skip_download": True,
            "noplaylist": True,
            "socket_timeout": 8,
        }
        if client is not None:
            yt_args: dict[str, Any] = {"player_client": client}
            if not allow_muxed_or_hls:
                yt_args["skip"] = ["translated_subs", "hls", "dash"]
            else:
                yt_args["skip"] = ["translated_subs"]
            opts["extractor_args"] = {"youtube": yt_args}
        if cookiefile is not None:
            opts["cookiefile"] = str(cookiefile)
        runtimes = detect_js_runtimes()
        if runtimes:
            opts["js_runtimes"] = runtimes
            opts["remote_components"] = ["ejs:github"]
        return opts

    def _get_ydl(self, client: list[str] | None, audio_format: str | None = None) -> yt_dlp.YoutubeDL:
        pool = getattr(self._tls, "ydl_pool", None)
        if pool is None:
            pool = {}
            self._tls.ydl_pool = pool
        key = _stream_key(",".join(client) if client else "default", audio_format)
        ydl = pool.get(key)
        if ydl is None:
            opts = self._build_ydl_opts(client, audio_format, cookiefile=None, allow_muxed_or_hls=False)
            ydl = yt_dlp.YoutubeDL(opts)
            pool[key] = ydl
        return ydl

    def _probe_stream_url(self, si: StreamInfo) -> bool:
        """Verify stream URL actually delivers bytes past the 1 MB YouTube PO-Token wall."""
        hdrs = dict(si.http_headers)
        if si.is_hls or "m3u8" in si.protocol.lower():
            hdrs["Range"] = "bytes=0-8191"
            try:
                resp = self._get_http().get(si.url, headers=hdrs, timeout=(3.5, 4.5))
                ok = resp.status_code in (200, 206) and b"#EXTM3U" in resp.content[:256]
                resp.close()
                return ok
            except requests.RequestException:
                return False

        def _range_ok(start_b: int, end_b: int) -> tuple[bool, int]:
            for attempt in range(3):
                h = dict(hdrs)
                h["Range"] = f"bytes={start_b}-{end_b}"
                if attempt >= 1:
                    h["Connection"] = "close"
                try:
                    r = self._get_http().get(si.url, headers=h, timeout=(3.5, 4.5))
                    code = r.status_code
                    total = 0
                    if code == 206:
                        cr = r.headers.get("Content-Range", "")
                        if "/" in cr:
                            try:
                                total = int(cr.split("/")[-1])
                            except ValueError:
                                pass
                    elif code == 200 and start_b == 0:
                        try:
                            total = int(r.headers.get("Content-Length") or 0)
                        except ValueError:
                            pass
                    has_bytes = bool(r.content[:16])
                    r.close()
                    if (code == 206 or (start_b == 0 and code == 200)) and has_bytes:
                        return True, total
                    if code in (403, 410, 429) and attempt < 2:
                        time.sleep(0.08 * (attempt + 1))
                        continue
                    return False, total
                except requests.RequestException:
                    if attempt < 2:
                        time.sleep(0.08 * (attempt + 1))
                        continue
                    return False, 0
            return False, 0

        if si.content_length > GVS_WALL_PROBE_OFFSET:
            ok, total = _range_ok(GVS_WALL_PROBE_OFFSET, min(GVS_WALL_PROBE_OFFSET + 1023, si.content_length - 1))
            if total > 0 and si.content_length <= 0:
                si.content_length = total
            return ok

        ok, total = _range_ok(0, 1023)
        if not ok:
            return False
        if total > 0 and si.content_length <= 0:
            si.content_length = total
        if si.content_length > GVS_WALL_PROBE_OFFSET:
            ok2, _ = _range_ok(GVS_WALL_PROBE_OFFSET, min(GVS_WALL_PROBE_OFFSET + 1023, si.content_length - 1))
            return ok2
        return True

    def _info_to_stream(
        self,
        video_id: str,
        info: dict[str, Any],
        client_label: str,
        audio_format: str | None,
    ) -> StreamInfo | None:
        stream_url = info.get("url")
        if not stream_url:
            return None
        proto = str(info.get("protocol") or "https").lower()
        is_hls = "m3u8" in proto
        ext = (info.get("ext") or ("mp4" if is_hls else "webm")).lower()
        if audio_format is not None and not is_hls and ext != audio_format:
            return None
        mime = "audio/mp4" if is_hls else MIME_MAP.get(ext, "audio/webm")
        hdrs = dict(info.get("http_headers") or {})
        if "User-Agent" not in hdrs:
            hdrs["User-Agent"] = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)"
        return StreamInfo(
            video_id=video_id,
            url=stream_url,
            ext="m4a" if is_hls else ext,
            mime=mime,
            abr=float(info.get("abr") or 128.0),
            duration=int(info.get("duration") or 0),
            content_length=0 if is_hls else int(info.get("filesize") or 0),
            http_headers=hdrs,
            resolved_at=time.time(),
            client_used=client_label,
            audio_format=audio_format,
            protocol=proto,
            is_hls=is_hls,
        )

    def _fetch_hls_segments(self, url: str, headers: dict[str, str], _depth: int = 0) -> list[str]:
        if _depth > 2:
            return []
        resp = self._get_http().get(url, headers=headers, timeout=(6, 10))
        try:
            if resp.status_code not in (200, 206):
                raise OSError(f"HLS playlist HTTP {resp.status_code}")
            text = resp.text
        finally:
            resp.close()
        segs, nested = _parse_m3u8_media_segments(url, text)
        if nested and not segs:
            return self._fetch_hls_segments(nested, headers, _depth + 1)
        return segs

    def iter_hls_audio(self, si: StreamInfo) -> Iterator[bytes]:
        """Fetch HLS MPEG-TS segments via verified Python HTTP (certifi/SSL_CERT_FILE)
        and remux ADTS AAC losslessly to fMP4 using a hidden ffmpeg subprocess (zero terminal popup).
        """
        ffmpeg = detect_ffmpeg()
        if not ffmpeg:
            raise OSError("Nguồn HLS yêu cầu ffmpeg nhưng chưa có sẵn trên hệ thống")
        hdrs = {k: v for k, v in si.http_headers.items() if k.lower() != "range"}
        segments = self._fetch_hls_segments(si.url, hdrs)
        if not segments:
            raise OSError("Không đọc được danh sách đoạn âm thanh HLS")

        cmd = [
            ffmpeg,
            "-hide_banner",
            "-loglevel",
            "error",
            "-i",
            "pipe:0",
            "-vn",
            "-c:a",
            "copy",
            "-bsf:a",
            "aac_adtstoasc",
            "-movflags",
            "frag_keyframe+empty_moov+default_base_moof",
            "-f",
            "mp4",
            "pipe:1",
        ]
        proc = subprocess.Popen(
            cmd,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            **_hidden_subprocess_kwargs(),
        )
        stop_event = threading.Event()

        def _feed_segments() -> None:
            try:
                assert proc.stdin is not None
                for seg_url in segments:
                    if stop_event.is_set() or proc.poll() is not None:
                        break
                    data = b""
                    for attempt in range(4):
                        if stop_event.is_set():
                            break
                        req_hdrs = dict(hdrs)
                        if attempt >= 1:
                            # Fresh TCP socket clears sticky IP/edge 403s on pooled keep-alive connections
                            req_hdrs["Connection"] = "close"
                        try:
                            r = self._get_http().get(seg_url, headers=req_hdrs, stream=True, timeout=(6, 12))
                            try:
                                if r.status_code in (200, 206):
                                    for chunk in r.iter_content(chunk_size=65536):
                                        if stop_event.is_set():
                                            return
                                        if chunk:
                                            proc.stdin.write(chunk)
                                            data = b"ok"
                                    proc.stdin.flush()
                                    break
                                if r.status_code in (403, 410, 429) and attempt < 3:
                                    time.sleep(0.12 * (attempt + 1))
                                    continue
                                break
                            finally:
                                r.close()
                        except (requests.RequestException, OSError):
                            if attempt == 3:
                                return
                            time.sleep(0.12 * (attempt + 1))
                    if not data:
                        break
            except (BrokenPipeError, OSError, ValueError):
                pass
            finally:
                if proc.stdin is not None:
                    try:
                        proc.stdin.close()
                    except OSError:
                        pass

        feeder = threading.Thread(target=_feed_segments, daemon=True, name="hls-feed")
        feeder.start()
        try:
            assert proc.stdout is not None
            while True:
                chunk = proc.stdout.read(65536)
                if not chunk:
                    break
                yield chunk
        finally:
            stop_event.set()
            if proc.stdout is not None:
                try:
                    proc.stdout.close()
                except OSError:
                    pass
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    proc.kill()
            feeder.join(timeout=1.0)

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

    def _try_anon_clients(
        self, video_id: str, url_target: str, audio_format: str | None,
    ) -> tuple[StreamInfo | None, bool, Exception | None]:
        last_err: Exception | None = None
        saw_bot_or_auth = False
        for client in PLAYER_CLIENTS:
            ydl = self._get_ydl(client, audio_format)
            try:
                info = ydl.extract_info(url_target, download=False)
                label = ",".join(client) if client else "default"
                si = self._info_to_stream(video_id, info, label, audio_format)
                if si is None:
                    continue
                if si.is_hls and not detect_ffmpeg():
                    continue
                if self._probe_stream_url(si):
                    return si, False, None
                saw_bot_or_auth = True
            except Exception as exc:
                last_err = exc
                if _is_bot_or_auth_error(exc):
                    saw_bot_or_auth = True
        return None, saw_bot_or_auth, last_err

    def _try_auth_clients(
        self, video_id: str, url_target: str, audio_format: str | None,
    ) -> tuple[StreamInfo | None, Exception | None]:
        last_err: Exception | None = None
        with _temp_cookiefile() as cookiefile:
            if cookiefile is None:
                return None, RuntimeError("Chưa có phiên cookies YouTube Music để mở khóa bài bị chặn")
            for client in AUTH_PLAYER_CLIENTS:
                opts = self._build_ydl_opts(
                    client,
                    audio_format,
                    cookiefile=cookiefile,
                    allow_muxed_or_hls=True,
                )
                label = f"auth:{','.join(client) if client else 'default'}"
                try:
                    with yt_dlp.YoutubeDL(opts) as ydl:
                        info = ydl.extract_info(url_target, download=False)
                    # Prefer direct HTTPS audio formats passing 1MB probe before falling back to HLS
                    fmts = info.get("formats") or []
                    candidates: list[dict[str, Any]] = [info]
                    direct_audio = sorted(
                        (
                            f for f in fmts
                            if f.get("url")
                            and f.get("acodec") not in (None, "none")
                            and f.get("vcodec") in (None, "none")
                            and "m3u8" not in str(f.get("protocol") or "").lower()
                            and (audio_format is None or str(f.get("ext") or "").lower() == audio_format)
                        ),
                        key=lambda f: float(f.get("abr") or f.get("tbr") or 0),
                        reverse=True,
                    )
                    candidates.extend(direct_audio[:6])
                    if audio_format is None:
                        muxed = [
                            f for f in fmts
                            if f.get("url")
                            and str(f.get("format_id") or "") == "18"
                            and "m3u8" not in str(f.get("protocol") or "").lower()
                        ]
                        candidates.extend(muxed[:1])
                    if detect_ffmpeg():
                        hls_fmts = sorted(
                            (
                                f for f in fmts
                                if f.get("url")
                                and f.get("acodec") not in (None, "none")
                                and "m3u8" in str(f.get("protocol") or "").lower()
                            ),
                            # Prefer audio-only HLS, then smallest muxed HLS (91/92/93) for minimal bandwidth
                            key=lambda f: (0 if f.get("vcodec") in (None, "none") else 1, float(f.get("tbr") or f.get("vbr") or 9999)),
                        )
                        candidates.extend(hls_fmts[:2])
                    seen_urls: set[str] = set()
                    direct_streams: list[StreamInfo] = []
                    hls_fallback: StreamInfo | None = None
                    for cand in candidates:
                        cu = cand.get("url")
                        if not cu or cu in seen_urls:
                            continue
                        seen_urls.add(cu)
                        merged = dict(cand)
                        merged.setdefault("duration", info.get("duration"))
                        merged.setdefault("http_headers", info.get("http_headers"))
                        si = self._info_to_stream(video_id, merged, label, audio_format)
                        if si is None:
                            continue
                        if si.is_hls:
                            if detect_ffmpeg() and hls_fallback is None:
                                hls_fallback = si
                            continue
                        direct_streams.append(si)

                    if direct_streams:
                        # Fast path: probe highest-priority direct candidate first (1 HTTP round-trip when unblocked)
                        if self._probe_stream_url(direct_streams[0]):
                            return direct_streams[0], None
                        rest = direct_streams[1:]
                        if len(rest) == 1:
                            if self._probe_stream_url(rest[0]):
                                return rest[0], None
                        elif len(rest) > 1:
                            with concurrent.futures.ThreadPoolExecutor(
                                max_workers=min(5, len(rest)), thread_name_prefix="probe"
                            ) as pool:
                                futures = [pool.submit(self._probe_stream_url, s) for s in rest]
                                results = []
                                for s, fut in zip(rest, futures):
                                    try:
                                        ok = fut.result()
                                    except Exception:
                                        ok = False
                                    results.append((s, ok))
                            for s, ok in results:
                                if ok:
                                    return s, None
                    if hls_fallback is not None and self._probe_stream_url(hls_fallback):
                        return hls_fallback, None
                except Exception as exc:
                    last_err = exc
                    continue
        return None, last_err

    def resolve_stream(
        self, video_id: str, force_refresh: bool = False, audio_format: str | None = None,
    ) -> StreamInfo:
        """Resolve direct playable audio stream: Anon clients -> Auth cookies+JS runtime fallback."""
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

            url_target = f"https://www.youtube.com/watch?v={video_id}"
            prefer_auth = time.time() < self._prefer_auth_until
            last_err: Exception | None = None

            if prefer_auth:
                si, auth_err = self._try_auth_clients(video_id, url_target, audio_format)
                if si is not None:
                    self.clear_bad_stream(video_id)
                    self._url_cache[key] = si
                    return si
                last_err = auth_err
                si, _, anon_err = self._try_anon_clients(video_id, url_target, audio_format)
                if si is not None:
                    self._prefer_auth_until = 0.0
                    self.clear_bad_stream(video_id)
                    self._url_cache[key] = si
                    return si
                last_err = anon_err or last_err
            else:
                si, saw_bot_or_auth, anon_err = self._try_anon_clients(video_id, url_target, audio_format)
                if si is not None:
                    self.clear_bad_stream(video_id)
                    self._url_cache[key] = si
                    return si
                last_err = anon_err
                if saw_bot_or_auth or anon_err is not None:
                    si, auth_err = self._try_auth_clients(video_id, url_target, audio_format)
                    if si is not None:
                        if not audio_format:
                            self._prefer_auth_until = time.time() + PREFER_AUTH_TTL
                        self.clear_bad_stream(video_id)
                        self._url_cache[key] = si
                        return si
                    last_err = auth_err or last_err

            if not audio_format:
                self.mark_bad_stream(video_id)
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
            if si.is_hls:
                return
            if mode == "head" and self.get_head_chunk(video_id) is None and self.get_cached_file(video_id) is None:
                hdrs = dict(si.http_headers)
                end_b = min(HEAD_CHUNK_BYTES - 1, si.content_length - 1) if si.content_length > 0 else (HEAD_CHUNK_BYTES - 1)
                hdrs["Range"] = f"bytes=0-{end_b}"
                resp = self._get_http().get(si.url, headers=hdrs, timeout=(5, 10))
                if resp.status_code in (403, 410):
                    resp.close()
                    si = self.resolve_stream(video_id, force_refresh=True)
                    hdrs = dict(si.http_headers)
                    hdrs["Range"] = f"bytes=0-{end_b}"
                    resp = self._get_http().get(si.url, headers=hdrs, timeout=(5, 10))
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

    def _resolve_matching_for_resume(self, orig_si: StreamInfo, expected_total: int) -> StreamInfo | None:
        """Refresh a direct stream URL for mid-stream resume only if container & length match exactly."""
        try:
            new_si = self.resolve_stream(orig_si.video_id, force_refresh=True, audio_format=orig_si.audio_format)
        except Exception as exc:
            self._log_stream(f"resume resolve failed id={orig_si.video_id} err={type(exc).__name__}: {str(exc)[:120]}")
            return None
        if new_si.is_hls:
            self._log_stream(f"resume rejected HLS mismatch id={orig_si.video_id} orig_ext={orig_si.ext}")
            return None
        if new_si.ext != orig_si.ext:
            self._log_stream(
                f"resume rejected ext mismatch id={orig_si.video_id} orig={orig_si.ext} new={new_si.ext}"
            )
            return None
        if expected_total > 0 and new_si.content_length > 0 and new_si.content_length != expected_total:
            self._log_stream(
                f"resume rejected length mismatch id={orig_si.video_id} orig={expected_total} new={new_si.content_length}"
            )
            return None
        return new_si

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
        expected_total = orig_si.content_length
        bytes_yielded = 0
        stream_retries = 0
        max_stream_retries = 3

        # Serve from RAM head chunk immediately if range starts inside [0..len(head))
        head = self.get_head_chunk(si.video_id, si.audio_format) if use_head else None
        if head is not None and offset < len(head[0]):
            head_bytes, head_total, _ = head
            if head_total > 0 and expected_total <= 0:
                expected_total = head_total
            if target_end is None and head_total > 0:
                target_end = head_total - 1
            slice_end = len(head_bytes) if target_end is None else min(len(head_bytes), target_end + 1)
            if slice_end > offset:
                yield head_bytes[offset:slice_end]
                bytes_yielded += slice_end - offset
                offset = slice_end
                if target_end is not None and offset > target_end:
                    return

        def _refresh_si() -> StreamInfo | None:
            nonlocal stream_retries, expected_total, target_end
            stream_retries += 1
            if stream_retries > max_stream_retries:
                self._log_stream(f"range retry cap reached id={orig_si.video_id} offset={offset}")
                return None
            if offset == 0 and bytes_yielded == 0:
                try:
                    new_si = self.resolve_stream(
                        orig_si.video_id, force_refresh=True, audio_format=orig_si.audio_format
                    )
                except Exception as exc:
                    self._log_stream(f"initial refresh failed id={orig_si.video_id} err={type(exc).__name__}")
                    return None
                if new_si.is_hls:
                    orig_si.is_hls = True
                    return None
                orig_si.ext = new_si.ext
                orig_si.mime = new_si.mime
                orig_si.abr = new_si.abr
                orig_si.client_used = new_si.client_used
                orig_si.content_length = new_si.content_length
                expected_total = new_si.content_length
                if end is None:
                    target_end = new_si.content_length - 1 if new_si.content_length > 0 else None
                return new_si
            return self._resolve_matching_for_resume(orig_si, expected_total)

        http = self._get_http()
        while target_end is None or offset <= target_end:
            win_end = offset + window_size - 1
            if target_end is not None:
                win_end = min(win_end, target_end)
            hdrs = dict(si.http_headers)
            hdrs["Range"] = f"bytes={offset}-{win_end}"
            resp = None
            should_abort = False
            for attempt in range(3):
                if attempt >= 1:
                    hdrs["Connection"] = "close"
                try:
                    resp = http.get(si.url, headers=hdrs, stream=True, timeout=(6, 15))
                    if resp.status_code in (403, 410):
                        code = resp.status_code
                        resp.close()
                        resp = None
                        if attempt == 0:
                            # Fast path: retry SAME URL on a fresh TCP socket before expensive re-resolve
                            time.sleep(0.08)
                            continue
                        if attempt == 1:
                            new_si = _refresh_si()
                            if new_si is None:
                                should_abort = True
                                break
                            si = new_si
                            hdrs = dict(si.http_headers)
                            hdrs["Range"] = f"bytes={offset}-{win_end}"
                            hdrs["Connection"] = "close"
                            continue
                        self._log_stream(f"upstream HTTP {code} id={orig_si.video_id} offset={offset}")
                        should_abort = True
                    break
                except (requests.RequestException, OSError) as exc:
                    if resp is not None:
                        try:
                            resp.close()
                        except Exception:
                            pass
                        resp = None
                    if attempt == 0:
                        time.sleep(0.08)
                        continue
                    if attempt == 1:
                        time.sleep(0.15 * (stream_retries + 1))
                        new_si = _refresh_si()
                        if new_si is None:
                            self._log_stream(
                                f"range drop abort id={orig_si.video_id} offset={offset} err={type(exc).__name__}"
                            )
                            should_abort = True
                            break
                        si = new_si
                        hdrs = dict(si.http_headers)
                        hdrs["Range"] = f"bytes={offset}-{win_end}"
                        hdrs["Connection"] = "close"
                    else:
                        self._log_stream(
                            f"range request failed id={orig_si.video_id} offset={offset} err={type(exc).__name__}"
                        )
                        should_abort = True
            if should_abort or resp is None:
                break
            if resp.status_code == 416:
                resp.close()
                break
            if resp.status_code not in (200, 206):
                self._log_stream(f"unexpected HTTP {resp.status_code} id={orig_si.video_id} offset={offset}")
                resp.close()
                break
            # Never splice a full-file HTTP 200 body into a non-zero offset stream
            if resp.status_code == 200 and offset > 0:
                self._log_stream(f"rejected HTTP 200 at offset={offset} id={orig_si.video_id}")
                resp.close()
                break
            cr = resp.headers.get("Content-Range", "")
            if "/" in cr:
                try:
                    parsed_total = int(cr.split("/")[-1])
                    if parsed_total > 0:
                        if expected_total > 0 and offset > 0 and parsed_total != expected_total:
                            self._log_stream(
                                f"Content-Range total changed id={orig_si.video_id} expected={expected_total} got={parsed_total}"
                            )
                            resp.close()
                            break
                        if expected_total <= 0:
                            expected_total = parsed_total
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
            stream_broken = False
            try:
                for chunk in resp.iter_content(chunk_size=65536):
                    if not chunk:
                        continue
                    got += len(chunk)
                    bytes_yielded += len(chunk)
                    if first_capture is not None and len(first_capture) < HEAD_CHUNK_BYTES:
                        first_capture.extend(chunk)
                    yield chunk
            except (requests.RequestException, OSError) as exc:
                stream_broken = True
                self._log_stream(
                    f"mid-stream break id={orig_si.video_id} offset={offset + got} got={got} err={type(exc).__name__}"
                )
            finally:
                resp.close()
            if stream_broken and got > 0:
                offset += got
                time.sleep(0.15 * (stream_retries + 1))
                new_si = _refresh_si()
                if new_si is not None:
                    si = new_si
                    continue
                break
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
        expected_total = si.content_length
        max_len = si.content_length if si.content_length > 0 else (30 * 1024 * 1024)
        http = self._get_http()
        with open(dest_part, "wb") as f:
            while offset < max_len:
                end = min(offset + chunk_size - 1, max_len - 1)
                hdrs = dict(si.http_headers)
                hdrs["Range"] = f"bytes={offset}-{end}"
                resp = None
                for dl_attempt in range(3):
                    if dl_attempt >= 1:
                        hdrs["Connection"] = "close"
                    try:
                        resp = http.get(si.url, headers=hdrs, timeout=(8, 15))
                        if resp.status_code in (403, 410) and dl_attempt < 2:
                            resp.close()
                            resp = None
                            time.sleep(0.1 * (dl_attempt + 1))
                            continue
                        break
                    except requests.RequestException:
                        if resp is not None:
                            resp.close()
                            resp = None
                        if dl_attempt == 2:
                            raise
                        time.sleep(0.1 * (dl_attempt + 1))
                assert resp is not None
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
                if resp.status_code == 200 and offset > 0:
                    resp.close()
                    raise OSError(f"Upstream returned HTTP 200 at offset {offset}")
                data = resp.content
                cr = resp.headers.get("Content-Range", "")
                if "/" in cr:
                    try:
                        parsed_total = int(cr.split("/")[-1])
                        if parsed_total > 0:
                            if expected_total > 0 and offset > 0 and parsed_total != expected_total:
                                resp.close()
                                raise OSError("Upstream Content-Range total changed during download")
                            expected_total = parsed_total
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
        part_path: Path | None = None
        try:
            si = self.resolve_stream(video_id)
            if si.is_hls:
                self._prefetch_state[video_id] = "resolved"
                return
            safe = re.sub(r"[^a-zA-Z0-9_\-]", "", video_id)
            part_path = self.cache_dir / f"{safe}.{si.ext}.part"
            final_path = self.cache_dir / f"{safe}.{si.ext}"
            if final_path.exists() and final_path.stat().st_size > 16384:
                self._prefetch_state[video_id] = "ready"
                return

            try:
                written = self._download_chunked_range(si, part_path)
            except (PermissionError, requests.RequestException, OSError):
                part_path.unlink(missing_ok=True)
                si = self.resolve_stream(video_id, force_refresh=True)
                if si.is_hls:
                    self._prefetch_state[video_id] = "resolved"
                    return
                part_path = self.cache_dir / f"{safe}.{si.ext}.part"
                final_path = self.cache_dir / f"{safe}.{si.ext}"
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
            if part_path is not None:
                part_path.unlink(missing_ok=True)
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
                from urllib.parse import urlparse as _up
                host = (_up(u).hostname or "").lower()
                if not u.startswith("https://") or not any(
                    host == d or host.endswith("." + d)
                    for d in ("ytimg.com", "googleusercontent.com", "ggpht.com", "youtube.com")
                ):
                    continue
                r = self._get_http().get(u, timeout=(4, 8), allow_redirects=False)
                if r.status_code == 200 and 1024 < len(r.content) <= 5 * 1024 * 1024:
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
                import shutil as _sh
                _sh.copy2(cached, dest)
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
