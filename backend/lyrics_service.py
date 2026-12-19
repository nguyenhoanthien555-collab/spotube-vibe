"""Accurate multi-source Synced & Plain lyrics engine (LRCLib + NetEase + YTMusic)
with YouTube noise stripping, strict title/artist/duration scoring, and per-track overrides."""
from __future__ import annotations

import concurrent.futures
import hashlib
import json
import os
import re
import threading
import time
import unicodedata
from pathlib import Path
from typing import Any

import certifi
import requests
import yt_dlp

_CA_FILE = os.environ.get("SSL_CERT_FILE")
if _CA_FILE and os.path.exists(_CA_FILE):
    certifi.where = lambda: _CA_FILE

# Supports [mm:ss.xxx], [mm:ss:xx], and multi-timestamp lines like [00:12.34][01:02.10]Chorus
_TS_TOKEN = re.compile(r"\[(\d{1,2}):(\d{2})(?:[\.:](\d{1,3}))?\]")
_CREDIT_LINE = re.compile(
    r"^(?:作词|作曲|编曲|制作人|混音|母带|和声|录音|监制|词|曲|演唱|歌手|Lyricist|Composer|Arranger)\s*[:：]",
    re.I,
)

# Standalone YouTube noise tokens (safe to strip anywhere at end / after separators)
_JUNK_WORDS = re.compile(
    r"\b(?:official|m/?v|music\s*video|lyrics?\s*video|lyrics?|audio|video|hd|4k|hq|1080p|720p|"
    r"vietsub|engsub|karaoke|full\s*hd|full|visualizer|prod\.?|ft\.?|feat\.?)\b",
    re.I,
)
_SPEED_VARIANT = re.compile(r"\b(?:speed\s*up|sped\s*up|slowed|reverb|nightcore|remix|cover|live|acoustic)\b", re.I)
_GENERIC_UPLOADER = re.compile(
    r"\b(?:tv|lyrics?|music|channel|official|vevo|beat|audio|records?|entertainment|media|studio|"
    r"vibes?|chill|lofi|radio|mix|topic|vietsub|engsub|subteam|karaoke|cover|remix|nightcore|"
    r"speed\s*up|sped\s*up|slowed|edm|nhac|am\s*nhac|moi\s*ngay|tong\s*hop|giai\s*tri|playlist|sound)\b",
    re.I,
)


def _fold(s: str) -> str:
    """Lowercase and strip Vietnamese/Latin diacritics while keeping CJK/Kana/Hangul intact."""
    s = (s or "").lower().replace("đ", "d")
    s = unicodedata.normalize("NFKD", s)
    s = "".join(ch for ch in s if not unicodedata.combining(ch))
    # Normalize common Vietnamese/pop artist spelling variants
    s = re.sub(r"\bm[\-\s]?tp\b", "mtp", s)
    return s


def _tokens(s: str) -> list[str]:
    folded = _fold(s)
    # Extract alphanumeric words and contiguous CJK/Kana/Hangul blocks
    return re.findall(r"[a-z0-9]+|[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]+", folded)


def parse_lrc(lrc_text: str) -> list[dict[str, Any]]:
    lines: list[dict[str, Any]] = []
    for raw in (lrc_text or "").splitlines():
        s = raw.strip()
        if not s:
            continue
        matches = list(_TS_TOKEN.finditer(s))
        if not matches:
            continue
        text = _TS_TOKEN.sub("", s).strip()
        if not text or _CREDIT_LINE.match(text):
            continue
        for m in matches:
            mins = int(m.group(1))
            secs = int(m.group(2))
            frac = m.group(3) or "0"
            ms = int(frac.ljust(3, "0")[:3]) if len(frac) <= 3 else int(frac[:3])
            t = mins * 60 + secs + ms / 1000.0
            lines.append({"time": round(t, 3), "text": text})
    lines.sort(key=lambda x: x["time"])
    return lines


def _clean_segment_noise(seg: str) -> str:
    """Strip brackets, trailing variant clauses, and YouTube noise words from a single segment."""
    t = (seg or "").strip()
    t = re.sub(r"^\d{1,2}\s*[\.\-\s]\s*(?=[A-Za-zÀ-ỹ\u3040-\u9fff])", "", t)
    t = re.sub(r"\s*[\(\[\【][^)\]\】]*[\)\]\】]", " ", t)
    t = re.sub(
        r"\s*[/\-–—]\s*(?:speed\s*up|sped\s*up|slowed|reverb|remix|cover|live|acoustic|official|m/?v|lyrics?|audio|ver\.?|version|hd|4k|prod\.?|ft\.?|feat\.?).*$",
        "",
        t,
        flags=re.I,
    )
    if " / " in t:
        first = t.split(" / ", 1)[0].strip()
        if len(first) >= 2:
            t = first
    t = _JUNK_WORDS.sub(" ", t)
    return re.sub(r"\s+", " ", t).strip(" -–—/|｜")


def clean_track_title(title: str) -> str:
    """Strip YouTube noise: smart pipe picking, track numbers, brackets, speed-up clauses, MV/Lyrics/HD."""
    s = (title or "").strip()
    # Pick the first non-noise pipe-separated segment (handles both "Song | MV" and "Vietsub | Song - Artist | Lyrics")
    if "|" in s or "｜" in s:
        parts = [p.strip() for p in re.split(r"[|｜]", s) if p.strip()]
        chosen = ""
        for p in parts:
            cand = _clean_segment_noise(p)
            if len(cand) >= 2:
                chosen = cand
                break
        if not chosen and parts:
            for p in parts:
                cand = _clean_segment_noise(p)
                if cand:
                    chosen = cand
                    break
        return chosen
    return _clean_segment_noise(s)


def primary_artist(artist: str) -> str:
    s = (artist or "").strip()
    s = re.sub(r"\s*-\s*Topic$", "", s, flags=re.I)
    s = re.split(r"[,&×]|feat\.?|ft\.?", s, maxsplit=1, flags=re.I)[0].strip()
    return s


def is_generic_uploader(artist: str) -> bool:
    if not artist or not artist.strip():
        return True
    return bool(_GENERIC_UPLOADER.search(_fold(artist)))


