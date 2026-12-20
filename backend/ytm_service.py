"""YouTube Music metadata service with automatic Spotube cookie auth + TTL caching."""
from __future__ import annotations

import concurrent.futures
import json
import re
import threading
import time
import unicodedata
from pathlib import Path
from typing import Any

import requests
from ytmusicapi import YTMusic

from .spotube_sync import build_ytmusic_headers, extract_ytmusic_cookies, upgrade_thumb_url

_HOME_CACHE_FILE = Path(__file__).resolve().parent.parent / "data" / "home_cache.json"


class _FastTimeoutSession(requests.Session):
    """Requests session enforcing a crisp timeout so YouTube Music never stalls for 30s."""

    def __init__(self, default_timeout: tuple[float, float] = (5.0, 9.0)) -> None:
        super().__init__()
        self._default_timeout = default_timeout
        adapter = requests.adapters.HTTPAdapter(pool_connections=10, pool_maxsize=20)
        self.mount("https://", adapter)
        self.mount("http://", adapter)

    def request(self, *args, **kwargs):
        kwargs.setdefault("timeout", self._default_timeout)
        return super().request(*args, **kwargs)


def _parse_duration(val: Any) -> int:
    if isinstance(val, (int, float)):
        return int(val)
    if not isinstance(val, str):
        return 0
    parts = val.strip().split(":")
    try:
        nums = [int(p) for p in parts]
        if len(nums) == 2:
            return nums[0] * 60 + nums[1]
        if len(nums) == 3:
            return nums[0] * 3600 + nums[1] * 60 + nums[2]
    except ValueError:
        pass
    return 0


def _pick_thumb(thumbs: list[dict[str, Any]] | None, size: int = 544) -> str:
    if not thumbs:
        return ""
    best = sorted(thumbs, key=lambda t: int(t.get("width", 0) or 0), reverse=True)[0]
    return upgrade_thumb_url(best.get("url", ""), size=size)


def normalize_track(item: dict[str, Any], fallback_thumb: str = "", fallback_album: str = "") -> dict[str, Any] | None:
    vid = item.get("videoId")
    if not vid:
        return None
    artists_list = item.get("artists") or []
    artists = [a.get("name", "") for a in artists_list if isinstance(a, dict) and a.get("name")]
    if not artists and isinstance(item.get("author"), str):
        artists = [item["author"]]
    album_obj = item.get("album")
    album_name = fallback_album
    if isinstance(album_obj, dict) and album_obj.get("name"):
        album_name = album_obj["name"]
    elif isinstance(album_obj, str) and album_obj:
        album_name = album_obj

    dur = item.get("duration_seconds")
    if dur is None:
        dur = _parse_duration(item.get("duration") or item.get("length") or 0)
    thumb = _pick_thumb(item.get("thumbnails") or item.get("thumbnail")) or fallback_thumb
    if not thumb and vid:
        thumb = f"https://i.ytimg.com/vi/{vid}/hqdefault.jpg"
    out = {
        "id": vid,
        "title": item.get("title", "Unknown Track"),
        "artist": ", ".join(artists) if artists else "Unknown Artist",
        "album": album_name,
        "duration": int(dur or 0),
        "thumbnail": thumb,
        "source": "ytm",
    }
    if item.get("setVideoId"):
        out["setVideoId"] = str(item["setVideoId"])
    return out


_NOISE_TAIL_RE = re.compile(
    r"\s*[/\-–—|｜]\s*(?:official|m/?v|music\s*video|lyrics?|audio|speed\s*up|sped\s*up|slowed|reverb|"
    r"remix|rmx|cover|live|liveband|karaoke|instrumental|remake|ver\.?|version|hd|4k|prod\.?|ft\.?|feat\.?).*$",
    re.I,
)
_BRACKETS_RE = re.compile(r"\s*[\(\[\【][^)\]\】]*[\)\]\】]")
_JUNK_WORDS_RE = re.compile(
    r"\b(?:official|m/?v|music\s*video|lyrics?\s*video|lyrics?|audio|video|hd|4k|hq|remix|rmx|"
    r"cover|live|acoustic|speed\s*up|sped\s*up|slowed|reverb|karaoke|vietsub|engsub|ft\.?|feat\.?)\b",
    re.I,
)
_GENERIC_ARTIST_RE = re.compile(
    r"^(?:unknown artist|youtube|official|various artists)$|\b(?:lyrics?|tv|channel|vevo|topic|remix|karaoke|vibes?)\b",
    re.I,
)
_RADIO_JUNK_RE = re.compile(
    r"\b(?:karaoke|beat(?:\s+chuan|\s+goc|\s+hat)?|instrumental|nonstop|lien\s*khuc|tuyen\s*tap|"
    r"1\s*h(?:our)?|2\s*h(?:our)?|10\s*h(?:our)?|\d+\s*(?:hours?|gio|tieng)|"
    r"podcast|reaction|review|interview|phong\s*van|teaser|trailer|behind\s+the\s+scenes|"
    r"making\s+of|audiobook|shorts?|full\s+album|tap\s*\d+|ep\.?\s*\d+)\b",
    re.I,
)
_RADIO_ALT_STYLE_RE = re.compile(
    r"\b(?:speed\s*up|sped\s*up|slowed|reverb|nightcore|8d\s*audio|8d|bass\s*boosted|chipmunk)\b",
    re.I,
)
_RADIO_MIN_DURATION_SEC = 75
_RADIO_MAX_DURATION_SEC = 600


