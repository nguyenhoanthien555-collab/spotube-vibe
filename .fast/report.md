# ⚡ Spotube: 2.1× faster

Measured 2026-12-05 on 13th Gen Intel(R) Core(TM) i7-13620H (16 logical CPUs), Windows x86_64.

`C:\Users\Hoan Thien\AppData\Local\Programs\Python\Python313\python.exe E:\Spotube\bench_workload.py` went from **1.09s** to **508ms** (median of 5 rounds, each running the original twice and Rust once in rotated order; middle half of the rounds 2.0–2.1×).

- CPU time 2.1×: **1.08s** → **500ms** (user + system, the app and the processes it waits for)
- A/A control, the original against itself in the same rounds: +0.0% (middle half -1.4% to +1.4%); the Rust ports' change is clearly beyond that

![fast-anything report](report.svg)

| function | per call | checked against |
|---|---|---|
| `backend.lyrics_service.parse_lrc` | **2.8×** (19.3µs → 7.0µs) | 708/708 replay cases, 500 recorded real calls |
| `backend.lyrics_service.score_candidate` | **6.8×** (17.0µs → 2.5µs) | 800/800 replay cases, 500 recorded real calls |

## How the ports were chosen

The last scan profiled `C:\Users\Hoan Thien\AppData\Local\Programs\Python\Python313\python.exe E:\Spotube\bench_workload.py`, which took **3.13s** under the profiler against **1.08s** without it (timed by scan --calibrate): profiling made it run 2.9× as long. Shares are of that profiled run (`total` includes callees; `self` is the function's own body). They are not direct ratios: the profiler slows some code more than the rest, so a share isn't the part of the original's time a port can save.

| # | function | total | self | calls | outcome |
|---|---|---|---|---|---|
| 1 | `backend.lyrics_service.score_candidate` | 63.3% | 4.3% | 28,800 | ported and enabled |
| 2 | `backend.lyrics_service.parse_lrc` | 13.8% | 7.3% | 7,200 | ported and enabled |
| 3 | `backend.lyrics_service.build_query_variants` | 7.6% | 0.8% | 7,200 | portable, not ported |
| 4 | `backend.ytm_service.normalize_track` | 2.7% | 0.8% | 7,200 | portable, not ported |
| 5 | `backend.spotube_sync.upgrade_thumb_url` | 0.6% | 0.2% | 7,200 | too small to matter (0.6% of the run, 2% needed) |
| 6 | `bench_workload.py:load_real_tracks` | 0.0% | 0.0% | 1 | too small to matter (0.0% of the run, 2% needed) |
| 7 | `bench_workload.py:main` | 92.0% | 1.4% | 1 | does I/O: print |
| 8 | `backend.lyrics_service._tokens` | 54.0% | 1.8% | 144,000 | covered by backend.lyrics_service.score_candidate |

7 more functions from the scan ranked lower.

The original code stays in place: set `FAST_ANYTHING_DISABLE=1` to run it, or `fast-anything disable <id>` to remove the switch.

<sub>Made with [fast-anything](https://github.com/EL4CTEO/fast-anything)</sub>
