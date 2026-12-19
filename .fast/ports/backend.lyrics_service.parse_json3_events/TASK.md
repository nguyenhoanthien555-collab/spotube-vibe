# Port `backend.lyrics_service.parse_json3_events` to Rust

You're in a Rust crate fast-anything generated for this: `C:\Users\Hoan Thien\orca\workspaces\Spotube\Spotube\.fast\ports\backend.lyrics_service.parse_json3_events`.
Write `parse_json3_events` in `src/lib.rs` so it behaves **exactly** like the Python below, and runs fast.
Only edit files in this folder. Don't touch the Python project.

## The original (backend/lyrics_service.py:324)

```python
def parse_json3_events(events: list[dict[str, Any]]) -> list[dict[str, Any]]:
    lines: list[dict[str, Any]] = []
    for ev in events or []:
        segs = ev.get("segs") or []
        txt = "".join(s.get("utf8", "") for s in segs).replace("\n", " ").strip()
        txt = re.sub(r"\s+", " ", txt)
        if txt and not _CREDIT_LINE.match(txt):
            lines.append({"time": round((ev.get("tStartMs") or 0) / 1000.0, 3), "text": txt})
    return lines if len(lines) >= 6 else []
```

## Real calls

fast-anything recorded 400 real calls (out of 2,160 while the app ran). A few:

```
parse_json3_events([{"tStartMs": 1200, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": "0\nđêm chill"}]}…  ->  [{"time": 1.2, "text": "Dòng lời nhạc mẫu số 0 đêm chill"},…
parse_json3_events([{"tStartMs": 1200, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": "0\nđêm chill"}]}…  ->  [{"time": 1.2, "text": "Dòng lời nhạc mẫu số 0 đêm chill"},…
parse_json3_events([{"tStartMs": 1200, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": "0\nđêm chill"}]}…  ->  [{"time": 1.2, "text": "Dòng lời nhạc mẫu số 0 đêm chill"},…
parse_json3_events([{"tStartMs": 1200, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": "0\nđêm chill"}]}…  ->  [{"time": 1.2, "text": "Dòng lời nhạc mẫu số 0 đêm chill"},…
parse_json3_events([{"tStartMs": 1200, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": "0\nđêm chill"}]}…  ->  [{"time": 1.2, "text": "Dòng lời nhạc mẫu số 0 đêm chill"},…
parse_json3_events([{"tStartMs": 1200, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": "0\nđêm chill"}]}…  ->  [{"time": 1.2, "text": "Dòng lời nhạc mẫu số 0 đêm chill"},…
parse_json3_events([{"tStartMs": 1200, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": "0\nđêm chill"}]}…  ->  [{"time": 1.2, "text": "Dòng lời nhạc mẫu số 0 đêm chill"},…
parse_json3_events([{"tStartMs": 1200, "segs": [{"utf8": "Dòng lời nhạc mẫu số "}, {"utf8": "0\nđêm chill"}]}…  ->  [{"time": 1.2, "text": "Dòng lời nhạc mẫu số 0 đêm chill"},…
```

100 more recorded calls are held out: verify checks them too and reports a mismatch there without the values.

## Rules

- Same result for every input, edge cases included: empty input, zero, negatives, NaN and infinity, non-ASCII text, very long input. verify tests these too.
- Python `str` indexes by Unicode code point: use `.chars()` (or bytes only after checking `is_ascii()`).
- Python ints don't overflow. `i64` is fine unless the recorded values are bigger.
- Floats must match within 1e-9 of their size (or of the largest value in the same list), and zeros keep their sign: -0.0 is not 0.0. Keep the same order of float operations.
- `.sum()` of an empty float iterator is -0.0 in Rust: start float sums with `fold(0.0, |a, x| a + x)`.
- Where Python raises, raise too (`PyValueError::new_err(...)`, `PyKeyError`, ...).
- Make it fast: no needless allocation or cloning, borrow inputs, `with_capacity`, fast paths for common cases.
- std only, unless a crate clearly pays off. Keep the function and module names as they are.

## Check

Run `cargo check` here. Then fast-anything builds the crate in release mode and replays all 500 recorded calls against it
(`fast-anything verify backend.lyrics_service.parse_json3_events`).
