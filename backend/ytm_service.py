"""YouTube Music metadata service with automatic Spotube cookie auth + TTL caching."""
from __future__ import annotations

import concurrent.futures
import json
import re
import threading
import time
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
    return {
        "id": vid,
        "title": item.get("title", "Unknown Track"),
        "artist": ", ".join(artists) if artists else "Unknown Artist",
        "album": album_name,
        "duration": int(dur or 0),
        "thumbnail": thumb,
        "source": "ytm",
    }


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
            raw = self._client().search(q, filter=ft, limit=limit)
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
            raw_vids = self._client().search(q, filter="videos", limit=limit)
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
                "subtitle": " • ".join(filter(None, [author_name, f"{len(tracks)} tracks"])),
                "thumbnail": thumb,
                "tracks": tracks,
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

    def get_radio_tracks(self, video_id: str, limit: int = 20) -> list[dict[str, Any]]:
        """Fetch Endless Playback / Radio recommendations related to a track."""
        def _fetch():
            wp = self._client().get_watch_playlist(videoId=video_id, limit=limit)
            tracks = []
            for it in (wp or {}).get("tracks") or []:
                tr = normalize_track(it)
                if tr and tr["id"] != video_id:
                    tracks.append(tr)
            return tracks

        return self._cached(f"radio:{video_id}", 600, _fetch)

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
