"""Sora Mood Flow — Taste Profile, Contextual Scoring & Discovery Interleaving Engine.

Matches Sora Mobile (`mobile/src/mood_flow.rs`) shared IDs and behavior.
Zero new pip dependencies (stdlib only).
"""
from __future__ import annotations

import concurrent.futures
import re
import time
import unicodedata
from dataclasses import dataclass, field
from datetime import datetime
from typing import Any

_YT_VIDEO_ID_RE = re.compile(r"^[A-Za-z0-9_-]{11}$")

MOOD_PRESETS: list[dict[str, Any]] = [
    {
        "id": "night_drive",
        "label": "Chạy xe đêm",
        "subtitle": "Synthwave, city pop & indie lướt phố",
        "accent": "#6366F1",
        "accent2": "#A855F7",
        "autoSleepMinutes": None,
        "preferredHours": [20, 21, 22, 23, 0, 1, 2],
        "keywords": ["night", "drive", "dem", "đêm", "midnight", "city", "synth", "neon", "highway", "late", "khuya", "pho", "phố"],
        "discoveryQueries": ["synthwave night drive music", "vietnamese indie chill night"],
    },
    {
        "id": "deep_focus",
        "label": "Code tập trung",
        "subtitle": "Lo-fi, instrumental & nhịp ổn định",
        "accent": "#06B6D4",
        "accent2": "#10B981",
        "autoSleepMinutes": None,
        "preferredHours": [9, 10, 11, 13, 14, 15, 16, 20, 21, 22],
        "keywords": ["lofi", "lo-fi", "study", "focus", "code", "coding", "ambient", "piano", "instrumental", "beats", "chillhop", "work"],
        "discoveryQueries": ["lofi hip hop coding focus beats", "instrumental ambient study music"],
    },
    {
        "id": "rainy_chill",
        "label": "Mưa buồn nhẹ",
        "subtitle": "Ballad, acoustic & indie dịu êm",
        "accent": "#38BDF8",
        "accent2": "#64748B",
        "autoSleepMinutes": None,
        "preferredHours": [15, 16, 17, 18, 21, 22, 23],
        "keywords": ["rain", "mua", "mưa", "buon", "buồn", "sad", "ballad", "acoustic", "chill", "nhẹ", "nhe", "alone", "lonely", "ost", "memory"],
        "discoveryQueries": ["nhac buon ngay mua ballad indie", "rainy day acoustic chill songs"],
    },
    {
        "id": "energy_boost",
        "label": "Tăng năng lượng",
        "subtitle": "Pop sôi động, rap & nhịp nhanh",
        "accent": "#F59E0B",
        "accent2": "#EF4444",
        "autoSleepMinutes": None,
        "preferredHours": [6, 7, 8, 9, 10, 16, 17, 18],
        "keywords": ["workout", "gym", "energy", "hype", "remix", "edm", "dance", "party", "power", "fire", "upbeat", "rap", "rock", "trap", "run"],
        "discoveryQueries": ["upbeat energy workout pop hits", "rap viet soi dong vpop dance"],
    },
    {
        "id": "deep_sleep",
        "label": "Ngủ sâu",
        "subtitle": "Âm sắc êm dịu • Tự hẹn giờ tắt 30p",
        "accent": "#818CF8",
        "accent2": "#312E81",
        "autoSleepMinutes": 30,
        "preferredHours": [22, 23, 0, 1, 2, 3, 4],
        "keywords": ["sleep", "ngu", "ngủ", "lullaby", "soft", "piano", "calm", "meditation", "dream", "peaceful", "slowed", "healing", "relax"],
        "discoveryQueries": ["deep sleep soft piano ambient", "nhac nhe de ngu thu gian"],
    },
    {
        "id": "daily_mix",
        "label": "Gu của bạn",
        "subtitle": "Pha trộn bài quen & khám phá hợp gu",
        "accent": "#EC4899",
        "accent2": "#38BDF8",
        "autoSleepMinutes": None,
        "preferredHours": list(range(24)),
        "keywords": [],
        "discoveryQueries": ["top trending music mix", "nhac hay chon loc"],
    },
]