def build_query_variants(title: str, artist: str) -> list[tuple[str, str]]:
    """Generate smart ordered (query_text, artist_hint) pairs."""
    clean = clean_track_title(title)
    # Normalize "MTP" -> "M-TP" for LRCLib exact spelling too
    clean_norm = re.sub(r"\bMTP\b", "M-TP", clean, flags=re.I)
    p_art = primary_artist(artist)
    generic_ch = is_generic_uploader(p_art)

    variants: list[tuple[str, str]] = []
    seen: set[tuple[str, str]] = set()

    def add(t: str, a: str) -> None:
        t2, a2 = re.sub(r"\s+", " ", t).strip(), a.strip()
        key = (t2.lower(), a2.lower())
        if t2 and key not in seen:
            seen.add(key)
            variants.append((t2, a2))

    # 1. Clean title + real artist (skip artist if uploader looks like a reupload TV/Lyrics channel)
    if not generic_ch:
        add(clean_norm, p_art)
        if clean_norm.lower() != clean.lower():
            add(clean, p_art)

    # 2. Clean title alone (handles "Em Đừng Đi Sơn Tùng M-TP" where artist is inside title!)
    add(clean_norm, "")
    if clean_norm.lower() != clean.lower():
        add(clean, "")

    # 3. If clean title has >= 5 words (often "<Song Name> <Artist Name>"), try trimming last 1-2 words
    #    e.g. "Em Đừng Đi Sơn Tùng M-TP" -> "Em Đừng Đi Sơn Tùng" (hits LRCLib cleanly!)
    words = clean.split()
    if len(words) >= 5:
        add(" ".join(words[:-1]), "" if generic_ch else p_art)
        if not generic_ch:
            add(" ".join(words[:-1]), "")

    # 4. Split on ASCII/Unicode dash (" - ", " – ", " — ") for "<Song> – <Artist>" or bilingual titles
    dash_parts = [p.strip() for p in re.split(r"\s+[-–—]\s+", clean) if len(p.strip()) >= 2]
    if len(dash_parts) >= 2:
        if generic_ch and len(dash_parts) == 2:
            add(dash_parts[0], dash_parts[1])
            add(dash_parts[1], dash_parts[0])
        for part in dash_parts:
            if not generic_ch:
                add(part, p_art)
            add(part, "")

    # 4.5 Unaccented normalized variant (catches LRCLib/NetEase uploads stripped of Vietnamese diacritics)
    unacc = _fold(clean_norm).strip()
    if unacc and unacc != clean_norm.lower():
        if not generic_ch:
            add(unacc, _fold(p_art).strip())
        add(unacc, "")

    # 5. Fallback with raw channel artist if we skipped it earlier
    if generic_ch and p_art:
        add(clean_norm, p_art)

    return variants[:7]


def score_candidate(
    cand: dict[str, Any],
    raw_title: str,
    clean_title: str,
    raw_artist: str,
    track_duration: int,
) -> float:
    """Strictly score a lyrics candidate [0..100+]; rejects wrong-artist / wrong-song collisions."""
    c_title = cand.get("title") or ""
    c_artist = cand.get("artist") or ""
    c_dur = int(cand.get("duration") or 0)
    has_synced = bool(cand.get("hasSynced"))
    line_count = int(cand.get("lineCount") or 0)

    q_title_toks = set(_tokens(clean_title))
    q_raw_toks = set(_tokens(raw_title))
    q_art_toks = set(_tokens(primary_artist(raw_artist)))
    c_title_toks = set(_tokens(c_title))
    c_art_toks = set(_tokens(c_artist))

    if not q_title_toks or not c_title_toks:
        return -100.0

    # 1. Title overlap: how much of candidate title appears in our cleaned title?
    title_inter = q_title_toks & c_title_toks
    c_title_cov = len(title_inter) / len(c_title_toks)
    # How much of our cleaned title is explained by candidate (title + artist)?
    combined_cand_toks = c_title_toks | c_art_toks
    q_explained = len(q_title_toks & combined_cand_toks) / len(q_title_toks)

    if c_title_cov < 0.5:
        return -50.0  # Completely different song title

    score = 0.0
    score += c_title_cov * 38.0
    score += q_explained * 32.0

    # Exact folded title equality bonus
    if _fold(c_title).strip() == _fold(clean_title).strip():
        score += 14.0

    # 2. Artist verification (CRITICAL to prevent wrong-artist collisions like Lạc/Trung Quân vs Lạc Quan/Wowy!)
    generic_ch = is_generic_uploader(raw_artist)
    all_raw_art_toks = set(_tokens(raw_artist))
    art_in_artist = (len(all_raw_art_toks & c_art_toks) / len(q_art_toks)) if q_art_toks else 0.0
    # Only count artist-in-title when >=2 artist tokens match raw_title (e.g. "Sơn Tùng MTP") OR uploader is generic/variant
    art_title_hits = len(q_raw_toks & c_art_toks)
    art_in_title = (art_title_hits / len(c_art_toks)) if c_art_toks else 0.0
    strong_art_in_title = (art_in_title >= 0.5 and (art_title_hits >= 2 or generic_ch or bool(_SPEED_VARIANT.search(raw_title))))

    # Extra unexplained words in clean_title beyond candidate title
    extra_title_words = q_title_toks - c_title_toks
    q_title_pure_cov = len(title_inter) / len(q_title_toks)

    if art_in_artist >= 0.5:
        score += 36.0
    elif strong_art_in_title:
        score += 32.0
    elif art_in_artist > 0:
        score += 14.0
    else:
        # Candidate artist matched NEITHER track artist NOR genuine artist-in-title!
        if not generic_ch and not bool(_SPEED_VARIANT.search(raw_title)):
            # Hard reject completely different singer on a genuine artist track
            # (e.g. "SUPERCAR / Zach Templar" MUST NEVER match "SUPERCAR / Sơn Tùng M-TP"!)
            return -50.0
        elif extra_title_words:
            # e.g. clean_title="Em Đừng Đi Sơn Tùng MTP", cand=("Em Đừng Đi", "Lương Gia Huy")
            score -= 48.0
        else:
            score -= 12.0

    # 3. Duration verification (skipped for speed-up/slowed/cover tracks)
    is_variant = bool(_SPEED_VARIANT.search(raw_title))
    if track_duration > 20 and c_dur > 20 and not is_variant:
        diff = abs(track_duration - c_dur)
        if diff <= 5:
            score += 18.0
        elif diff <= 12:
            score += 10.0
        elif diff <= 25:
            score += 2.0
        elif diff <= 45:
            score -= 18.0
        else:
            score -= 40.0

    # 4. Prefer synced lyrics with real substance over tiny/plain ones
    if has_synced and line_count >= 6:
        score += 12.0
    elif has_synced:
        score += 4.0

    return round(score, 2)


MIN_ACCEPT_SCORE = 58.0

_FAST_TIMEOUT = (2.0, 4.0)
_SUB_TIMEOUT = (2.0, 4.0)
_DISK_CACHE_VERSION = 1
_DISK_CACHE_MAX_ENTRIES = 1000
_TTL_SYNCED = 14 * 86400
_TTL_PLAIN = 2 * 86400
_TTL_NONE = 6 * 3600


class _NullYdlLogger:
    """Suppress expected yt-dlp subtitle fallback chatter from filling sora.log."""

    def debug(self, msg: str) -> None:
        pass

    def warning(self, msg: str) -> None:
        pass

    def error(self, msg: str) -> None:
        pass


_NULL_YDL_LOGGER = _NullYdlLogger()


def parse_json3_events(events: list[dict[str, Any]]) -> list[dict[str, Any]]:
    lines: list[dict[str, Any]] = []
    for ev in events or []:
        segs = ev.get("segs") or []
        txt = "".join(s.get("utf8", "") for s in segs).replace("\n", " ").strip()
        txt = re.sub(r"\s+", " ", txt)
        if txt and not _CREDIT_LINE.match(txt):
            lines.append({"time": round((ev.get("tStartMs") or 0) / 1000.0, 3), "text": txt})
    return lines if len(lines) >= 6 else []


