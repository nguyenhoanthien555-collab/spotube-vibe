"""Representative pure-CPU workload for Spotube profiling via EL4CTEO/fast-anything."""
from __future__ import annotations

import json
import os
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from backend.lyrics_service import (  # noqa: E402
    build_query_variants,
    clean_track_title,
    parse_json3_events,
    parse_lrc,
    score_candidate,
)
from backend.mood_flow import TasteProfile, build_mood_plan  # noqa: E402
from backend.sora_cloud import merge_history_docs, merge_library_docs  # noqa: E402
from backend.sora_jam import (  # noqa: E402
    _ensure_state_shape,
    decode_room_doc,
    default_jam_state,
    encode_room_fields,
)
from backend.stats_service import StatsService  # noqa: E402
from backend.ytm_service import _fold_ascii, _same_song_title, _title_tokens, normalize_track  # noqa: E402

SAMPLE_LRC = """
[00:12.34]Đêm nay mưa rơi ngoài hiên vắng
[00:16.80]Anh ngồi nhớ em từng phút giây
[00:21.15][01:32.45]Dù cho thời gian có phôi pha
[00:25.90]Tình yêu này vẫn mãi không nhòa
[00:30.22]Biên giới Long Bình gió thổi qua
[00:35.01]Nhớ ánh mắt em dưới ánh tà dương
[00:40.44]Lyricist: Nguyễn Văn A
[00:45.10]Một ngày nào đó ta sẽ gặp lại
[00:50.65]Giữa phố đông người chẳng còn cách xa
[00:56.20]Nghe từng giai điệu vang lên trong tim
""".strip()