GENRE_OPTIONS: list[dict[str, Any]] = [
    {"id": "vpop", "label": "V-Pop", "query": "vpop hits vietnam", "keywords": ["vpop", "v-pop", "viet", "việt", "sơn tùng", "son tung", "tlinh", "mono", "hieuthuhai", "hoàng thùy linh"]},
    {"id": "ballad", "label": "Ballad", "query": "nhac ballad viet hay nhat", "keywords": ["ballad", "bản tình ca", "tình yêu", "tinh yeu", "nhớ", "thương", "yêu", "chia tay"]},
    {"id": "rap_viet", "label": "Rap Việt", "query": "rap viet hip hop hay", "keywords": ["rap", "hip hop", "hiphop", "mc", "lil", "den", "đenvâu", "đen vâu", "binz", "karik", "b ray", "mck", "obito", "wxrdie"]},
    {"id": "indie", "label": "Indie", "query": "indie vietnam chill", "keywords": ["indie", "acoustic", "ngọt", "ngot", "vũ.", "vu.", "chillies", "cá hồi hoang", "đá số tới", "thắng"]},
    {"id": "jpop_anime", "label": "J-Pop / Anime", "query": "jpop anime opening ost hits", "keywords": ["anime", "ost", "op", "ed", "jpop", "j-pop", "yoasobi", "ado", "kenshi", "radwimps", "eve", "aimyon", "lisa", "vaundy"]},
    {"id": "us_uk", "label": "US-UK", "query": "us uk pop hits billboard", "keywords": ["pop", "taylor", "weeknd", "billie", "bruno", "dua lipa", "ed sheeran", "ariana", "justin", "drake", "sza"]},
    {"id": "lofi", "label": "Lo-fi", "query": "lofi chill beats study", "keywords": ["lofi", "lo-fi", "chillhop", "beats", "study", "instrumental", "relax"]},
    {"id": "rnb", "label": "R&B", "query": "rnb soul chill vibes", "keywords": ["rnb", "r&b", "soul", "groove", "vibe", "neo soul", "smooth"]},
    {"id": "bolero", "label": "Bolero", "query": "nhac bolero tru tinh hay nhat", "keywords": ["bolero", "trữ tình", "tru tinh", "quê hương", "que huong", "dân ca", "xưa"]},
]

_MOOD_MAP: dict[str, dict[str, Any]] = {m["id"]: m for m in MOOD_PRESETS}
_GENRE_MAP: dict[str, dict[str, Any]] = {g["id"]: g for g in GENRE_OPTIONS}

EARLY_SKIP_SEC = 25.0
REPEAT_COOLDOWN_SEC = 2 * 3600


def _fold(text: str) -> str:
    raw = (text or "").lower().replace("đ", "d")
    norm = unicodedata.normalize("NFKD", raw)
    return "".join(ch for ch in norm if not unicodedata.combining(ch))


def primary_artist(artist: str) -> str:
    s = str(artist or "").strip()
    if not s:
        return "unknown"
    head = s.split(",", 1)[0].split("&", 1)[0].split("feat.", 1)[0].split("ft.", 1)[0].strip()
    return _fold(head) or "unknown"


def sanitize_genres(raw: Any) -> list[str]:
    if not isinstance(raw, list):
        return []
    out: list[str] = []
    seen: set[str] = set()
    for item in raw:
        gid = str(item or "").strip().lower()
        if gid in _GENRE_MAP and gid not in seen:
            seen.add(gid)
            out.append(gid)
    return out


def get_mood_preset(mood_id: str) -> dict[str, Any]:
    return _MOOD_MAP.get(str(mood_id or "").strip().lower(), _MOOD_MAP["daily_mix"])


def list_mood_presets() -> list[dict[str, Any]]:
    return [
        {
            "id": m["id"],
            "label": m["label"],
            "subtitle": m["subtitle"],
            "accent": m["accent"],
            "accent2": m["accent2"],
            "autoSleepMinutes": m["autoSleepMinutes"],
        }
        for m in MOOD_PRESETS
    ]


def list_genre_options() -> list[dict[str, Any]]:
    return [{"id": g["id"], "label": g["label"]} for g in GENRE_OPTIONS]


@dataclass
class TasteProfile:
    selected_genres: list[str] = field(default_factory=list)
    explore_ratio: int = 35

    @classmethod
    def from_state(cls, state: dict[str, Any] | None) -> "TasteProfile":
        st = state if isinstance(state, dict) else {}
        try:
            ratio = max(0, min(100, int(st.get("tasteExplore", 35))))
        except (TypeError, ValueError):
            ratio = 35
        return cls(
            selected_genres=sanitize_genres(st.get("tasteGenres")),
            explore_ratio=ratio,
        )


