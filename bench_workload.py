"""Representative pure-CPU workload for Spotube profiling via EL4CTEO/fast-anything."""
from __future__ import annotations

import json
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent
if str(ROOT) not in sys.path:
    sys.path.insert(0, str(ROOT))

from backend.lyrics_service import (  # noqa: E402
    build_query_variants,
    clean_track_title,
    parse_lrc,
    score_candidate,
)
from backend.ytm_service import normalize_track  # noqa: E402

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
        tracks = [
            {
                "videoId": "abc123def45",
                "title": "Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]",
                "artists": [{"name": "Sơn Tùng M-TP"}],
                "album": {"name": "Single"},
                "duration": "05:01",
                "thumbnails": [{"url": "https://i.ytimg.com/vi/abc123def45/hqdefault.jpg", "width": 480}],
            }
        ]
    return tracks


def main() -> None:
    tracks = load_real_tracks()
    t0 = time.perf_counter()
    acc = 0.0
    for _ in range(180):
        for tr in tracks[:40]:
            norm = normalize_track(tr)
            if not norm:
                continue
            cleaned = clean_track_title(norm["title"])
            _ = build_query_variants(norm["title"], norm["artist"])
            for cand in SAMPLE_CANDIDATES:
                acc += score_candidate(cand, norm["title"], cleaned, norm["artist"], 300)
            lines = parse_lrc(SAMPLE_LRC)
            acc += len(lines)
    dt = time.perf_counter() - t0
    print(f"bench_workload finished in {dt:.3f}s (acc={acc:.1f}, tracks={len(tracks)})")


if __name__ == "__main__":
    main()