SAMPLE_JSON3_EVENTS = [
    {"tStartMs": 1200 + i * 2800, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": f"{i}\nđêm chill"}]}
    for i in range(42)
]

SAMPLE_CANDIDATES = [
    {
        "title": "Chúng Ta Của Hiện Tại",
        "artist": "Sơn Tùng M-TP",
        "duration": 301,
        "hasSynced": True,
        "lineCount": 42,
    },
    {
        "title": "Chúng Ta Của Hiện Tại (Remix)",
        "artist": "DJ Producer TV Official",
        "duration": 240,
        "hasSynced": True,
        "lineCount": 20,
    },
    {
        "title": "Biên Giới Long Bình",
        "artist": "Obito Official",
        "duration": 178,
        "hasSynced": True,
        "lineCount": 36,
    },
    {
        "title": "Em Đừng Đi",
        "artist": "Lương Gia Huy",
        "duration": 215,
        "hasSynced": False,
        "lineCount": 18,
    },
]


def load_real_tracks() -> list[dict]:
    cache_path = ROOT / "data" / "home_cache.json"
    tracks: list[dict] = []
    if cache_path.exists():
        obj = json.loads(cache_path.read_text(encoding="utf-8"))
        for sec in obj.get("sections", []):
            for item in sec.get("items", []):
                if item.get("kind") == "track" or item.get("id"):
                    tracks.append(
                        {
                            "videoId": item.get("id", "dQw4w9WgXcQ"),
                            "title": f"{item.get('title', 'Track')} (Official MV) | 4K Lyrics",
                            "artists": [{"name": item.get("artist", "Artist")}],
                            "album": {"name": item.get("album", "Album")},
                            "duration": "03:45",
                            "thumbnails": [{"url": item.get("thumbnail", ""), "width": 544}],
                        }
                    )
    if not tracks:
        titles = [
            ("abc123def45", "Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP"),
            ("xyz987uvw65", "Vietsub | Lạc Trôi – Sơn Tùng M-TP | Lyrics", "Nhạc Mới Mỗi Ngày"),
            ("mno456pqr12", "Đừng Làm Trái Tim Anh Đau - Lyrics Video", "Sơn Tùng M-TP"),
            ("jkl321stu89", "Lối Nhỏ (feat. Phương Anh Đào)", "Đen"),
            ("ghi654vwx21", "Nơi Này Có Anh [Slowed + Reverb]", "Sơn Tùng M-TP"),
            ("def789yza34", "Mưa Tháng Sáu (Live Acoustic)", "Văn Mai Hương"),
        ]
        for vid, ttl, art in titles * 7:
            tracks.append(
                {
                    "videoId": vid,
                    "title": ttl,
                    "artists": [{"name": art}],
                    "album": {"name": "Single"},
                    "duration": "04:15",
                    "thumbnails": [{"url": f"https://i.ytimg.com/vi/{vid}/hqdefault.jpg", "width": 480}],
                }
            )
    return tracks


def _build_synthetic_events(norm_tracks: list[dict], base_ts: int) -> list[dict]:
    events: list[dict] = []
    for i in range(600):
        t = norm_tracks[i % len(norm_tracks)]
        events.append(
            {
                "id": t["id"],
                "title": t["title"],
                "artist": t["artist"],
                "album": t.get("album", ""),
                "thumbnail": t.get("thumbnail", ""),
                "duration": t.get("duration", 210),
                "source": "ytm",
                "ts": base_ts - (i * 1800),
                "sec": 180.0 if i % 5 != 0 else 15.0,
                "listenedSec": 180 if i % 5 != 0 else 15,
            }
        )
    return events


def main() -> None:
    tracks = load_real_tracks()
    t0 = time.perf_counter()
    acc = 0.0
    norm_pool: list[dict] = []

    # 1. Track normalization, lyrics query variants, candidate scoring, LRC & JSON3 parsing
    for r in range(60):
        for tr in tracks[:36]:
            norm = normalize_track(tr)
            if not norm:
                continue
            if r == 0:
                norm_pool.append(norm)
            cleaned = clean_track_title(norm["title"])
            _ = build_query_variants(norm["title"], norm["artist"])
            for cand in SAMPLE_CANDIDATES:
                acc += score_candidate(cand, norm["title"], cleaned, norm["artist"], 300)
            lines = parse_lrc(SAMPLE_LRC)
            j3 = parse_json3_events(SAMPLE_JSON3_EVENTS)
            acc += len(lines) + len(j3)

    # 2. YTM title deduplication
    for tr in norm_pool[:30]:
        toks = _title_tokens(tr["title"])
        joined = "".join(sorted(toks)) if not toks else _fold_ascii(tr["title"])
        joined_clean = "".join(ch for ch in joined if ch.isalnum())
        for other in norm_pool[:20]:
            if _same_song_title(set(toks), joined_clean, other["title"], set()):
                acc += 1

    # 3. Mood Flow scoring & discovery plan
    base_ts = (int(time.time()) // 86400) * 86400 + 36000
    events = _build_synthetic_events(norm_pool, base_ts)
    taste = TasteProfile(selected_genres=["vpop", "indie", "ballad"], explore_ratio=35)
    for mood_id in ("night_drive", "deep_focus", "rainy_chill", "daily_mix"):
        for _ in range(3):
            plan = build_mood_plan(
                mood_id=mood_id,
                taste=taste,
                events=events,
                liked_tracks=norm_pool[:20],
                recent_tracks=norm_pool[10:30],
                catalog_tracks=norm_pool,
                now_ts=base_ts,
                current_hour=21,
                target_size=22,
            )
            acc += len(plan["familiarRanked"])

    # 4. Stats summary & Cloud merge (isolated temp dir)
    with tempfile.TemporaryDirectory() as td:
        stats = StatsService(Path(td))
        stats._events = list(events)
        for period in ("week", "month", "all"):
            summary = stats.get_summary(period)
            acc += summary["totalPlays"] + len(summary["dailyActivity"])
        exported = stats.export_sessions(limit=400)
        acc += stats.merge_cloud_sessions(exported[:120])

    lib_doc = {
        "liked": norm_pool[:25],
        "recent": norm_pool[5:30],
        "playlists": [{"id": "localpl_1", "name": "Mix", "tracks": norm_pool[:15]}],
        "savedAlbums": [{"id": "alb_1", "title": "Album 1"}],
        "savedArtists": [{"id": "art_1", "name": "Sơn Tùng M-TP"}],
    }
    merged_lib = merge_library_docs(lib_doc, lib_doc)
    merged_hist = merge_history_docs({"sessions": exported[:120]}, {"sessions": exported[60:180]})
    acc += len(merged_lib["liked"]) + len(merged_hist["sessions"])

    # 5. Sora Jam state normalization & Firestore encode/decode roundtrip (40-track queue)
    jam_state = default_jam_state(1_765_000_000_000)
    jam_state["queue"] = [
        {
            "queueId": f"q_{i:03d}",
            "track": t,
            "addedByUid": f"u_{i % 4}",
            "addedByName": "User",
            "addedByRoleName": "Thành viên",
            "addedByRoleColor": "#94A3B8",
            "addedAtMs": 1_765_000_000_000 + i,
        }
        for i, t in enumerate((norm_pool * 2)[:40])
    ]
    for _ in range(30):
        normalized = _ensure_state_shape(jam_state)
        fields = encode_room_fields(
            room_code="ABC234",
            name="Benchmark Room",
            host_uid="u_0",
            revision=12,
            created_at_ms=1_765_000_000_000,
            updated_at_ms=1_765_000_005_000,
            state=normalized,
        )
        decoded = decode_room_doc({"fields": fields, "updateTime": "t1"})
        acc += len(decoded["state"]["queue"])

    dt = time.perf_counter() - t0
    print(f"bench_workload ok (acc={acc:.1f}, tracks={len(tracks)})")
    if os.environ.get("SORA_BENCH_TIMING") == "1":
        print(f"elapsed_ms={dt * 1000:.2f}")


if __name__ == "__main__":
    main()