def _clean_track(track: dict[str, Any] | None) -> dict[str, Any] | None:
    if not isinstance(track, dict):
        return None
    tid = str(track.get("id") or "").strip()
    title = str(track.get("title") or "").strip()
    if not tid or not title:
        return None
    out = {
        "id": tid,
        "title": title,
        "artist": str(track.get("artist") or "Unknown Artist"),
        "album": str(track.get("album") or ""),
        "duration": int(track.get("duration") or 0),
        "thumbnail": str(track.get("thumbnail") or ""),
        "source": str(track.get("source") or "ytm"),
    }
    if track.get("path"):
        out["path"] = str(track["path"])
    return out


def _hour_distance(h1: int, h2: int) -> int:
    diff = abs((h1 % 24) - (h2 % 24))
    return min(diff, 24 - diff)


def build_mood_plan(
    *,
    mood_id: str,
    taste: TasteProfile,
    events: list[dict[str, Any]] | None = None,
    liked_tracks: list[dict[str, Any]] | None = None,
    recent_tracks: list[dict[str, Any]] | None = None,
    catalog_tracks: list[dict[str, Any]] | None = None,
    top_artists: list[str] | None = None,
    now_ts: int | None = None,
    current_hour: int | None = None,
    target_size: int = 22,
) -> dict[str, Any]:
    """Score familiar catalog and derive seeds + discovery queries deterministically."""
    mood = get_mood_preset(mood_id)
    now = int(now_ts if now_ts is not None else time.time())
    hour = int(current_hour if current_hour is not None else datetime.fromtimestamp(now).hour) % 24
    clamped_size = max(20, min(25, int(target_size or 22)))

    # Assemble candidate catalog & aggregate event statistics
    catalog: dict[str, dict[str, Any]] = {}
    liked_ids: set[str] = set()
    recent_order: dict[str, int] = {}

    for t in liked_tracks or []:
        c = _clean_track(t)
        if c:
            catalog.setdefault(c["id"], c)
            liked_ids.add(c["id"])
    for idx, t in enumerate(recent_tracks or []):
        c = _clean_track(t)
        if c:
            catalog.setdefault(c["id"], c)
            recent_order.setdefault(c["id"], idx)
    for t in catalog_tracks or []:
        c = _clean_track(t)
        if c:
            catalog.setdefault(c["id"], c)

    stats_by_id: dict[str, dict[str, Any]] = {}
    artist_plays: dict[str, int] = {}
    for ev in events or []:
        if not isinstance(ev, dict):
            continue
        c = _clean_track(ev.get("track") if isinstance(ev.get("track"), dict) else ev)
        if not c:
            continue
        catalog.setdefault(c["id"], c)
        tid = c["id"]
        ts = int(ev.get("ts") or ev.get("timestamp") or 0)
        sec = float(ev.get("sec") if ev.get("sec") is not None else (float(ev.get("milliseconds") or 0) / 1000.0))
        completed = bool(ev.get("completed")) or (c["duration"] > 0 and sec >= c["duration"] * 0.85)
        st = stats_by_id.setdefault(
            tid,
            {"plays": 0, "completed": 0, "early_skips": 0, "last_ts": 0, "hours": []},
        )
        st["plays"] += 1
        if completed:
            st["completed"] += 1
        elif 0.0 < sec < EARLY_SKIP_SEC:
            st["early_skips"] += 1
        if ts > st["last_ts"]:
            st["last_ts"] = ts
        if ts > 0:
            st["hours"].append(datetime.fromtimestamp(ts).hour)
        art_k = primary_artist(c["artist"])
        if art_k != "unknown" and sec >= EARLY_SKIP_SEC:
            artist_plays[art_k] = artist_plays.get(art_k, 0) + 1

    # Top artist affinity set
    fav_artists: set[str] = {primary_artist(a) for a in (top_artists or []) if primary_artist(a) != "unknown"}
    for ak, cnt in sorted(artist_plays.items(), key=lambda kv: kv[1], reverse=True)[:10]:
        fav_artists.add(ak)

    mood_kw = [_fold(k) for k in mood.get("keywords") or []]
    genre_kw: list[str] = []
    for gid in taste.selected_genres:
        g = _GENRE_MAP.get(gid)
        if g:
            genre_kw.extend(_fold(k) for k in g.get("keywords") or [])

    scored: list[tuple[float, int, str, dict[str, Any]]] = []
    for tid, tr in catalog.items():
        score = 0.0
        st = stats_by_id.get(tid)
        last_ts = int(st["last_ts"]) if st else 0
        if st:
            score += min(st["plays"], 12) * 1.4
            score += min(st["completed"], 8) * 1.0
            # Early-skip penalty (< 25s and not completed)
            if st["early_skips"] > 0:
                score -= min(st["early_skips"] * 4.5, 16.0)
            # Time-of-day match (played within +/- 2 hours of current hour)
            if any(_hour_distance(h, hour) <= 2 for h in st["hours"]):
                score += 2.2
        if tid in liked_ids:
            score += 3.0
        if tid in recent_order:
            score += max(0.2, 1.8 - recent_order[tid] * 0.08)

        art_k = primary_artist(tr["artist"])
        if art_k in fav_artists:
            score += 1.4

        hay = _fold(f"{tr['title']} {tr['artist']} {tr['album']}")
        kw_hits = sum(1 for kw in mood_kw if kw and kw in hay)
        score += min(kw_hits * 2.5, 7.5)
        if hour in (mood.get("preferredHours") or []) and kw_hits > 0:
            score += 1.2

        if genre_kw:
            g_hits = sum(1 for kw in genre_kw if kw and kw in hay)
            score += min(g_hits * 1.8, 5.4)

        # 2-hour repeat cooldown penalty so songs played just now rotate out
        in_cooldown = last_ts > 0 and (now - last_ts) < REPEAT_COOLDOWN_SEC
        if in_cooldown:
            score -= 10.0

        scored.append((score, 1 if in_cooldown else 0, tid, tr))

    # Non-cooldown & higher score come first; tie-break deterministically by tid
    scored.sort(key=lambda item: (-item[0], item[1], item[2]))
    familiar_ranked = [item[3] for item in scored]
    # Pick top non-local YTM seeds for Radio
    seeds = [t for t in familiar_ranked if not str(t["id"]).startswith("local::") and t.get("source") != "local"][:3]

    # Build discovery queries when explore_ratio > 20 OR catalog is empty
    discovery_queries: list[str] = []
    if taste.explore_ratio > 20 or len(familiar_ranked) < 6:
        for gid in taste.selected_genres[:2]:
            g = _GENRE_MAP.get(gid)
            if g:
                if mood["id"] == "daily_mix":
                    discovery_queries.append(g["query"])
                else:
                    discovery_queries.append(f"{g['query']} {mood['discoveryQueries'][0].split()[0]}")
        for dq in mood.get("discoveryQueries") or []:
            if dq not in discovery_queries:
                discovery_queries.append(dq)
        discovery_queries = discovery_queries[:3]

    return {
        "mood": mood["id"],
        "label": mood["label"],
        "subtitle": mood["subtitle"],
        "autoSleepMinutes": mood["autoSleepMinutes"],
        "exploreRatio": taste.explore_ratio,
        "selectedGenres": list(taste.selected_genres),
        "targetSize": clamped_size,
        "seeds": seeds,
        "discoveryQueries": discovery_queries,
        "familiarRanked": familiar_ranked,
        "scoredDebug": [
            {"id": tid, "score": round(sc, 2), "cooldown": bool(cd)}
            for sc, cd, tid, _ in scored[:30]
        ],
    }