class LyricsService:
    def __init__(self, data_dir: Path | None = None, ytm_service: Any = None) -> None:
        self._lock = threading.RLock()
        self._cache: dict[str, tuple[float, dict[str, Any]]] = {}
        self._ytm = ytm_service
        self._data_dir = data_dir
        self._override_path = (data_dir / "lyrics_overrides.json") if data_dir else None
        self._disk_cache_path = (data_dir / "lyrics_cache.json") if data_dir else None
        self._overrides: dict[str, dict[str, Any]] = self._load_overrides()
        self._translations_cache: dict[str, dict[str, Any]] = {}
        self._disk_cache: dict[str, dict[str, Any]] = self._load_disk_cache()
        self._disk_save_timer: threading.Timer | None = None

        self._tls = threading.local()
        self._inflight_lock = threading.Lock()
        self._inflight: dict[str, tuple[threading.Event, list[dict[str, Any] | None]]] = {}

        self._subs_ydl_lock = threading.Lock()
        self._subs_ydl_pool: dict[str, tuple[threading.Lock, yt_dlp.YoutubeDL]] = {}

        self._resolve_pool = concurrent.futures.ThreadPoolExecutor(
            max_workers=10, thread_name_prefix="lyrics-race"
        )
        self._prefetch_pool = concurrent.futures.ThreadPoolExecutor(
            max_workers=2, thread_name_prefix="lyrics-pf"
        )

    def _get_http(self) -> requests.Session:
        sess = getattr(self._tls, "http", None)
        if sess is None:
            sess = requests.Session()
            adapter = requests.adapters.HTTPAdapter(pool_connections=16, pool_maxsize=32)
            sess.mount("https://", adapter)
            sess.mount("http://", adapter)
            sess.headers.update({"User-Agent": "SpotubeVibe/1.5 (https://github.com/spotube-vibe)"})
            self._tls.http = sess
        return sess

    def _get_ytm_public(self) -> Any:
        if self._ytm is None:
            return None
        client = getattr(self._tls, "ytm_pub", None)
        if client is None:
            try:
                from ytmusicapi import YTMusic
                from .ytm_service import _FastTimeoutSession

                client = YTMusic(language="en", requests_session=_FastTimeoutSession((1.8, 2.5)))
                self._tls.ytm_pub = client
            except Exception:
                client = getattr(self._ytm, "_ytm_public", None) or self._ytm._client()
        return client

    def _get_subs_ydl(self, client_args: dict[str, Any] | None) -> tuple[threading.Lock, yt_dlp.YoutubeDL]:
        key = "android_music" if client_args else "default"
        with self._subs_ydl_lock:
            entry = self._subs_ydl_pool.get(key)
            if entry is None:
                opts: dict[str, Any] = {
                    "quiet": True,
                    "no_warnings": True,
                    "logger": _NULL_YDL_LOGGER,
                    "skip_download": True,
                    "writesubtitles": True,
                    "noplaylist": True,
                    "socket_timeout": 5,
                }
                if client_args:
                    opts["extractor_args"] = client_args
                else:
                    opts["extractor_args"] = {"youtube": {"skip": ["hls", "dash"]}}
                entry = (threading.Lock(), yt_dlp.YoutubeDL(opts))
                self._subs_ydl_pool[key] = entry
            return entry

    @staticmethod
    def _ttl_for_result(res: dict[str, Any]) -> int:
        if res.get("synced"):
            return _TTL_SYNCED
        if res.get("plain"):
            return _TTL_PLAIN
        return _TTL_NONE

    def _load_disk_cache(self) -> dict[str, dict[str, Any]]:
        if not self._disk_cache_path or not self._disk_cache_path.exists():
            return {}
        try:
            raw = json.loads(self._disk_cache_path.read_text(encoding="utf-8"))
            if not isinstance(raw, dict) or raw.get("v") != _DISK_CACHE_VERSION:
                return {}
            entries = raw.get("entries")
            if isinstance(raw.get("translations"), dict):
                self._translations_cache = dict(raw["translations"])
            if not isinstance(entries, dict):
                return {}
            now = time.time()
            valid: dict[str, dict[str, Any]] = {}
            for k, entry in entries.items():
                if not isinstance(entry, dict):
                    continue
                data = entry.get("data")
                ts = float(entry.get("ts") or 0.0)
                if not isinstance(data, dict):
                    continue
                if (now - ts) < self._ttl_for_result(data):
                    valid[k] = {"ts": ts, "data": data}
                    self._cache[k] = (ts, data)
            return valid
        except Exception:
            return {}

    def _schedule_disk_save(self) -> None:
        if not self._disk_cache_path:
            return
        with self._lock:
            if self._disk_save_timer is not None:
                self._disk_save_timer.cancel()
            t = threading.Timer(0.6, self._flush_disk_cache)
            t.daemon = True
            self._disk_save_timer = t
            t.start()

    def _flush_disk_cache(self) -> None:
        if not self._disk_cache_path:
            return
        with self._lock:
            self._disk_save_timer = None
            if len(self._disk_cache) > _DISK_CACHE_MAX_ENTRIES:
                sorted_items = sorted(
                    self._disk_cache.items(),
                    key=lambda kv: float(kv[1].get("ts") or 0.0),
                    reverse=True,
                )[:_DISK_CACHE_MAX_ENTRIES]
                self._disk_cache = dict(sorted_items)
            if len(self._translations_cache) > 500:
                sorted_tr = sorted(
                    self._translations_cache.items(),
                    key=lambda kv: float((kv[1] or {}).get("ts") or 0.0),
                    reverse=True,
                )[:500]
                self._translations_cache = dict(sorted_tr)
            payload = {
                "v": _DISK_CACHE_VERSION,
                "entries": self._disk_cache,
                "translations": self._translations_cache,
            }
            try:
                self._disk_cache_path.parent.mkdir(parents=True, exist_ok=True)
                tmp = self._disk_cache_path.with_suffix(".tmp")
                tmp.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
                tmp.replace(self._disk_cache_path)
            except Exception:
                pass

    def _load_overrides(self) -> dict[str, dict[str, Any]]:
        if self._override_path and self._override_path.exists():
            try:
                return json.loads(self._override_path.read_text(encoding="utf-8"))
            except Exception:
                pass
        return {}

    def _save_overrides(self) -> None:
        if not self._override_path:
            return
        self._override_path.parent.mkdir(parents=True, exist_ok=True)
        tmp = self._override_path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self._overrides, ensure_ascii=False, indent=2), encoding="utf-8")
        tmp.replace(self._override_path)

    def save_override(
        self,
        track_id: str,
        synced: list[dict[str, Any]] | None = None,
        plain: str | None = None,
        source: str | None = None,
        offset: float | None = None,
    ) -> dict[str, Any]:
        with self._lock:
            cur = dict(self._overrides.get(track_id) or {})
            if synced is not None:
                cur["synced"] = synced
            if plain is not None:
                cur["plain"] = plain
            if source is not None:
                cur["source"] = source
            if offset is not None:
                cur["offset"] = round(float(offset), 2)
            self._overrides[track_id] = cur
            self._save_overrides()
            for k in list(self._cache.keys()):
                if k.startswith(f"id:{track_id}|"):
                    self._cache.pop(k, None)
            changed_disk = False
            for k in list(self._disk_cache.keys()):
                if k.startswith(f"id:{track_id}|"):
                    self._disk_cache.pop(k, None)
                    changed_disk = True
            if changed_disk:
                self._schedule_disk_save()
            return cur

    def clear_override(self, track_id: str) -> bool:
        with self._lock:
            removed = track_id in self._overrides
            self._overrides.pop(track_id, None)
            if removed:
                self._save_overrides()
            for k in list(self._cache.keys()):
                if k.startswith(f"id:{track_id}|"):
                    self._cache.pop(k, None)
            changed_disk = False
            for k in list(self._disk_cache.keys()):
                if k.startswith(f"id:{track_id}|"):
                    self._disk_cache.pop(k, None)
                    changed_disk = True
            if changed_disk:
                self._schedule_disk_save()
            return removed

    def _cache_key(self, title: str, artist: str, track_id: str) -> str:
        return f"id:{track_id}|{title.lower().strip()}|{artist.lower().strip()}"

    def _get_cached(self, key: str) -> dict[str, Any] | None:
        now = time.time()
        with self._lock:
            hit = self._cache.get(key)
            if hit:
                ts, data = hit
                if (now - ts) < self._ttl_for_result(data):
                    return dict(data)
                self._cache.pop(key, None)
            dhit = self._disk_cache.get(key)
            if dhit:
                ts = float(dhit.get("ts") or 0.0)
                data = dhit.get("data")
                if isinstance(data, dict) and (now - ts) < self._ttl_for_result(data):
                    self._cache[key] = (ts, data)
                    return dict(data)
                self._disk_cache.pop(key, None)
        return None

    def prefetch_tracks(self, tracks: list[dict[str, Any]]) -> dict[str, str]:
        """Background-resolve lyrics for upcoming queue tracks so track switches are 0ms."""
        statuses: dict[str, str] = {}
        for tr in tracks[:3]:
            tid = str(tr.get("id") or "")
            title = str(tr.get("title") or "")
            artist = str(tr.get("artist") or "")
            dur = int(tr.get("duration") or 0)
            if not title and not tid:
                continue
            key = self._cache_key(title, artist, tid)
            if tid:
                with self._lock:
                    ov = self._overrides.get(tid)
                    if ov and (ov.get("synced") or ov.get("plain")):
                        statuses[tid] = "ready"
                        continue
            if self._get_cached(key) is not None:
                if tid:
                    statuses[tid] = "ready"
                continue
            with self._inflight_lock:
                already = key in self._inflight
            if already:
                if tid:
                    statuses[tid] = "resolving"
                continue
            if tid:
                statuses[tid] = "queued"
            self._prefetch_pool.submit(self.fetch, title, artist, dur, tid)
        return statuses

    def fetch(self, title: str, artist: str, duration: int = 0, track_id: str = "") -> dict[str, Any]:
        saved_offset = 0.0
        if track_id:
            with self._lock:
                ov = self._overrides.get(track_id)
                if ov:
                    saved_offset = float(ov.get("offset") or 0.0)
                    if ov.get("synced") or ov.get("plain"):
                        return {
                            "synced": ov.get("synced") or [],
                            "plain": ov.get("plain") or "",
                            "source": ov.get("source") or "Custom",
                            "offset": saved_offset,
                        }

        key = self._cache_key(title, artist, track_id)
        cached = self._get_cached(key)
        if cached is not None:
            cached["offset"] = saved_offset
            return cached

        # Singleflight: deduplicate concurrent requests for the exact same track
        is_owner = False
        with self._inflight_lock:
            existing = self._inflight.get(key)
            if existing is None:
                ev = threading.Event()
                slot: list[dict[str, Any] | None] = [None]
                existing = (ev, slot)
                self._inflight[key] = existing
                is_owner = True

        if not is_owner:
            ev, slot = existing
            ev.wait(timeout=15.0)
            res = dict(slot[0]) if slot[0] is not None else {"synced": [], "plain": "", "source": "none", "score": 0.0}
            res["offset"] = saved_offset
            return res

        try:
            res = self._resolve_accurate(title, artist, duration, track_id)
            now = time.time()
            cached_copy = dict(res)
            with self._lock:
                self._cache[key] = (now, cached_copy)
                self._disk_cache[key] = {"ts": now, "data": cached_copy}
            self._schedule_disk_save()
            existing[1][0] = cached_copy
            out = dict(cached_copy)
            out["offset"] = saved_offset
            return out
        finally:
            existing[0].set()
            with self._inflight_lock:
                self._inflight.pop(key, None)

    @staticmethod
    def _is_tight_duration(track_duration: int, cand_duration: int) -> bool:
        return track_duration <= 20 or cand_duration <= 20 or abs(track_duration - cand_duration) <= 6

    def _resolve_accurate(self, title: str, artist: str, duration: int, track_id: str) -> dict[str, Any]:
        clean = clean_track_title(title)
        p_art = primary_artist(artist)
        variants = build_query_variants(title, artist)
        is_yt_track = bool(track_id and not track_id.startswith("local::"))

        candidates: list[dict[str, Any]] = []

        def _score_and_collect(items: list[dict[str, Any]] | None) -> list[dict[str, Any]]:
            scored: list[dict[str, Any]] = []
            for it in items or []:
                if not it:
                    continue
                if "score" not in it:
                    it["score"] = score_candidate(it, title, clean, artist, duration)
                candidates.append(it)
                scored.append(it)
            return scored

        def _fast_hit(cand_list: list[dict[str, Any]]) -> dict[str, Any] | None:
            for c in cand_list:
                if not c.get("hasSynced"):
                    continue
                sc = float(c.get("score") or 0.0)
                c_dur = int(c.get("duration") or 0)
                if sc >= 88.0 and (c.get("_direct_track") or self._is_tight_duration(duration, c_dur)):
                    return {
                        "synced": c["synced"],
                        "plain": c["plain"],
                        "source": c["source"],
                        "matchedTitle": c.get("title") or clean,
                        "matchedArtist": c.get("artist") or p_art,
                        "score": sc,
                    }
            return None

        # === WAVE 1: Parallel Fast Race (LRCLib get + top LRCLib searches + YTMusic direct + NetEase top-1) ===
        wave1_futs: list[concurrent.futures.Future] = []
        if clean and p_art and not is_generic_uploader(p_art):
            wave1_futs.append(
                self._resolve_pool.submit(lambda: [x] if (x := self._lrclib_get(clean, p_art, duration)) else [])
            )
        for t_var, a_var in variants[:3]:
            q = f"{t_var} {a_var}".strip()
            if q:
                wave1_futs.append(self._resolve_pool.submit(self._lrclib_search_list, q, duration, 6))
        if is_yt_track and self._ytm is not None:
            def _ytm_direct() -> list[dict[str, Any]]:
                d = self._pull_ytm_public_lyrics(track_id, clean, p_art, duration)
                if d:
                    d["_direct_track"] = True
                    return [d]
                return []
            wave1_futs.append(self._resolve_pool.submit(_ytm_direct))
        if variants:
            q_ne0 = f"{variants[0][0]} {variants[0][1]}".strip()
            if q_ne0:
                wave1_futs.append(
                    self._resolve_pool.submit(
                        self._netease_search_list,
                        q_ne0,
                        4,
                        title,
                        clean,
                        artist,
                        duration,
                        2,
                    )
                )

        # Wait for Wave 1 with Early Return as soon as any high-confidence tight-duration synced match arrives
        try:
            for fut in concurrent.futures.as_completed(wave1_futs, timeout=4.0):
                try:
                    items = fut.result()
                except Exception:
                    continue
                scored = _score_and_collect(items)
                hit = _fast_hit(scored)
                if hit:
                    for pending in wave1_futs:
                        pending.cancel()
                    return hit
        except concurrent.futures.TimeoutError:
            for pending in wave1_futs:
                if pending.done():
                    try:
                        _score_and_collect(pending.result())
                    except Exception:
                        pass
                else:
                    pending.cancel()

        # === WAVE 2: Parallel Fallback (remaining LRCLib variants + NetEase var2 + YTM song search + YouTube CC) ===
        wave2_futs: dict[concurrent.futures.Future, str] = {}
        for t_var, a_var in variants[3:]:
            q = f"{t_var} {a_var}".strip()
            if q:
                wave2_futs[self._resolve_pool.submit(self._lrclib_search_list, q, duration, 6)] = "cand"

        q_ne0 = f"{variants[0][0]} {variants[0][1]}".strip() if variants else ""
        if len(variants) >= 2:
            q_ne1 = f"{variants[1][0]} {variants[1][1]}".strip()
            if q_ne1 and q_ne1.lower() != q_ne0.lower():
                wave2_futs[
                    self._resolve_pool.submit(
                        self._netease_search_list, q_ne1, 4, title, clean, artist, duration, 2
                    )
                ] = "cand"

        if is_yt_track and self._ytm is not None:
            best_now = max((c["score"] for c in candidates if c["hasSynced"]), default=-100.0)
            if best_now < 86.0:
                wave2_futs[
                    self._resolve_pool.submit(self._ytmusic_search_fallback, track_id, clean, p_art, duration)
                ] = "cand"

        # Decide whether we need full MV YouTube CC search or only direct track_id CC check
        has_good_loose_synced = any(
            c["hasSynced"] and c["score"] >= MIN_ACCEPT_SCORE for c in candidates
        )
        yt_cc_res: dict[str, Any] | None = None
        checked_direct_cc = False
        if is_yt_track:
            if has_good_loose_synced:
                # We already have valid synced lyrics; only check direct track_id CC if duration mismatch >6s
                best_loose = max(
                    (c for c in candidates if c["hasSynced"] and c["score"] >= MIN_ACCEPT_SCORE),
                    key=lambda x: x["score"],
                )
                if not self._is_tight_duration(duration, int(best_loose.get("duration") or 0)):
                    checked_direct_cc = True
                    wave2_futs[self._resolve_pool.submit(self._extract_yt_json3_subs, track_id)] = "direct_cc"
            else:
                checked_direct_cc = True
                wave2_futs[
                    self._resolve_pool.submit(self._youtube_timed_subtitles, track_id, clean, p_art)
                ] = "yt_cc"

        try:
            for fut in concurrent.futures.as_completed(wave2_futs, timeout=7.0):
                kind = wave2_futs[fut]
                try:
                    res_obj = fut.result()
                except Exception:
                    continue
                if kind == "direct_cc":
                    if res_obj:
                        for pending in wave2_futs:
                            pending.cancel()
                        return {
                            "synced": res_obj,
                            "plain": "\n".join(ln["text"] for ln in res_obj),
                            "source": "YouTube CC",
                            "matchedTitle": clean,
                            "matchedArtist": p_art,
                            "score": 93.0,
                        }
                elif kind == "yt_cc":
                    if res_obj and res_obj.get("synced"):
                        yt_cc_res = res_obj
                else:
                    items = res_obj if isinstance(res_obj, list) else ([res_obj] if res_obj else [])
                    scored = _score_and_collect(items)
                    hit = _fast_hit(scored)
                    if hit:
                        for pending in wave2_futs:
                            pending.cancel()
                        return hit
        except concurrent.futures.TimeoutError:
            for pending in wave2_futs:
                if not pending.done():
                    pending.cancel()

        # Pick best candidate above strict acceptance threshold (synced preferred among valid matches)
        valid_synced = [c for c in candidates if c["hasSynced"] and c["score"] >= MIN_ACCEPT_SCORE]
        if valid_synced:
            valid_synced.sort(key=lambda x: x["score"], reverse=True)
            best = valid_synced[0]
            b_dur = int(best.get("duration") or 0)
            tight_dur = bool(best.get("_direct_track")) or self._is_tight_duration(duration, b_dur)
            if not tight_dur and is_yt_track and not checked_direct_cc:
                direct_cc = self._extract_yt_json3_subs(track_id)
                if direct_cc:
                    return {
                        "synced": direct_cc,
                        "plain": "\n".join(ln["text"] for ln in direct_cc),
                        "source": "YouTube CC",
                        "matchedTitle": clean,
                        "matchedArtist": p_art,
                        "score": 93.0,
                    }
            return {
                "synced": best["synced"],
                "plain": best["plain"],
                "source": best["source"],
                "matchedTitle": best["title"],
                "matchedArtist": best["artist"],
                "score": best["score"],
            }

        # 4. YouTube Official Video / Track Manual Timed Subtitles (YouTube CC)
        if yt_cc_res and yt_cc_res.get("synced"):
            return yt_cc_res

        valid_plain = [c for c in candidates if c["plain"] and c["score"] >= MIN_ACCEPT_SCORE]
        if valid_plain:
            valid_plain.sort(key=lambda x: x["score"], reverse=True)
            best = valid_plain[0]
            return {
                "synced": [],
                "plain": best["plain"],
                "source": best["source"],
                "matchedTitle": best["title"],
                "matchedArtist": best["artist"],
                "score": best["score"],
            }

        return {"synced": [], "plain": "", "source": "none", "score": 0.0}

    def _parse_vtt_subs(self, vtt_text: str) -> list[dict[str, Any]]:
        lines: list[dict[str, Any]] = []
        ts_re = re.compile(r"(?:(\d{1,2}):)?(\d{1,2}):(\d{2})[\.,](\d{3})\s*-->")
        cur_time: float | None = None
        buf: list[str] = []
        for raw in (vtt_text or "").splitlines():
            s = raw.strip()
            m = ts_re.search(s)
            if m:
                if cur_time is not None and buf:
                    txt = re.sub(r"<[^>]+>", "", " ".join(buf)).strip()
                    txt = re.sub(r"\s+", " ", txt)
                    if txt and not _CREDIT_LINE.match(txt):
                        lines.append({"time": round(cur_time, 3), "text": txt})
                hrs = int(m.group(1) or 0)
                mins = int(m.group(2))
                secs = int(m.group(3))
                ms = int(m.group(4))
                cur_time = hrs * 3600 + mins * 60 + secs + ms / 1000.0
                buf = []
            elif not s:
                if cur_time is not None and buf:
                    txt = re.sub(r"<[^>]+>", "", " ".join(buf)).strip()
                    txt = re.sub(r"\s+", " ", txt)
                    if txt and not _CREDIT_LINE.match(txt):
                        lines.append({"time": round(cur_time, 3), "text": txt})
                cur_time = None
                buf = []
            elif cur_time is not None and not s.isdigit() and not s.startswith("WEBVTT"):
                buf.append(s)
        if cur_time is not None and buf:
            txt = re.sub(r"<[^>]+>", "", " ".join(buf)).strip()
            if txt and not _CREDIT_LINE.match(txt):
                lines.append({"time": round(cur_time, 3), "text": txt})
        return lines if len(lines) >= 6 else []

    def _extract_yt_json3_subs(self, video_id: str) -> list[dict[str, Any]]:
        subs: dict[str, Any] = {}
        for client_args in ({"youtube": {"player_client": ["android_music"]}}, None):
            lock, ydl = self._get_subs_ydl(client_args)
            try:
                with lock:
                    info = ydl.extract_info(f"https://www.youtube.com/watch?v={video_id}", download=False)
                subs = (info or {}).get("subtitles") or {}
                if subs:
                    break
                # Default yt-dlp client succeeded and video simply has no manual subtitles
                if info is not None and client_args is None:
                    return []
            except Exception:
                continue
        if not subs:
            return []
        try:
            http = self._get_http()
            lang_order = ["vi", "vi-VN", "en", "en-US", "ja", "ko", "zh", "zh-Hans"]
            chosen_list = None
            for lang in lang_order:
                if lang in subs:
                    chosen_list = subs[lang]
                    break
            if not chosen_list:
                for lang, flist in subs.items():
                    if lang != "live_chat" and flist:
                        chosen_list = flist
                        break
            if not chosen_list:
                return []
            json3_entry = next((f for f in chosen_list if f.get("ext") == "json3"), None)
            if json3_entry and json3_entry.get("url"):
                data = http.get(json3_entry["url"], timeout=_SUB_TIMEOUT).json()
                lines = parse_json3_events(data.get("events") or [])
                if lines:
                    return lines
            vtt_entry = next((f for f in chosen_list if f.get("ext") == "vtt"), None)
            if vtt_entry and vtt_entry.get("url"):
                vtt_txt = http.get(vtt_entry["url"], timeout=_SUB_TIMEOUT).text
                return self._parse_vtt_subs(vtt_txt)
        except Exception:
            pass
        return []

    def _youtube_timed_subtitles(self, track_id: str, clean_title: str, p_art: str) -> dict[str, Any] | None:
        # Run direct video subtitle extraction & Official MV video search in parallel
        fut_vids = None
        if self._ytm is not None and clean_title:
            q = f"{clean_title} {p_art}".strip()
            pub = self._get_ytm_public()
            fut_vids = self._resolve_pool.submit((pub or self._ytm._client()).search, q, filter="videos", limit=4)

        lines = self._extract_yt_json3_subs(track_id)
        if lines:
            if fut_vids is not None:
                fut_vids.cancel()
            return {
                "synced": lines,
                "plain": "\n".join(ln["text"] for ln in lines),
                "source": "YouTube CC",
                "matchedTitle": clean_title,
                "matchedArtist": p_art,
                "score": 90.0,
            }
        # If audio-only Topic track has no subs, check its Official Music Video on YouTube!
        if fut_vids is None:
            return None
        try:
            vids = fut_vids.result(timeout=3.5)
            q_toks = set(_tokens(clean_title))
            a_toks = set(_tokens(p_art))
            bad_vid = re.compile(r"\b(?:teaser|react|reaction|remix|mashup|karaoke|instrumental|remake)\b", re.I)
            matched_mvs: list[tuple[str, str]] = []
            for v in vids or []:
                mv_id = v.get("videoId")
                v_title = v.get("title") or ""
                if not mv_id or mv_id == track_id or bad_vid.search(v_title):
                    continue
                v_toks = set(_tokens(v_title))
                if not q_toks or (len(q_toks & v_toks) / len(q_toks)) < 0.7:
                    continue
                if a_toks and not is_generic_uploader(p_art):
                    v_art_toks = v_toks | set(_tokens(" ".join(a.get("name", "") for a in (v.get("artists") or []))))
                    if len(a_toks & v_art_toks) == 0:
                        continue
                matched_mvs.append((mv_id, v_title))
                if len(matched_mvs) >= 2:
                    break
            for mv_id, v_title in matched_mvs:
                mv_lines = self._extract_yt_json3_subs(mv_id)
                if mv_lines:
                    return {
                        "synced": mv_lines,
                        "plain": "\n".join(ln["text"] for ln in mv_lines),
                        "source": "YouTube CC",
                        "matchedTitle": v_title,
                        "matchedArtist": p_art,
                        "score": 88.0,
                    }
        except Exception:
            pass
        return None

    def search_candidates(self, query: str, duration: int = 0) -> list[dict[str, Any]]:
        """Manual search across BOTH LRCLib and NetEase in parallel for user selection."""
        q = query.strip()
        if not q:
            return []
        results: list[dict[str, Any]] = []
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            f_lrc = pool.submit(self._lrclib_search_list, q, duration, 8)
            f_ne = pool.submit(self._netease_search_list, q, 6)
            for fut in (f_lrc, f_ne):
                try:
                    results.extend(fut.result(timeout=7))
                except Exception:
                    pass
        results.sort(key=lambda x: (0 if x["hasSynced"] else 1, -x["lineCount"]))
        return results[:12]

    def _lrclib_get(self, title: str, artist: str, duration: int) -> dict[str, Any] | None:
        try:
            params: dict[str, Any] = {"track_name": title, "artist_name": artist}
            if duration > 0:
                params["duration"] = duration
            r = self._get_http().get("https://lrclib.net/api/get", params=params, timeout=_FAST_TIMEOUT)
            if r.status_code == 200:
                data = r.json()
                synced = parse_lrc(data.get("syncedLyrics") or "")
                plain = (data.get("plainLyrics") or "").strip()
                if synced or plain:
                    return {
                        "title": data.get("trackName") or title,
                        "artist": data.get("artistName") or artist,
                        "duration": int(data.get("duration") or 0),
                        "hasSynced": len(synced) > 0,
                        "lineCount": len(synced) if synced else len(plain.splitlines()),
                        "source": "LRCLib",
                        "synced": synced,
                        "plain": plain,
                    }
        except Exception:
            pass
        return None

    def _lrclib_search_list(self, query: str, duration: int, limit: int = 8) -> list[dict[str, Any]]:
        out: list[dict[str, Any]] = []
        try:
            r = self._get_http().get("https://lrclib.net/api/search", params={"q": query}, timeout=_FAST_TIMEOUT)
            if r.status_code != 200:
                return out
            arr = r.json()
            if not isinstance(arr, list):
                return out
            for item in arr[:limit * 2]:
                synced = parse_lrc(item.get("syncedLyrics") or "")
                plain = (item.get("plainLyrics") or "").strip()
                if not synced and not plain:
                    continue
                out.append(
                    {
                        "title": item.get("trackName") or item.get("name") or query,
                        "artist": item.get("artistName") or "",
                        "duration": int(item.get("duration") or 0),
                        "hasSynced": len(synced) > 0,
                        "lineCount": len(synced) if synced else len(plain.splitlines()),
                        "source": "LRCLib",
                        "synced": synced,
                        "plain": plain,
                    }
                )
                if len(out) >= limit:
                    break
        except Exception:
            pass
        return out

    def _netease_search_list(
        self,
        query: str,
        limit: int = 5,
        raw_title: str = "",
        clean_title: str = "",
        raw_artist: str = "",
        track_duration: int = 0,
        max_lyric_fetches: int = 4,
    ) -> list[dict[str, Any]]:
        out: list[dict[str, Any]] = []
        try:
            http = self._get_http()
            hdrs = {"User-Agent": "Mozilla/5.0 (Windows NT 10.0; Win64; x64)", "Referer": "https://music.163.com/"}
            r = http.post(
                "https://music.163.com/api/search/get",
                data={"s": query, "type": 1, "limit": limit},
                headers=hdrs,
                timeout=_FAST_TIMEOUT,
            )
            if r.status_code != 200:
                return out
            songs = (r.json().get("result") or {}).get("songs") or []
            picked: list[tuple[float, dict[str, Any], str, int]] = []
            for song in songs[:limit]:
                sid = song.get("id")
                if not sid:
                    continue
                arts = ", ".join(a.get("name", "") for a in (song.get("artists") or []) if a.get("name"))
                sdur = int((song.get("duration") or 0) // 1000)
                stitle = song.get("name") or query
                if raw_title:
                    pseudo = {"title": stitle, "artist": arts, "duration": sdur, "hasSynced": True, "lineCount": 20}
                    pre_sc = score_candidate(pseudo, raw_title, clean_title or raw_title, raw_artist, track_duration)
                    if pre_sc < MIN_ACCEPT_SCORE - 8.0:
                        continue
                else:
                    pre_sc = 0.0
                picked.append((pre_sc, song, arts, sdur))

            if not picked:
                return out
            if raw_title:
                picked.sort(key=lambda x: x[0], reverse=True)
            picked = picked[:max_lyric_fetches]

            def _fetch_one(entry: tuple[float, dict[str, Any], str, int]) -> dict[str, Any] | None:
                _, song, arts, sdur = entry
                sid = song.get("id")
                r2 = self._get_http().get(
                    "https://music.163.com/api/song/lyric",
                    params={"id": sid, "lv": 1, "tv": -1},
                    headers=hdrs,
                    timeout=_FAST_TIMEOUT,
                )
                if r2.status_code != 200:
                    return None
                lrc = (r2.json().get("lrc") or {}).get("lyric") or ""
                synced = parse_lrc(lrc)
                if not synced:
                    return None
                plain = "\n".join(ln["text"] for ln in synced)
                return {
                    "title": song.get("name") or query,
                    "artist": arts,
                    "duration": sdur,
                    "hasSynced": True,
                    "lineCount": len(synced),
                    "source": "NetEase",
                    "synced": synced,
                    "plain": plain,
                }

            if len(picked) == 1:
                one = _fetch_one(picked[0])
                if one:
                    out.append(one)
            else:
                with concurrent.futures.ThreadPoolExecutor(max_workers=len(picked)) as ne_pool:
                    for item in ne_pool.map(_fetch_one, picked):
                        if item:
                            out.append(item)
        except Exception:
            pass
        return out

    def _pull_ytm_public_lyrics(self, vid: str, match_title: str = "", match_artist: str = "", dur: int = 0) -> dict[str, Any] | None:
        pub = self._get_ytm_public()
        if pub is None:
            return None
        try:
            wp = pub.get_watch_playlist(videoId=vid, limit=1)
            lbid = (wp or {}).get("lyrics")
            if not lbid:
                return None
            try:
                ld = pub.get_lyrics(lbid, timestamps=True)
            except Exception:
                ld = pub.get_lyrics(lbid, timestamps=False)
            if not isinstance(ld, dict):
                return None
            raw_lyr = ld.get("lyrics")
            if ld.get("hasTimestamps") and isinstance(raw_lyr, list):
                synced: list[dict[str, Any]] = []
                for ln in raw_lyr:
                    txt = (getattr(ln, "text", None) or (ln.get("text") if isinstance(ln, dict) else "") or "").strip()
                    st_ms = getattr(ln, "start_time", None) if not isinstance(ln, dict) else ln.get("start_time")
                    if txt and st_ms is not None and not _CREDIT_LINE.match(txt):
                        synced.append({"time": round(float(st_ms) / 1000.0, 3), "text": txt})
                if len(synced) >= 4:
                    src_note = str(ld.get("source") or "")
                    src_lbl = "YTMusic (Musixmatch)" if "musixmatch" in src_note.lower() else "YTMusic Synced"
                    return {
                        "title": match_title,
                        "artist": match_artist,
                        "duration": dur,
                        "hasSynced": True,
                        "lineCount": len(synced),
                        "source": src_lbl,
                        "synced": synced,
                        "plain": "\n".join(x["text"] for x in synced),
                        "score": 91.0,
                    }
            if isinstance(raw_lyr, str) and raw_lyr.strip():
                plain = raw_lyr.strip()
                return {
                    "title": match_title,
                    "artist": match_artist,
                    "duration": dur,
                    "hasSynced": False,
                    "lineCount": len(plain.splitlines()),
                    "source": "YTMusic",
                    "synced": [],
                    "plain": plain,
                    "score": 68.0,
                }
        except Exception:
            pass
        return None

    def _ytmusic_search_fallback(
        self,
        video_id: str,
        clean_title: str = "",
        p_art: str = "",
        track_duration: int = 0,
    ) -> dict[str, Any] | None:
        if self._ytm is None or not clean_title:
            return None
        # Fallback: look up matching official YTM song (e.g. when playing an MV or upload) with strict <=6s duration check
        pub = self._get_ytm_public()
        if pub is None:
            return None
        try:
            q = f"{clean_title} {p_art}".strip()
            items = pub.search(q, filter="songs", limit=4) or []
            for it in items:
                cid = it.get("videoId")
                if not cid or cid == video_id:
                    continue
                ctitle = it.get("title") or ""
                carts = ", ".join(a.get("name", "") for a in (it.get("artists") or []) if isinstance(a, dict) and a.get("name"))
                cdur = int(it.get("duration_seconds") or 0)
                if not cdur and isinstance(it.get("duration"), str) and ":" in it["duration"]:
                    pts = it["duration"].split(":")
                    if len(pts) == 2 and pts[0].isdigit() and pts[1].isdigit():
                        cdur = int(pts[0]) * 60 + int(pts[1])
                if track_duration > 20 and cdur > 20 and abs(track_duration - cdur) > 6:
                    continue
                pseudo = {"title": ctitle, "artist": carts, "duration": cdur, "hasSynced": True, "lineCount": 20}
                if score_candidate(pseudo, clean_title, clean_title, p_art, track_duration) < 72.0:
                    continue
                hit = self._pull_ytm_public_lyrics(cid, ctitle, carts, cdur)
                if hit:
                    return hit
        except Exception:
            pass
        return None

    def _ytmusic_timed_or_plain(
        self,
        video_id: str,
        clean_title: str = "",
        p_art: str = "",
        track_duration: int = 0,
    ) -> dict[str, Any] | None:
        direct = self._pull_ytm_public_lyrics(video_id, clean_title, p_art, track_duration)
        if direct:
            return direct
        return self._ytmusic_search_fallback(video_id, clean_title, p_art, track_duration)

    def translate_lines(self, track_id: str, lines: list[str], mode: str = "vi") -> dict[str, Any]:
        """Translate or transliterate lyric lines and cache persistently inside lyrics_cache.json."""
        from .lyrics_translator import translate_or_romanize_lines

        clean_mode = mode if mode in ("vi", "en", "roman") else "vi"
        clean_lines = [str(x or "") for x in (lines or [])[:300]]
        if not clean_lines:
            return {"ok": True, "mode": clean_mode, "items": [], "cached": False}

        content = json.dumps(clean_lines, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        digest = hashlib.sha256(content).hexdigest()
        cache_key = f"{track_id or 'anon'}::{clean_mode}::{digest}"
        with self._lock:
            hit = self._translations_cache.get(cache_key)
            if isinstance(hit, dict) and isinstance(hit.get("items"), list) and len(hit["items"]) == len(clean_lines):
                return {
                    "ok": True,
                    "mode": clean_mode,
                    "items": hit["items"],
                    "provider": hit.get("provider") or "cache",
                    "srcLang": hit.get("srcLang") or "",
                    "cached": True,
                }

        res = translate_or_romanize_lines(self._get_http(), clean_lines, mode=clean_mode)
        items = res.get("items") or ["" for _ in clean_lines]
        if any(items):
            with self._lock:
                self._translations_cache[cache_key] = {
                    "ts": time.time(),
                    "items": items,
                    "provider": res.get("provider") or "",
                    "srcLang": res.get("srcLang") or "",
                }
            self._schedule_disk_save()
        return {
            "ok": True,
            "mode": clean_mode,
            "items": items,
            "provider": res.get("provider") or "",
            "srcLang": res.get("srcLang") or "",
            "cached": False,
        }

def _fast_disabled() -> bool:
    import os
    return os.environ.get("FAST_ANYTHING_DISABLE", "").strip().lower() in ("1", "true", "yes", "on")


# >>> fast-anything: backend.lyrics_service.score_candidate >>>
# Uses the verified Rust port. FAST_ANYTHING_DISABLE=1 runs the Python above instead.
# Undo with:  fast-anything disable backend.lyrics_service.score_candidate
def _fast_anything_load():
    import os, sys
    if _fast_disabled():
        return None
    lib = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.fast/lib"))
    if lib not in sys.path:
        sys.path.append(lib)
    try:
        from fa_backend_lyrics_service_score_candidate import score_candidate
    except ImportError:
        return None
    return score_candidate
score_candidate = _fast_anything_load() or score_candidate
del _fast_anything_load
# <<< fast-anything: backend.lyrics_service.score_candidate <<<

# >>> fast-anything: backend.lyrics_service.parse_lrc >>>
# Uses the verified Rust port. FAST_ANYTHING_DISABLE=1 runs the Python above instead.
# Undo with:  fast-anything disable backend.lyrics_service.parse_lrc
def _fast_anything_load():
    import os, sys
    if _fast_disabled():
        return None
    lib = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.fast/lib"))
    if lib not in sys.path:
        sys.path.append(lib)
    try:
        from fa_backend_lyrics_service_parse_lrc import parse_lrc
    except ImportError:
        return None
    return parse_lrc
parse_lrc = _fast_anything_load() or parse_lrc
del _fast_anything_load
# <<< fast-anything: backend.lyrics_service.parse_lrc <<<

# >>> fast-anything: backend.lyrics_service.build_query_variants >>>
# Uses the verified Rust port. FAST_ANYTHING_DISABLE=1 runs the Python above instead.
# Undo with:  fast-anything disable backend.lyrics_service.build_query_variants
def _fast_anything_load():
    import os, sys
    if _fast_disabled():
        return None
    lib = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.fast/lib"))
    if lib not in sys.path:
        sys.path.append(lib)
    try:
        from fa_backend_lyrics_service_build_query_variants import build_query_variants
    except ImportError:
        return None
    return build_query_variants
build_query_variants = _fast_anything_load() or build_query_variants
del _fast_anything_load
# <<< fast-anything: backend.lyrics_service.build_query_variants <<<

# >>> fast-anything: backend.lyrics_service.parse_json3_events >>>
# Uses the verified Rust port. FAST_ANYTHING_DISABLE=1 runs the Python above instead.
# Undo with:  fast-anything disable backend.lyrics_service.parse_json3_events
def _fast_anything_load():
    import os, sys
    if _fast_disabled():
        return None
    lib = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.fast/lib"))
    if lib not in sys.path:
        sys.path.append(lib)
    try:
        from fa_backend_lyrics_service_parse_json3_events import parse_json3_events
    except ImportError:
        return None
    return parse_json3_events
parse_json3_events = _fast_anything_load() or parse_json3_events
del _fast_anything_load
# <<< fast-anything: backend.lyrics_service.parse_json3_events <<<

# >>> fast-anything: backend.lyrics_service.clean_track_title >>>
# Uses the verified Rust port. FAST_ANYTHING_DISABLE=1 runs the Python above instead.
# Undo with:  fast-anything disable backend.lyrics_service.clean_track_title
def _fast_anything_load():
    import os, sys
    if _fast_disabled():
        return None
    lib = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.fast/lib"))
    if lib not in sys.path:
        sys.path.append(lib)
    try:
        from fa_backend_lyrics_service_clean_track_title import clean_track_title
    except ImportError:
        return None
    return clean_track_title
clean_track_title = _fast_anything_load() or clean_track_title
del _fast_anything_load
# <<< fast-anything: backend.lyrics_service.clean_track_title <<<