def is_junk_radio_track(track: dict[str, Any], seed_title: str = "", seed_duration: int = 0) -> bool:
    """Filter karaoke, mixes, podcasts, extreme durations, and unwanted speed-up/slowed edits."""
    title = str(track.get("title") or "").strip()
    if not title:
        return True
    folded_title = _fold_ascii(title)
    folded_seed = _fold_ascii(seed_title or "")
    if _RADIO_JUNK_RE.search(folded_title) and not _RADIO_JUNK_RE.search(folded_seed):
        return True
    if _RADIO_ALT_STYLE_RE.search(folded_title) and not _RADIO_ALT_STYLE_RE.search(folded_seed):
        return True
    dur = int(track.get("duration") or 0)
    if dur > 0:
        if dur < _RADIO_MIN_DURATION_SEC:
            return True
        max_dur = max(_RADIO_MAX_DURATION_SEC, int(seed_duration * 1.4)) if seed_duration > 540 else _RADIO_MAX_DURATION_SEC
        if dur > max_dur:
            return True
    return False


def _filter_radio_candidates(
    candidates: list[dict[str, Any]],
    *,
    seed_id: str,
    seed_title: str = "",
    seed_artist: str = "",
    seed_duration: int = 0,
    exclude_ids: set[str] | None = None,
    early_skipped_ids: set[str] | None = None,
    bad_ids: set[str] | None = None,
    max_per_artist: int = 2,
    limit: int = 20,
) -> list[dict[str, Any]]:
    p_art = _primary_artist_name(seed_artist)
    p_art_toks = set(re.findall(r"[a-z0-9]+|[\u3040-\u9fff\uac00-\ud7af]+", _fold_ascii(p_art))) if p_art else set()
    seed_toks = _title_tokens(seed_title)
    if p_art_toks and (seed_toks - p_art_toks):
        seed_toks = seed_toks - p_art_toks
    seed_joined = re.sub(r"[^a-z0-9\u3040-\u9fff\uac00-\ud7af]", "", _fold_ascii(seed_title))

    blocked = set(exclude_ids or ())
    blocked.add(seed_id)
    if bad_ids:
        blocked |= set(bad_ids)
    skipped = set(early_skipped_ids or ())

    seen_ids: set[str] = set(blocked)
    seen_titles: list[set[str]] = [seed_toks] if seed_toks else []
    artist_counts: dict[str, int] = {}
    preferred: list[dict[str, Any]] = []
    deprioritized: list[dict[str, Any]] = []

    for tr in candidates:
        if not tr:
            continue
        cid = str(tr.get("id") or "").strip()
        if not cid or cid in seen_ids:
            continue
        if is_junk_radio_track(tr, seed_title=seed_title, seed_duration=seed_duration):
            continue
        ctitle = str(tr.get("title") or "")
        if seed_toks and _same_song_title(seed_toks, seed_joined, ctitle, p_art_toks):
            continue
        ctoks = _title_tokens(ctitle) - p_art_toks
        if not ctoks:
            ctoks = _title_tokens(ctitle)
        is_dup_title = any(
            prev and ctoks and (len(prev & ctoks) / min(len(prev), len(ctoks))) >= 0.78
            for prev in seen_titles
        )
        if is_dup_title:
            continue
        o_art = _fold_ascii(_primary_artist_name(tr.get("artist") or ""))
        if o_art and max_per_artist > 0 and artist_counts.get(o_art, 0) >= max_per_artist:
            continue
        seen_ids.add(cid)
        if ctoks:
            seen_titles.append(ctoks)
        if o_art:
            artist_counts[o_art] = artist_counts.get(o_art, 0) + 1
        if cid in skipped:
            deprioritized.append(tr)
        else:
            preferred.append(tr)

    # Prefer official YTM audio source on ties while preserving watch-playlist rank order
    preferred.sort(key=lambda t: 0 if t.get("source") == "ytm" else 1)
    result = preferred[:limit]
    if len(result) < limit:
        result.extend(deprioritized[: max(0, limit - len(result))])
    return result


def _fold_ascii(s: str) -> str:
    s = (s or "").lower().replace("đ", "d")
    s = unicodedata.normalize("NFKD", s)
    return "".join(ch for ch in s if not unicodedata.combining(ch))


def _title_tokens(title: str) -> set[str]:
    t = (title or "").strip()
    if "|" in t or "｜" in t:
        left = re.split(r"[|｜]", t, maxsplit=1)[0].strip()
        if len(left) >= 2:
            t = left
    t = _BRACKETS_RE.sub(" ", t)
    t = _NOISE_TAIL_RE.sub("", t)
    t = _JUNK_WORDS_RE.sub(" ", t)
    folded = _fold_ascii(t)
    toks = re.findall(r"[a-z0-9]+|[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]+", folded)
    return {w for w in toks if len(w) > 0}


def _primary_artist_name(artist: str) -> str:
    s = (artist or "").strip()
    s = re.sub(r"\s*-\s*Topic$", "", s, flags=re.I)
    s = re.split(r"[,&×/]|//|feat\.?|ft\.?", s, maxsplit=1, flags=re.I)[0].strip()
    return s


def _same_song_title(toks_a: set[str], joined_a: str, title_b: str, artist_toks: set[str] | None = None) -> bool:
    toks_b = _title_tokens(title_b)
    if artist_toks:
        # Remove artist tokens if YouTube title prefixed "<Artist> - <Song>"
        cleaned_b = toks_b - artist_toks
        if cleaned_b:
            toks_b = cleaned_b
        cleaned_a = toks_a - artist_toks
        if cleaned_a:
            toks_a = cleaned_a
    if not toks_a or not toks_b:
        return False
    joined_b = re.sub(r"[^a-z0-9\u3040-\u9fff\uac00-\ud7af]", "", _fold_ascii(title_b))
    if joined_a and len(joined_a) >= 4 and (joined_a in joined_b or joined_b in joined_a):
        return True
    inter = toks_a & toks_b
    overlap = len(inter) / min(len(toks_a), len(toks_b))
    return overlap >= 0.72