def _pop_next_avoiding_artist(pool: list[dict[str, Any]], seen_ids: set[str], last_artist: str) -> dict[str, Any] | None:
    fallback_idx = -1
    for idx, tr in enumerate(pool):
        tid = str(tr.get("id") or "")
        if not tid or tid in seen_ids:
            continue
        art = primary_artist(tr.get("artist") or "")
        if not last_artist or art != last_artist:
            return pool.pop(idx)
        if fallback_idx < 0:
            fallback_idx = idx
    if fallback_idx >= 0:
        return pool.pop(fallback_idx)
    return None


def interleave_mood_queue(
    familiar: list[dict[str, Any]],
    radio_tracks: list[dict[str, Any]],
    discovery_tracks: list[dict[str, Any]],
    explore_ratio: int = 35,
    target_size: int = 22,
) -> tuple[list[dict[str, Any]], int, int]:
    """Interleave familiar and explore tracks respecting ratio and avoiding back-to-back artists."""
    limit = max(1, min(30, int(target_size or 22)))
    ratio = max(0.0, min(1.0, float(explore_ratio) / 100.0))

    fam_pool = [c for c in (_clean_track(t) for t in familiar or []) if c]
    exp_pool: list[dict[str, Any]] = []
    # Alternate radio & discovery so explore pool stays diverse
    rad_clean = [c for c in (_clean_track(t) for t in radio_tracks or []) if c]
    disc_clean = [c for c in (_clean_track(t) for t in discovery_tracks or []) if c]
    i = j = 0
    while i < len(rad_clean) or j < len(disc_clean):
        if i < len(rad_clean):
            exp_pool.append(rad_clean[i])
            i += 1
        if j < len(disc_clean):
            exp_pool.append(disc_clean[j])
            j += 1

    # Remove IDs already present in familiar from explore pool if we have plenty of unique tracks
    result: list[dict[str, Any]] = []
    seen_ids: set[str] = set()
    fam_count = 0
    exp_count = 0
    last_artist = ""

    while len(result) < limit:
        total_so_far = fam_count + exp_count
        desired_exp = (total_so_far + 1) * ratio
        prefer_explore = exp_count < desired_exp

        pick = None
        if prefer_explore:
            pick = _pop_next_avoiding_artist(exp_pool, seen_ids, last_artist)
            if pick is not None:
                exp_count += 1
            else:
                pick = _pop_next_avoiding_artist(fam_pool, seen_ids, last_artist)
                if pick is not None:
                    fam_count += 1
        else:
            pick = _pop_next_avoiding_artist(fam_pool, seen_ids, last_artist)
            if pick is not None:
                fam_count += 1
            else:
                pick = _pop_next_avoiding_artist(exp_pool, seen_ids, last_artist)
                if pick is not None:
                    exp_count += 1

        if pick is None:
            break
        seen_ids.add(pick["id"])
        last_artist = primary_artist(pick.get("artist") or "")
        result.append(pick)

    return result, fam_count, exp_count


