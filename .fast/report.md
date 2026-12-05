# ⚡ Spotube: 1.1× faster

Measured 2026-12-05 on 13th Gen Intel(R) Core(TM) i7-13620H (16 logical CPUs), Windows x86_64.

`E:\Spotube\.venv\Scripts\python.exe bench_workload.py` went from **479ms** to **469ms** (median of 5 rounds, each running the original twice and Rust once in rotated order; middle half of the rounds 0.9–1.2×).

- CPU time 1.0×: **438ms** → **375ms** (user + system, the app and the processes it waits for)
- A/A control, the original against itself in the same rounds: -9.3% (middle half -18.5% to -5.5%); the Rust ports' change is within that noise

![fast-anything report](report.svg)

| function | per call | checked against |
|---|---|---|
| `backend.lyrics_service.build_query_variants` | **3.4×** (34.3µs → 10.1µs) | 397/397 replay cases, 180 recorded real calls |
| `backend.lyrics_service.parse_lrc` | **2.8×** (19.3µs → 7.0µs) | 708/708 replay cases, 500 recorded real calls |
| `backend.lyrics_service.score_candidate` | **6.8×** (17.0µs → 2.5µs) | 800/800 replay cases, 500 recorded real calls |

## How the ports were chosen

The last scan profiled `E:\Spotube\.venv\Scripts\python.exe bench_workload.py`, which took **451ms** under the profiler against **424ms** without it (timed by scan --calibrate): profiling made it run 1.1× as long. Shares are of that profiled run (`total` includes callees; `self` is the function's own body). They are not direct ratios: the profiler slows some code more than the rest, so a share isn't the part of the original's time a port can save.

| # | function | total | self | calls | outcome |
|---|---|---|---|---|---|
| 1 | `backend.lyrics_service.build_query_variants` | 2.6% | 0.2% | 180 | ported and enabled |
| 2 | `backend.ytm_service.normalize_track` | 0.4% | 0.1% | 180 | too small to matter (0.4% of the run, 2% needed) |
| 3 | `bench_workload.py:load_real_tracks` | 0.0% | 0.0% | 1 | too small to matter (0.0% of the run, 2% needed) |
| 4 | `backend.spotube_sync.upgrade_thumb_url` | 0.0% | 0.0% | 180 | too small to matter (0.0% of the run, 2% needed) |
| 5 | `bench_workload.py:main` | 5.7% | 0.1% | 1 | does I/O: print |
| 6 | `backend.lyrics_service.clean_track_title` | 1.4% | 0.2% | 360 | covered by backend.lyrics_service.build_query_variants |
| 7 | `backend.lyrics_service._fold` | 0.8% | 0.1% | 360 | covered by backend.lyrics_service.build_query_variants |
| 8 | `backend.lyrics_service.build_query_variants.<locals>.add` | 0.6% | 0.2% | 720 | nested function |

6 more functions from the scan ranked lower.

The original code stays in place: set `FAST_ANYTHING_DISABLE=1` to run it, or `fast-anything disable <id>` to remove the switch.

<sub>Made with [fast-anything](https://github.com/EL4CTEO/fast-anything)</sub>