class YTMService:
    def __init__(self) -> None:
        self._lock = threading.RLock()
        self._cache: dict[str, tuple[float, Any]] = {}
        self._refreshing_home = False
        self._search_http = _FastTimeoutSession(default_timeout=(1.8, 2.2))
        self._ytm_public = YTMusic(language="en", requests_session=_FastTimeoutSession())
        self._ytm_auth: YTMusic | None = None
        self._authenticated = False
        self._init_auth()
        self._load_home_disk_cache()

    def _init_auth(self) -> None:
        cookies = extract_ytmusic_cookies()
        if not cookies:
            self._ytm_auth = None
            self._authenticated = False
            return
        try:
            headers = build_ytmusic_headers(cookies)
            self._ytm_auth = YTMusic(auth=headers, language="en", requests_session=_FastTimeoutSession())
            self._authenticated = True
        except Exception:
            self._ytm_auth = None
            self._authenticated = False

    def _load_home_disk_cache(self) -> None:
        if _HOME_CACHE_FILE.exists():
            try:
                obj = json.loads(_HOME_CACHE_FILE.read_text(encoding="utf-8"))
                secs = obj.get("sections") or []
                if secs:
                    self._cache["home_stale"] = (float(obj.get("ts") or 0), secs)
            except Exception:
                pass

    def _save_home_disk_cache(self, sections: list[dict[str, Any]]) -> None:
        if not sections:
            return
        try:
            _HOME_CACHE_FILE.parent.mkdir(parents=True, exist_ok=True)
            tmp = _HOME_CACHE_FILE.with_suffix(".tmp")
            tmp.write_text(
                json.dumps({"ts": time.time(), "sections": sections}, ensure_ascii=False),
                encoding="utf-8",
            )
            tmp.replace(_HOME_CACHE_FILE)
        except Exception:
            pass

    def prewarm_async(self) -> None:
        """Silently pre-warm full Home (12 shelves) & Library playlists on app boot."""
        def _run():
            try:
                self._fetch_and_store_home(limit=12)
            except Exception:
                pass
            if self._authenticated:
                try:
                    self.get_library_playlists()
                except Exception:
                    pass
        threading.Thread(target=_run, daemon=True, name="ytm-prewarm").start()

    def refresh_auth(self) -> bool:
        with self._lock:
            self._init_auth()
            self._cache.clear()
            try:
                _HOME_CACHE_FILE.unlink(missing_ok=True)
            except Exception:
                pass
            if self._authenticated:
                self.prewarm_async()
            return self._authenticated

    @property
    def is_authenticated(self) -> bool:
        return self._authenticated

    def _client(self) -> YTMusic:
        return self._ytm_auth if self._ytm_auth is not None else self._ytm_public

    def _cached(self, key: str, ttl: float, fn):
        now = time.time()
        with self._lock:
            hit = self._cache.get(key)
            if hit and (now - hit[0]) < ttl:
                return hit[1]
        data = fn()
        with self._lock:
            self._cache[key] = (now, data)
        return data

    def _parse_home_raw(self, raw: Any) -> list[dict[str, Any]]:
        sections: list[dict[str, Any]] = []
        for sec in raw or []:
            title = sec.get("title", "Recommended")
            items: list[dict[str, Any]] = []
            for it in sec.get("contents") or []:
                if not isinstance(it, dict):
                    continue
                if it.get("videoId"):
                    tr = normalize_track(it)
                    if tr:
                        items.append({"kind": "track", **tr})
                elif it.get("playlistId"):
                    items.append(
                        {
                            "kind": "playlist",
                            "id": it["playlistId"],
                            "title": it.get("title", "Playlist"),
                            "subtitle": it.get("description")
                            or ", ".join(
                                a.get("name", "") for a in (it.get("author") or []) if isinstance(a, dict)
                            ),
                            "thumbnail": _pick_thumb(it.get("thumbnails")),
                        }
                    )
                elif it.get("browseId"):
                    bid = it["browseId"]
                    kind = "album" if str(bid).startswith("MPRE") else "artist" if str(bid).startswith("UC") else "playlist"
                    artists = [a.get("name", "") for a in (it.get("artists") or []) if isinstance(a, dict)]
                    items.append(
                        {
                            "kind": kind,
                            "id": bid,
                            "title": it.get("title", ""),
                            "subtitle": ", ".join(artists) or it.get("year") or it.get("subscribers") or "",
                            "thumbnail": _pick_thumb(it.get("thumbnails")),
                        }
                    )
            if items:
                sections.append({"title": title, "items": items})
        return sections

    def _fetch_and_store_home(self, limit: int = 12) -> list[dict[str, Any]]:
        raw = self._client().get_home(limit=limit)
        sections = self._parse_home_raw(raw)
        if sections:
            now = time.time()
            with self._lock:
                self._cache["home"] = (now, sections)
                self._cache["home_stale"] = (now, sections)
            self._save_home_disk_cache(sections)
        return sections

    def get_home(self, limit: int = 12, force_refresh: bool = False) -> list[dict[str, Any]]:
        now = time.time()
        if not force_refresh:
            with self._lock:
                fresh = self._cache.get("home")
                if fresh and (now - fresh[0]) < 300 and len(fresh[1]) >= min(limit, 8):
                    return fresh[1]
                stale = self._cache.get("home_stale")
                if stale and stale[1]:
                    # Stale-while-revalidate: return cached Home in <5ms, upgrade/refresh silently in background!
                    if not self._refreshing_home:
                        self._refreshing_home = True

                        def _bg_refresh():
                            try:
                                self._fetch_and_store_home(limit=limit)
                            except Exception:
                                pass
                            finally:
                                self._refreshing_home = False

                        threading.Thread(target=_bg_refresh, daemon=True).start()
                    return stale[1]

        try:
            return self._fetch_and_store_home(limit=limit)
        except Exception:
            # Fallback to stale disk cache or fast public feed instead of empty error page
            with self._lock:
                stale = self._cache.get("home_stale")
                if stale and stale[1]:
                    return stale[1]
            if self._ytm_auth is not None:
                raw_pub = self._ytm_public.get_home(limit=2)
                return self._parse_home_raw(raw_pub)
            raise

    def search(self, query: str, filter_type: str = "songs", limit: int = 25) -> list[dict[str, Any]]:
        q = query.strip()
        if not q:
            return []
        # Direct YouTube / YouTube Music URL paste support
        yt_url_m = re.search(
            r"(?:youtube\.com/watch\?.*?v=|youtu\.be/|music\.youtube\.com/watch\?.*?v=)([A-Za-z0-9_-]{11})",
            q,
        )
        if yt_url_m:
            vid = yt_url_m.group(1)
            return self._resolve_single_video_as_result(vid)

        if filter_type == "youtube":
            return self.search_youtube(q, limit=limit)

        key = f"search:{filter_type}:{q.lower()}:{limit}"

        def _fetch():
            ft = filter_type if filter_type in ("songs", "videos", "albums", "artists", "playlists") else "songs"
            # Always use the unauthenticated client for search so live-as-you-type queries
            # and background alternate lookups never pollute the user's YouTube search history.
            raw = self._ytm_public.search(q, filter=ft, limit=limit)
            out: list[dict[str, Any]] = []
            for it in raw or []:
                if ft in ("songs", "videos"):
                    tr = normalize_track(it)
                    if tr:
                        out.append({"kind": "track", **tr})
                elif ft == "albums":
                    bid = it.get("browseId")
                    if bid:
                        artists = [a.get("name", "") for a in (it.get("artists") or []) if isinstance(a, dict)]
                        out.append(
                            {
                                "kind": "album",
                                "id": bid,
                                "title": it.get("title", ""),
                                "subtitle": " • ".join(filter(None, [", ".join(artists), it.get("year", "")])),
                                "thumbnail": _pick_thumb(it.get("thumbnails")),
                            }
                        )
                elif ft == "artists":
                    bid = it.get("browseId")
                    if bid:
                        out.append(
                            {
                                "kind": "artist",
                                "id": bid,
                                "title": it.get("artist") or it.get("title") or "",
                                "subtitle": it.get("subscribers") or "Artist",
                                "thumbnail": _pick_thumb(it.get("thumbnails")),
                            }
                        )
                elif ft == "playlists":
                    pid = it.get("browseId") or it.get("playlistId")
                    if pid:
                        pid = re.sub(r"^VL", "", str(pid))
                        out.append(
                            {
                                "kind": "playlist",
                                "id": pid,
                                "title": it.get("title", ""),
                                "subtitle": it.get("author") or f"{it.get('itemCount', '')} tracks",
                                "thumbnail": _pick_thumb(it.get("thumbnails")),
                            }
                        )
            return out

        return self._cached(key, 120, _fetch)

    def _resolve_single_video_as_result(self, video_id: str) -> list[dict[str, Any]]:
        key = f"ytvid:{video_id}"

        def _fetch():
            try:
                r = requests.get(
                    f"https://www.youtube.com/oembed?url=https://www.youtube.com/watch?v={video_id}&format=json",
                    timeout=5,
                )
                if r.status_code == 200:
                    d = r.json()
                    return [
                        {
                            "kind": "track",
                            "id": video_id,
                            "title": d.get("title") or video_id,
                            "artist": d.get("author_name") or "YouTube",
                            "album": "YouTube",
                            "duration": 0,
                            "thumbnail": f"https://i.ytimg.com/vi/{video_id}/hqdefault.jpg",
                            "source": "yt",
                        }
                    ]
            except Exception:
                pass
            return [
                {
                    "kind": "track",
                    "id": video_id,
                    "title": f"YouTube Video ({video_id})",
                    "artist": "YouTube",
                    "album": "YouTube",
                    "duration": 0,
                    "thumbnail": f"https://i.ytimg.com/vi/{video_id}/hqdefault.jpg",
                    "source": "yt",
                }
            ]

        return self._cached(key, 300, _fetch)

    def search_youtube(self, query: str, limit: int = 25) -> list[dict[str, Any]]:
        """Parallel race: www.youtube.com Innertube + music.youtube.com videos (<0.7s, never stalls)."""
        q = query.strip()
        if not q:
            return []
        key = f"yt_search:{q.lower()}:{limit}"

        def _query_web_innertube() -> list[dict[str, Any]]:
            items: list[dict[str, Any]] = []
            r = self._search_http.post(
                "https://www.youtube.com/youtubei/v1/search?prettyPrint=false",
                json={
                    "context": {
                        "client": {
                            "clientName": "WEB",
                            "clientVersion": "2.20241126.01.00",
                            "hl": "vi",
                            "gl": "VN",
                        }
                    },
                    "query": q,
                },
                headers={"User-Agent": "Mozilla/5.0", "Content-Type": "application/json"},
                timeout=(1.8, 2.2),
            )
            if r.status_code != 200:
                return items
            data = r.json()
            sections = (
                data.get("contents", {})
                .get("twoColumnSearchResultsRenderer", {})
                .get("primaryContents", {})
                .get("sectionListRenderer", {})
                .get("contents", [])
            )
            for sec in sections:
                for item in (sec.get("itemSectionRenderer", {}).get("contents") or []):
                    vr = item.get("videoRenderer")
                    if not vr:
                        continue
                    vid = vr.get("videoId")
                    if not vid:
                        continue
                    title = "".join(x.get("text", "") for x in vr.get("title", {}).get("runs", []))
                    author = "".join(x.get("text", "") for x in vr.get("ownerText", {}).get("runs", []))
                    dur_txt = vr.get("lengthText", {}).get("simpleText", "")
                    dur_sec = _parse_duration(dur_txt)
                    if dur_sec <= 0:
                        continue
                    items.append(
                        {
                            "kind": "track",
                            "id": vid,
                            "title": title or "YouTube Video",
                            "artist": author or "YouTube",
                            "album": "YouTube",
                            "duration": dur_sec,
                            "thumbnail": f"https://i.ytimg.com/vi/{vid}/hqdefault.jpg",
                            "source": "yt",
                        }
                    )
                    if len(items) >= limit:
                        return items
            return items

        def _query_ytm_videos() -> list[dict[str, Any]]:
            items: list[dict[str, Any]] = []
            # Unauthenticated search keeps the user's personal YouTube history clean.
            raw_vids = self._ytm_public.search(q, filter="videos", limit=limit)
            for it in raw_vids or []:
                tr = normalize_track(it)
                if tr:
                    tr["source"] = "yt"
                    items.append({"kind": "track", **tr})
            return items

        def _fetch():
            web_items: list[dict[str, Any]] = []
            ytm_items: list[dict[str, Any]] = []
            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                f_web = pool.submit(_query_web_innertube)
                f_ytm = pool.submit(_query_ytm_videos)
                try:
                    ytm_items = f_ytm.result(timeout=4.5)
                except Exception:
                    ytm_items = []
                try:
                    web_items = f_web.result(timeout=2.6)
                except Exception:
                    web_items = []

            merged: list[dict[str, Any]] = []
            seen: set[str] = set()
            for it in web_items + ytm_items:
                vid = it.get("id")
                if vid and vid not in seen:
                    seen.add(vid)
                    merged.append(it)
                    if len(merged) >= limit:
                        break
            return merged

        return self._cached(key, 120, _fetch)

    def get_library_playlists(self) -> list[dict[str, Any]]:
        if not self._authenticated or not self._ytm_auth:
            return []

        def _fetch():
            pls = self._ytm_auth.get_library_playlists(limit=50)
            out = []
            for p in pls or []:
                pid = p.get("playlistId")
                if not pid:
                    continue
                out.append(
                    {
                        "kind": "playlist",
                        "id": pid,
                        "title": p.get("title", "Playlist"),
                        "subtitle": f"{p.get('count', '')} tracks" if p.get("count") else (p.get("description") or "YouTube Music"),
                        "thumbnail": _pick_thumb(p.get("thumbnails")),
                    }
                )
            return out

        return self._cached("lib_playlists", 120, _fetch)

    def get_liked_songs(self, limit: int = 100) -> dict[str, Any]:
        if not self._authenticated or not self._ytm_auth:
            return {"title": "Liked Songs", "subtitle": "Not signed in", "thumbnail": "", "tracks": []}

        def _fetch():
            data = self._ytm_auth.get_liked_songs(limit=limit)
            tracks = []
            for it in (data or {}).get("tracks") or []:
                tr = normalize_track(it)
                if tr:
                    tracks.append(tr)
            thumb = tracks[0]["thumbnail"] if tracks else ""
            return {
                "id": "LM",
                "title": "Liked Music",
                "subtitle": f"{len(tracks)} liked tracks",
                "thumbnail": thumb,
                "tracks": tracks,
            }

        return self._cached("liked_songs", 120, _fetch)

    def get_library_albums(self) -> list[dict[str, Any]]:
        if not self._authenticated or not self._ytm_auth:
            return []

        def _fetch():
            albs = self._ytm_auth.get_library_albums(limit=50)
            out = []
            for a in albs or []:
                bid = a.get("browseId")
                if not bid:
                    continue
                artists = [x.get("name", "") for x in (a.get("artists") or []) if isinstance(x, dict)]
                out.append(
                    {
                        "kind": "album",
                        "id": bid,
                        "title": a.get("title", ""),
                        "subtitle": ", ".join(artists) or a.get("year") or "",
                        "thumbnail": _pick_thumb(a.get("thumbnails")),
                    }
                )
            return out

        return self._cached("lib_albums", 180, _fetch)

    def get_library_artists(self) -> list[dict[str, Any]]:
        if not self._authenticated or not self._ytm_auth:
            return []

        def _fetch():
            arts = self._ytm_auth.get_library_subscriptions(limit=50)
            if not arts:
                arts = self._ytm_auth.get_library_artists(limit=50)
            out = []
            for a in arts or []:
                bid = a.get("browseId")
                if not bid:
                    continue
                out.append(
                    {
                        "kind": "artist",
                        "id": bid,
                        "title": a.get("artist") or a.get("title") or "",
                        "subtitle": a.get("subscribers") or "Artist",
                        "thumbnail": _pick_thumb(a.get("thumbnails")),
                    }
                )
            return out

        return self._cached("lib_artists", 180, _fetch)

    def get_playlist(self, playlist_id: str, limit: int = 120) -> dict[str, Any]:
        pid = re.sub(r"^VL", "", playlist_id)

        def _fetch():
            data = self._client().get_playlist(pid, limit=limit)
            tracks = []
            for it in (data or {}).get("tracks") or []:
                tr = normalize_track(it)
                if tr:
                    tracks.append(tr)
            thumb = _pick_thumb((data or {}).get("thumbnails")) or (tracks[0]["thumbnail"] if tracks else "")
            author = (data or {}).get("author")
            author_name = author.get("name", "") if isinstance(author, dict) else (str(author) if author else "")
            return {
                "id": pid,
                "title": (data or {}).get("title", "Playlist"),
                "description": (data or {}).get("description") or "",
                "subtitle": " • ".join(filter(None, [author_name, f"{len(tracks)} tracks"])),
                "thumbnail": thumb,
                "tracks": tracks,
                "editable": bool((data or {}).get("owned")),
                "isLocal": False,
            }

        return self._cached(f"pl:{pid}", 180, _fetch)

    def get_album(self, browse_id: str) -> dict[str, Any]:
        def _fetch():
            data = self._client().get_album(browse_id)
            thumb = _pick_thumb((data or {}).get("thumbnails"))
            title = (data or {}).get("title", "Album")
            artists = [a.get("name", "") for a in ((data or {}).get("artists") or []) if isinstance(a, dict)]
            tracks = []
            for it in (data or {}).get("tracks") or []:
                tr = normalize_track(it, fallback_thumb=thumb, fallback_album=title)
                if tr:
                    tracks.append(tr)
            return {
                "id": browse_id,
                "title": title,
                "subtitle": " • ".join(filter(None, [", ".join(artists), (data or {}).get("year", ""), f"{len(tracks)} tracks"])),
                "thumbnail": thumb,
                "tracks": tracks,
            }

        return self._cached(f"alb:{browse_id}", 300, _fetch)

    def get_artist(self, channel_id: str) -> dict[str, Any]:
        def _fetch():
            data = self._client().get_artist(channel_id)
            thumb = _pick_thumb((data or {}).get("thumbnails"))
            tracks = []
            songs_sec = (data or {}).get("songs") or {}
            for it in songs_sec.get("results") or []:
                tr = normalize_track(it)
                if tr:
                    tracks.append(tr)
            return {
                "id": channel_id,
                "title": (data or {}).get("name", "Artist"),
                "subtitle": (data or {}).get("subscribers") or f"{len(tracks)} top songs",
                "thumbnail": thumb,
                "tracks": tracks,
            }

        return self._cached(f"art:{channel_id}", 300, _fetch)

    def find_playable_alternates(
        self,
        video_id: str,
        title: str,
        artist: str = "",
        duration: int = 0,
        exclude_ids: set[str] | None = None,
        limit: int = 4,
    ) -> list[dict[str, Any]]:
        """Search YouTube Music songs for equivalent official audio uploads when a videoId is blocked."""
        clean_title = re.sub(r"\s*[\(\[\【][^)\]\】]*[\)\]\】]", " ", title or "").strip()
        clean_title = _NOISE_TAIL_RE.sub("", clean_title).strip() or (title or "").strip()
        if not clean_title:
            return []
        p_art = _primary_artist_name(artist)
        use_art = bool(p_art and not _GENERIC_ARTIST_RE.search(p_art))
        query = f"{clean_title} {p_art}".strip() if use_art else clean_title
        blocked = set(exclude_ids or ())
        blocked.add(video_id)

        seed_toks = _title_tokens(clean_title)
        art_toks = set(re.findall(r"[a-z0-9]+|[\u3040-\u9fff\uac00-\ud7af]+", _fold_ascii(p_art))) if use_art else set()
        if art_toks and (seed_toks - art_toks):
            seed_toks = seed_toks - art_toks
        seed_joined = re.sub(r"[^a-z0-9\u3040-\u9fff\uac00-\ud7af]", "", _fold_ascii(clean_title))

        try:
            raw = self.search(query, filter_type="songs", limit=10)
        except Exception:
            return []

        scored: list[tuple[float, dict[str, Any]]] = []
        for cand in raw or []:
            cid = str(cand.get("id") or "").strip()
            if not cid or cid in blocked:
                continue
            ctitle = str(cand.get("title") or "")
            if is_junk_radio_track(cand, seed_title=clean_title, seed_duration=duration):
                continue
            if not _same_song_title(seed_toks, seed_joined, ctitle, art_toks):
                continue
            score = 10.0
            if cand.get("source") == "ytm":
                score += 4.0
            c_art_toks = set(
                re.findall(r"[a-z0-9]+|[\u3040-\u9fff\uac00-\ud7af]+", _fold_ascii(cand.get("artist") or ""))
            )
            if art_toks and c_art_toks:
                overlap = len(art_toks & c_art_toks) / max(1, len(art_toks))
                score += overlap * 8.0
                if overlap == 0:
                    score -= 6.0
            cdur = int(cand.get("duration") or 0)
            if duration > 0 and cdur > 0:
                diff = abs(cdur - duration)
                if diff <= 5:
                    score += 8.0
                elif diff <= 12:
                    score += 4.0
                elif diff <= 25:
                    score += 0.0
                else:
                    continue
            if score >= 12.0:
                scored.append((score, cand))
        scored.sort(key=lambda pair: pair[0], reverse=True)
        return [c for _, c in scored[:limit]]

    def get_radio_tracks(
        self,
        video_id: str,
        limit: int = 20,
        *,
        title: str = "",
        artist: str = "",
        duration: int = 0,
        exclude_ids: set[str] | None = None,
        early_skipped_ids: set[str] | None = None,
        bad_ids: set[str] | None = None,
    ) -> list[dict[str, Any]]:
        """Fetch Endless Playback / Radio recommendations filtered for quality, diversity, and playability."""
        def _fetch_raw():
            try:
                wp = self._client().get_watch_playlist(videoId=video_id, limit=max(limit + 12, 30), radio=True)
            except Exception:
                wp = self._client().get_watch_playlist(videoId=video_id, limit=max(limit + 12, 30))
            tracks = []
            for it in (wp or {}).get("tracks") or []:
                tr = normalize_track(it)
                if tr and tr["id"] != video_id:
                    tracks.append(tr)
            return tracks

        raw_tracks = self._cached(f"radio:{video_id}", 600, _fetch_raw)
        return _filter_radio_candidates(
            raw_tracks,
            seed_id=video_id,
            seed_title=title,
            seed_artist=artist,
            seed_duration=duration,
            exclude_ids=exclude_ids,
            early_skipped_ids=early_skipped_ids,
            bad_ids=bad_ids,
            max_per_artist=2,
            limit=limit,
        )

    def get_hybrid_radio(
        self,
        video_id: str,
        title: str = "",
        artist: str = "",
        limit: int = 18,
        *,
        duration: int = 0,
        exclude_ids: set[str] | None = None,
        early_skipped_ids: set[str] | None = None,
        bad_ids: set[str] | None = None,
    ) -> list[dict[str, Any]]:
        """Build a balanced, junk-free Up-Next queue: 3-4 other tracks by the same artist + diverse artists."""
        raw_key = f"hybrid_raw:{video_id}"

        def _fetch_raw():
            p_art = _primary_artist_name(artist)
            has_real_artist = bool(len(p_art) >= 2 and not _GENERIC_ARTIST_RE.search(p_art))

            def _pull_wp():
                try:
                    wp = self._client().get_watch_playlist(videoId=video_id, limit=32, radio=True)
                    return [t for t in (normalize_track(it) for it in ((wp or {}).get("tracks") or [])) if t]
                except Exception:
                    try:
                        wp = self._client().get_watch_playlist(videoId=video_id, limit=32)
                        return [t for t in (normalize_track(it) for it in ((wp or {}).get("tracks") or [])) if t]
                    except Exception:
                        return []

            def _pull_artist():
                if not has_real_artist:
                    return []
                try:
                    raw = self._ytm_public.search(p_art, filter="songs", limit=12)
                    return [t for t in (normalize_track(it) for it in (raw or [])) if t]
                except Exception:
                    return []

            with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                f_wp = pool.submit(_pull_wp)
                f_art = pool.submit(_pull_artist)
                return {"wp": f_wp.result(), "art": f_art.result()}

        raw_bundle = self._cached(raw_key, 600, _fetch_raw)
        wp_tracks: list[dict[str, Any]] = raw_bundle.get("wp") or []
        artist_tracks: list[dict[str, Any]] = raw_bundle.get("art") or []

        p_art = _primary_artist_name(artist)
        has_real_artist = bool(len(p_art) >= 2 and not _GENERIC_ARTIST_RE.search(p_art))
        p_art_toks = set(re.findall(r"[a-z0-9]+|[\u3040-\u9fff\uac00-\ud7af]+", _fold_ascii(p_art))) if has_real_artist else set()

        raw_seed_toks = _title_tokens(title)
        seed_toks = (raw_seed_toks - p_art_toks) if (raw_seed_toks - p_art_toks) else raw_seed_toks
        seed_joined = re.sub(r"[^a-z0-9\u3040-\u9fff\uac00-\ud7af]", "", _fold_ascii(title))
        if p_art_toks:
            art_joined = "".join(sorted(p_art_toks))
            if art_joined and seed_joined.startswith(art_joined):
                seed_joined = seed_joined[len(art_joined):]

        seen_ids: set[str] = set(exclude_ids or ())
        seen_ids.add(video_id)
        if bad_ids:
            seen_ids |= set(bad_ids)
        skipped = set(early_skipped_ids or ())
        seen_titles: list[set[str]] = [seed_toks] if seed_toks else []
        same_artist: list[dict[str, Any]] = []
        other_artists: list[dict[str, Any]] = []
        deprioritized: list[dict[str, Any]] = []
        other_artist_counts: dict[str, int] = {}

        def _is_dup_or_junk(cand: dict[str, Any]) -> bool:
            cid = cand.get("id")
            if not cid or cid in seen_ids:
                return True
            if is_junk_radio_track(cand, seed_title=title, seed_duration=duration):
                return True
            ctitle = cand.get("title") or ""
            if seed_toks and _same_song_title(seed_toks, seed_joined, ctitle, p_art_toks):
                return True
            ctoks = _title_tokens(ctitle) - p_art_toks
            if not ctoks:
                ctoks = _title_tokens(ctitle)
            for prev in seen_titles:
                if prev and ctoks and (len(prev & ctoks) / min(len(prev), len(ctoks))) >= 0.78:
                    return True
            return False

        def _matches_seed_artist(cand: dict[str, Any]) -> bool:
            if not p_art_toks:
                return False
            c_art_toks = set(
                re.findall(r"[a-z0-9]+|[\u3040-\u9fff\uac00-\ud7af]+", _fold_ascii(cand.get("artist") or ""))
            )
            return bool(p_art_toks & c_art_toks) and (
                len(p_art_toks & c_art_toks) / len(p_art_toks) >= 0.5
            )

        def _register(cand: dict[str, Any], force_same: bool = False) -> None:
            if _is_dup_or_junk(cand):
                return
            cid = cand["id"]
            ctoks = _title_tokens(cand.get("title") or "")
            is_same = force_same or _matches_seed_artist(cand)
            if cid in skipped:
                seen_ids.add(cid)
                if ctoks:
                    seen_titles.append(ctoks)
                deprioritized.append(cand)
                return
            if is_same:
                if len(same_artist) >= 4:
                    return
                seen_ids.add(cid)
                if ctoks:
                    seen_titles.append(ctoks)
                same_artist.append(cand)
            else:
                o_art = _fold_ascii(_primary_artist_name(cand.get("artist") or ""))
                if o_art and other_artist_counts.get(o_art, 0) >= 2:
                    return
                seen_ids.add(cid)
                if ctoks:
                    seen_titles.append(ctoks)
                if o_art:
                    other_artist_counts[o_art] = other_artist_counts.get(o_art, 0) + 1
                other_artists.append(cand)

        for tr in wp_tracks:
            _register(tr)
        for tr in artist_tracks:
            if len(same_artist) >= 4:
                break
            if _matches_seed_artist(tr):
                _register(tr, force_same=True)

        hybrid: list[dict[str, Any]] = []
        si_idx = 0
        oi_idx = 0
        while len(hybrid) < limit and (si_idx < len(same_artist) or oi_idx < len(other_artists)):
            if si_idx < len(same_artist):
                hybrid.append(same_artist[si_idx])
                si_idx += 1
            for _ in range(2):
                if len(hybrid) >= limit or oi_idx >= len(other_artists):
                    break
                hybrid.append(other_artists[oi_idx])
                oi_idx += 1
            if si_idx >= len(same_artist) and oi_idx < len(other_artists):
                while len(hybrid) < limit and oi_idx < len(other_artists):
                    hybrid.append(other_artists[oi_idx])
                    oi_idx += 1
        if len(hybrid) < limit:
            hybrid.extend(deprioritized[: max(0, limit - len(hybrid))])
        return hybrid[:limit]

    def rate_song(self, video_id: str, rating: str = "LIKE") -> bool:
        if not self._authenticated or not self._ytm_auth:
            return False
        try:
            self._ytm_auth.rate_song(video_id, rating)
            with self._lock:
                self._cache.pop("liked_songs", None)
            return True
        except Exception:
            return False

    def create_playlist(self, title: str, description: str = "", privacy: str = "PRIVATE") -> dict[str, Any]:
        if not self._authenticated or not self._ytm_auth:
            return {"ok": False, "error": "Chưa đăng nhập YouTube Music"}
        try:
            priv = privacy if privacy in ("PRIVATE", "PUBLIC", "UNLISTED") else "PRIVATE"
            res = self._ytm_auth.create_playlist(title.strip(), description.strip(), privacy_status=priv)
            pid = res if isinstance(res, str) else str((res or {}).get("playlistId") or "")
            if not pid:
                return {"ok": False, "error": "Không tạo được playlist trên YouTube Music"}
            with self._lock:
                self._cache.pop("lib_playlists", None)
            return {"ok": True, "id": pid, "title": title.strip(), "isLocal": False}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def edit_playlist(self, playlist_id: str, title: str | None = None, description: str | None = None) -> dict[str, Any]:
        if not self._authenticated or not self._ytm_auth:
            return {"ok": False, "error": "Chưa đăng nhập YouTube Music"}
        try:
            pid = re.sub(r"^VL", "", playlist_id)
            self._ytm_auth.edit_playlist(pid, title=title, description=description)
            with self._lock:
                self._cache.pop("lib_playlists", None)
                self._cache.pop(f"pl:{pid}", None)
            return {"ok": True}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def delete_playlist(self, playlist_id: str) -> dict[str, Any]:
        if not self._authenticated or not self._ytm_auth:
            return {"ok": False, "error": "Chưa đăng nhập YouTube Music"}
        try:
            pid = re.sub(r"^VL", "", playlist_id)
            self._ytm_auth.delete_playlist(pid)
            with self._lock:
                self._cache.pop("lib_playlists", None)
                self._cache.pop(f"pl:{pid}", None)
            return {"ok": True}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def add_playlist_items(self, playlist_id: str, video_ids: list[str]) -> dict[str, Any]:
        if not self._authenticated or not self._ytm_auth:
            return {"ok": False, "error": "Chưa đăng nhập YouTube Music"}
        try:
            pid = re.sub(r"^VL", "", playlist_id)
            clean_ids = [v for v in video_ids if v and not v.startswith("local::")]
            if not clean_ids:
                return {"ok": False, "error": "Bài nhạc cục bộ không thể đồng bộ lên YouTube Music"}
            res = self._ytm_auth.add_playlist_items(pid, clean_ids, duplicates=False)
            with self._lock:
                self._cache.pop("lib_playlists", None)
                self._cache.pop(f"pl:{pid}", None)
            return {"ok": True, "result": res if isinstance(res, dict) else {"status": str(res)}}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}

    def remove_playlist_items(self, playlist_id: str, video_id: str, set_video_id: str = "") -> dict[str, Any]:
        if not self._authenticated or not self._ytm_auth:
            return {"ok": False, "error": "Chưa đăng nhập YouTube Music"}
        try:
            pid = re.sub(r"^VL", "", playlist_id)
            svid = set_video_id
            if not svid:
                pl = self._ytm_auth.get_playlist(pid, limit=200)
                for it in (pl or {}).get("tracks") or []:
                    if it.get("videoId") == video_id and it.get("setVideoId"):
                        svid = str(it["setVideoId"])
                        break
            if not svid:
                return {"ok": False, "error": "Không tìm thấy bài trong playlist YouTube Music"}
            self._ytm_auth.remove_playlist_items(pid, [{"videoId": video_id, "setVideoId": svid}])
            with self._lock:
                self._cache.pop("lib_playlists", None)
                self._cache.pop(f"pl:{pid}", None)
            return {"ok": True}
        except Exception as exc:
            return {"ok": False, "error": str(exc)}