class MoodFlowService:
    """Orchestrates local TasteProfile analysis with YTM Radio & Discovery fetches."""

    def __init__(
        self,
        *,
        state_store: Any,
        stats_service: Any,
        ytm_service: Any,
        sora_cloud: Any = None,
    ) -> None:
        self.state_store = state_store
        self.stats_service = stats_service
        self.ytm_service = ytm_service
        self.sora_cloud = sora_cloud

    def get_taste(self) -> dict[str, Any]:
        st = self.state_store.get()
        profile = TasteProfile.from_state(st)
        return {
            "tasteGenres": profile.selected_genres,
            "tasteExplore": profile.explore_ratio,
            "genres": list_genre_options(),
        }

    def save_taste(self, taste_genres: list[str] | None = None, taste_explore: int | None = None) -> dict[str, Any]:
        patch: dict[str, Any] = {}
        if taste_genres is not None:
            patch["tasteGenres"] = sanitize_genres(taste_genres)
        if taste_explore is not None:
            try:
                patch["tasteExplore"] = max(0, min(100, int(taste_explore)))
            except (TypeError, ValueError):
                raise ValueError("tasteExplore phải là số nguyên từ 0 đến 100.")
        if patch:
            self.state_store.update(patch)
            if self.sora_cloud is not None:
                try:
                    self.sora_cloud.note_settings_changed()
                except Exception:
                    pass
        return self.get_taste()

    def _collect_local_inputs(self) -> tuple[list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]], list[str]]:
        st = self.state_store.get()
        events: list[dict[str, Any]] = []
        if self.stats_service is not None:
            try:
                events = list(self.stats_service.list_events(limit=2000))
            except Exception:
                events = []

        overlay: dict[str, Any] = {}
        if self.sora_cloud is not None:
            try:
                overlay = self.sora_cloud.get_synced_library_overlay() or {}
            except Exception:
                overlay = {}

        liked_ids = set(st.get("likedIds") or [])
        liked_tracks: list[dict[str, Any]] = list(overlay.get("likedTracks") or [])
        recent_tracks: list[dict[str, Any]] = list(st.get("recentTracks") or [])
        catalog_tracks: list[dict[str, Any]] = list(st.get("queue") or []) + list(overlay.get("homePicks") or [])
        for pl in st.get("localPlaylists") or []:
            catalog_tracks.extend(pl.get("tracks") or [])
        for tr in catalog_tracks + recent_tracks:
            if isinstance(tr, dict) and tr.get("id") in liked_ids:
                liked_tracks.append(tr)
        top_artists = [str(a.get("title") or a.get("name") or "") for a in (overlay.get("savedArtists") or []) if isinstance(a, dict)]
        return events, liked_tracks, recent_tracks, catalog_tracks, top_artists

    def start_mood(self, mood_id: str, *, hour: int | None = None, target_size: int = 22) -> dict[str, Any]:
        st = self.state_store.get()
        taste = TasteProfile.from_state(st)
        events, liked_tracks, recent_tracks, catalog_tracks, top_artists = self._collect_local_inputs()
        plan = build_mood_plan(
            mood_id=mood_id,
            taste=taste,
            events=events,
            liked_tracks=liked_tracks,
            recent_tracks=recent_tracks,
            catalog_tracks=catalog_tracks,
            top_artists=top_artists,
            current_hour=hour,
            target_size=target_size,
        )

        radio_tracks: list[dict[str, Any]] = []
        discovery_tracks: list[dict[str, Any]] = []
        should_fetch_remote = (
            self.ytm_service is not None
            and (taste.explore_ratio > 20 or len(plan["familiarRanked"]) < 10)
        )
        if should_fetch_remote:
            tasks: list[tuple[str, str]] = []
            for seed in plan["seeds"][:2]:
                tasks.append(("radio", seed["id"]))
            for q in plan["discoveryQueries"][:2]:
                tasks.append(("search", q))

            def _run_task(kind: str, val: str) -> tuple[str, list[dict[str, Any]]]:
                try:
                    if kind == "radio":
                        return kind, list(self.ytm_service.get_radio_tracks(val, limit=18) or [])
                    return kind, list(self.ytm_service.search(val, filter_type="songs", limit=15) or [])
                except Exception:
                    return kind, []

            if tasks:
                with concurrent.futures.ThreadPoolExecutor(max_workers=min(4, len(tasks))) as pool:
                    futs = [pool.submit(_run_task, k, v) for k, v in tasks]
                    for fut in concurrent.futures.as_completed(futs):
                        kind, res = fut.result()
                        if kind == "radio":
                            radio_tracks.extend(res)
                        else:
                            discovery_tracks.extend(res)

        tracks, fam_count, exp_count = interleave_mood_queue(
            plan["familiarRanked"],
            radio_tracks,
            discovery_tracks,
            explore_ratio=taste.explore_ratio,
            target_size=plan["targetSize"],
        )
        return {
            "ok": True,
            "mood": plan["mood"],
            "label": plan["label"],
            "subtitle": plan["subtitle"],
            "autoSleepMinutes": plan["autoSleepMinutes"],
            "exploreRatio": plan["exploreRatio"],
            "selectedGenres": plan["selectedGenres"],
            "seedTrackIds": [s["id"] for s in plan["seeds"]],
            "tracks": tracks,
            "stats": {
                "familiarCount": fam_count,
                "exploreCount": exp_count,
                "totalCount": len(tracks),
            },
        }

    def build_jam_radio_tracks(
        self,
        *,
        seed_track: dict[str, Any] | None = None,
        playback_track: dict[str, Any] | None = None,
        existing_queue: list[dict[str, Any]] | None = None,
        count: int = 8,
    ) -> list[dict[str, Any]]:
        """Build caller-personalized Radio tracks for Sora Jam shared queue."""
        clamped_count = max(5, min(10, int(count or 8)))
        st = self.state_store.get()
        taste = TasteProfile.from_state(st)
        events, liked_tracks, recent_tracks, catalog_tracks, top_artists = self._collect_local_inputs()

        excluded_ids: set[str] = set()
        if isinstance(playback_track, dict):
            pid = str(playback_track.get("id") or "").strip()
            if pid:
                excluded_ids.add(pid)
        for q_item in existing_queue or []:
            if not isinstance(q_item, dict):
                continue
            tr = q_item.get("track") if isinstance(q_item.get("track"), dict) else q_item
            qid = str((tr or {}).get("id") or "").strip()
            if qid:
                excluded_ids.add(qid)

        def _valid_jam_candidate(raw: Any) -> dict[str, Any] | None:
            c = _clean_track(raw)
            if c is None:
                return None
            tid = c["id"]
            if tid.startswith("local::") or not _YT_VIDEO_ID_RE.fullmatch(tid):
                return None
            return c

        # Seed priority: body.seedTrack -> room.playback.track -> room.queue[-1] -> recentTracks[0] -> top liked/catalog
        seed: dict[str, Any] | None = None
        seed_candidates: list[Any] = [seed_track, playback_track]
        for q_item in reversed(existing_queue or []):
            if isinstance(q_item, dict):
                seed_candidates.append(q_item.get("track") if isinstance(q_item.get("track"), dict) else q_item)
        seed_candidates.extend(recent_tracks[:5])
        seed_candidates.extend(liked_tracks[:5])
        seed_candidates.extend(catalog_tracks[:5])
        for cand in seed_candidates:
            c = _valid_jam_candidate(cand)
            if c is not None:
                seed = c
                break

        radio_tracks: list[dict[str, Any]] = []
        search_tracks: list[dict[str, Any]] = []
        if self.ytm_service is not None:
            tasks: list[tuple[str, Any]] = []
            if seed is not None:
                tasks.append(("radio", seed))
            genre_queries: list[str] = []
            for gid in taste.selected_genres[:2]:
                g = _GENRE_MAP.get(gid)
                if g and g.get("query"):
                    genre_queries.append(str(g["query"]))
            if not genre_queries and seed is None:
                genre_queries.append("top trending music mix")
            for q in genre_queries:
                tasks.append(("search", q))

            def _run_fetch(kind: str, arg: Any) -> tuple[str, list[dict[str, Any]]]:
                try:
                    if kind == "radio":
                        if hasattr(self.ytm_service, "get_hybrid_radio"):
                            res = list(
                                self.ytm_service.get_hybrid_radio(
                                    arg["id"],
                                    title=arg.get("title", ""),
                                    artist=arg.get("artist", ""),
                                    limit=24,
                                )
                                or []
                            )
                            if res:
                                return kind, res
                        if hasattr(self.ytm_service, "get_radio_tracks"):
                            return kind, list(self.ytm_service.get_radio_tracks(arg["id"], limit=24) or [])
                        return kind, []
                    return kind, list(self.ytm_service.search(str(arg), filter_type="songs", limit=14) or [])
                except Exception:
                    return kind, []

            if tasks:
                with concurrent.futures.ThreadPoolExecutor(max_workers=min(3, len(tasks))) as pool:
                    futs = [pool.submit(_run_fetch, k, a) for k, a in tasks]
                    for fut in concurrent.futures.as_completed(futs):
                        kind, res = fut.result()
                        if kind == "radio":
                            radio_tracks.extend(res)
                        else:
                            search_tracks.extend(res)

            # Extra fallback search if radio returned too few usable items and no genre query ran
            if len(radio_tracks) + len(search_tracks) < clamped_count and not genre_queries:
                try:
                    fallback_q = (
                        f"{seed['artist']} songs" if seed and seed.get("artist") else "vietnamese pop indie hits"
                    )
                    search_tracks.extend(list(self.ytm_service.search(fallback_q, filter_type="songs", limit=15) or []))
                except Exception:
                    pass

        return rank_jam_radio_candidates(
            taste=taste,
            radio_tracks=radio_tracks,
            search_tracks=search_tracks,
            liked_tracks=liked_tracks,
            recent_tracks=recent_tracks,
            catalog_tracks=catalog_tracks,
            events=events,
            top_artists=top_artists,
            excluded_ids=excluded_ids,
            seed_artist=primary_artist(seed["artist"]) if seed else "",
            count=clamped_count,
        )


