# ⚡ Spotube: 2.1× faster

Measured 2026-12-15 on 13th Gen Intel(R) Core(TM) i7-13620H (16 logical CPUs), Windows x86_64.

`E:\Spotube\.venv\Scripts\python.exe bench_workload.py` went from **1.98s** to **954ms** (median of 5 rounds, each running the original twice and Rust once in rotated order; middle half of the rounds 1.8–2.4×).

- CPU time 2.2×: **1.69s** → **734ms** (user + system, the app and the processes it waits for)
- A/A control, the original against itself in the same rounds: +4.0% (middle half -11.2% to +26.6%); the Rust ports' change is clearly beyond that

![fast-anything report](report.svg)

| function | per call | checked against |
|---|---|---|
| `backend.lyrics_service.build_query_variants` | **4.2×** (42.2µs → 10.0µs) | 397/397 replay cases, 180 recorded real calls |
| `backend.lyrics_service.clean_track_title` | **4.1×** (8.6µs → 2.1µs) | 760/760 replay cases, 500 recorded real calls |
| `backend.lyrics_service.parse_json3_events` | **7.4×** (259.1µs → 35.0µs) | 706/706 replay cases, 500 recorded real calls |
| `backend.lyrics_service.parse_lrc` | **2.8×** (19.3µs → 7.0µs) | 708/708 replay cases, 500 recorded real calls |
| `backend.lyrics_service.score_candidate` | **6.8×** (17.0µs → 2.5µs) | 800/800 replay cases, 500 recorded real calls |
| `backend.mood_flow.primary_artist` | **4.2×** (1.7µs → 416ns) | 773/773 replay cases, 500 recorded real calls |

## How the ports were chosen

The last scan profiled `E:\Spotube\.venv\Scripts\python.exe bench_workload.py`, which took **2.59s** under the profiler against **1.98s** without it (the original's median above): profiling made it run 1.3× as long. Shares are of that profiled run (`total` includes callees; `self` is the function's own body). They are not direct ratios: the profiler slows some code more than the rest, so a share isn't the part of the original's time a port can save.

| # | function | total | self | calls | outcome |
|---|---|---|---|---|---|
| 1 | `backend.lyrics_service.parse_json3_events` | 43.6% | 10.6% | 2,160 | ported and enabled |
| 2 | `backend.mood_flow.primary_artist` | 3.3% | 0.6% | 7,632 | ported and enabled |
| 3 | `backend.lyrics_service.clean_track_title` | 2.3% | 0.3% | 2,160 | ported and enabled |
| 4 | `backend.ytm_service.normalize_track` | 1.9% | 0.5% | 2,160 | too small to matter (1.9% of the run, 2% needed) |
| 5 | `backend.mood_flow._clean_track` | 1.7% | 1.1% | 8,112 | too small to matter (1.7% of the run, 2% needed) |
| 6 | `backend.ytm_service._same_song_title` | 1.6% | 0.1% | 600 | too small to matter (1.6% of the run, 2% needed) |
| 7 | `backend.sora_jam.sanitize_jam_track` | 1.0% | 0.6% | 3,690 | too small to matter (1.0% of the run, 2% needed) |
| 8 | `backend.spotube_sync.upgrade_thumb_url` | 0.4% | 0.1% | 2,160 | too small to matter (0.4% of the run, 2% needed) |

32 more functions from the scan ranked lower.

The original code stays in place: set `FAST_ANYTHING_DISABLE=1` to run it, or `fast-anything disable <id>` to remove the switch.

<sub>Made with [fast-anything](https://github.com/EL4CTEO/fast-anything)</sub>