def rank_jam_radio_candidates(
    *,
    taste: TasteProfile,
    radio_tracks: list[dict[str, Any]],
    search_tracks: list[dict[str, Any]],
    liked_tracks: list[dict[str, Any]],
    recent_tracks: list[dict[str, Any]],
    catalog_tracks: list[dict[str, Any]],
    events: list[dict[str, Any]],
    top_artists: list[str],
    excluded_ids: set[str],
    seed_artist: str = "",
    count: int = 8,
) -> list[dict[str, Any]]:
    """Rank Radio/Discovery/Taste candidates for Jam queue with caller taste & artist diversity (<=2/artist)."""
    clamped_count = max(5, min(10, int(count or 8)))
    explore_frac = max(0.0, min(1.0, float(taste.explore_ratio) / 100.0))

    artist_affinity: dict[str, float] = {}
    early_skipped_ids: set[str] = set()
    liked_ids: set[str] = set()
    for a in top_artists or []:
        pa = primary_artist(a)
        if pa != "unknown":
            artist_affinity[pa] = artist_affinity.get(pa, 0.0) + 2.5
    for tr in liked_tracks or []:
        c = _clean_track(tr)
        if c:
            liked_ids.add(c["id"])
            pa = primary_artist(c["artist"])
            if pa != "unknown":
                artist_affinity[pa] = artist_affinity.get(pa, 0.0) + 1.5
    for tr in recent_tracks or []:
        c = _clean_track(tr)
        if c:
            pa = primary_artist(c["artist"])
            if pa != "unknown":
                artist_affinity[pa] = artist_affinity.get(pa, 0.0) + 0.8
    for ev in events or []:
        if not isinstance(ev, dict):
            continue
        c = _clean_track(ev.get("track") if isinstance(ev.get("track"), dict) else ev)
        if not c:
            continue
        sec = float(ev.get("listenedSec") or 0.0)
        completed = bool(ev.get("completed"))
        if completed or sec >= 45.0:
            pa = primary_artist(c["artist"])
            if pa != "unknown":
                artist_affinity[pa] = artist_affinity.get(pa, 0.0) + (1.2 if completed else 0.6)
        elif 0.0 < sec < EARLY_SKIP_SEC:
            early_skipped_ids.add(c["id"])

    genre_kw_sets: list[list[str]] = []
    for gid in taste.selected_genres:
        g = _GENRE_MAP.get(gid)
        if g:
            genre_kw_sets.append([_fold(kw) for kw in (g.get("keywords") or [])])

    # Assemble deduplicated candidates with source provenance
    pool: dict[str, tuple[dict[str, Any], str, int]] = {}

    def _add_pool(items: list[dict[str, Any]], source: str) -> None:
        for idx, raw in enumerate(items or []):
            c = _clean_track(raw)
            if c is None:
                continue
            tid = c["id"]
            if tid in excluded_ids or tid.startswith("local::") or not _YT_VIDEO_ID_RE.fullmatch(tid):
                continue
            if tid not in pool:
                pool[tid] = (c, source, idx)

    _add_pool(radio_tracks, "radio")
    _add_pool(search_tracks, "search")
    _add_pool(liked_tracks, "familiar")
    _add_pool(recent_tracks, "familiar")
    _add_pool(catalog_tracks, "familiar")

    scored: list[tuple[float, int, dict[str, Any]]] = []
    for order_idx, (tid, (tr, src, src_idx)) in enumerate(pool.items()):
        pa = primary_artist(tr.get("artist") or "")
        hay = _fold(f"{tr.get('title', '')} {tr.get('artist', '')} {tr.get('album', '')}")
        score = 0.0
        if src == "radio":
            score += 4.2 + 2.2 * explore_frac - min(1.5, src_idx * 0.08)
        elif src == "search":
            score += 3.0 + 2.0 * explore_frac - min(1.2, src_idx * 0.08)
        else:
            score += 3.8 * (1.0 - 0.65 * explore_frac)

        # Caller genre preference boost
        genre_hits = 0
        for kws in genre_kw_sets:
            if any(kw and kw in hay for kw in kws):
                genre_hits += 1
        if genre_hits > 0:
            score += min(6.0, genre_hits * 3.2)

        # Caller artist affinity boost
        aff = artist_affinity.get(pa, 0.0)
        if aff > 0:
            score += min(4.5, aff * 0.9)
        if tid in liked_ids:
            score += 1.6 * (1.0 - 0.4 * explore_frac)
        if seed_artist and pa == seed_artist and pa != "unknown":
            score += 1.0
        if tid in early_skipped_ids:
            score -= 4.5

        scored.append((score, order_idx, tr))

    scored.sort(key=lambda x: (-x[0], x[1]))

    selected: list[dict[str, Any]] = []
    overflow: list[dict[str, Any]] = []
    artist_counts: dict[str, int] = {}
    for _, _, tr in scored:
        pa = primary_artist(tr.get("artist") or "")
        cnt = artist_counts.get(pa, 0)
        if pa != "unknown" and cnt >= 2:
            overflow.append(tr)
            continue
        artist_counts[pa] = cnt + 1
        selected.append(tr)
        if len(selected) >= clamped_count:
            break

    # Relax diversity cap only if we couldn't reach requested count
    if len(selected) < clamped_count:
        for tr in overflow:
            selected.append(tr)
            if len(selected) >= clamped_count:
                break

    return selected[:clamped_count]

def _fast_disabled() -> bool:
    import os
    return os.environ.get("FAST_ANYTHING_DISABLE", "").strip().lower() in ("1", "true", "yes", "on")


# >>> fast-anything: backend.mood_flow.primary_artist >>>
# Uses the verified Rust port. FAST_ANYTHING_DISABLE=1 runs the Python above instead.
# Undo with:  fast-anything disable backend.mood_flow.primary_artist
def _fast_anything_load():
    import os, sys
    if _fast_disabled():
        return None
    lib = os.path.normpath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.fast/lib"))
    if lib not in sys.path:
        sys.path.append(lib)
    try:
        from fa_backend_mood_flow_primary_artist import primary_artist
    except ImportError:
        return None
    return primary_artist
primary_artist = _fast_anything_load() or primary_artist
del _fast_anything_load
# <<< fast-anything: backend.mood_flow.primary_artist <<<
