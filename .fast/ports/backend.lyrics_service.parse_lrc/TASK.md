# Port `backend.lyrics_service.parse_lrc` to Rust

You're in a Rust crate fast-anything generated for this: `E:\Spotube\.fast\ports\backend.lyrics_service.parse_lrc`.
Write `parse_lrc` in `src/lib.rs` so it behaves **exactly** like the Python below, and runs fast.
Only edit files in this folder. Don't touch the Python project.

## The original (backend/lyrics_service.py:59)

```python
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
```

## Real calls

fast-anything recorded 400 real calls (out of 7,200 while the app ran). A few:

```
parse_lrc("[00:12.34]Đêm nay mưa rơi ngoài hiên vắng\n[00:16.80]Anh ngồi nhớ em từng phút giây\n[00:21.15][01…  ->  [{"time": 12.34, "text": "Đêm nay mưa rơi ngoài hiên vắng"}…
parse_lrc("[00:12.34]Đêm nay mưa rơi ngoài hiên vắng\n[00:16.80]Anh ngồi nhớ em từng phút giây\n[00:21.15][01…  ->  [{"time": 12.34, "text": "Đêm nay mưa rơi ngoài hiên vắng"}…
parse_lrc("[00:12.34]Đêm nay mưa rơi ngoài hiên vắng\n[00:16.80]Anh ngồi nhớ em từng phút giây\n[00:21.15][01…  ->  [{"time": 12.34, "text": "Đêm nay mưa rơi ngoài hiên vắng"}…
parse_lrc("[00:12.34]Đêm nay mưa rơi ngoài hiên vắng\n[00:16.80]Anh ngồi nhớ em từng phút giây\n[00:21.15][01…  ->  [{"time": 12.34, "text": "Đêm nay mưa rơi ngoài hiên vắng"}…
parse_lrc("[00:12.34]Đêm nay mưa rơi ngoài hiên vắng\n[00:16.80]Anh ngồi nhớ em từng phút giây\n[00:21.15][01…  ->  [{"time": 12.34, "text": "Đêm nay mưa rơi ngoài hiên vắng"}…
parse_lrc("[00:12.34]Đêm nay mưa rơi ngoài hiên vắng\n[00:16.80]Anh ngồi nhớ em từng phút giây\n[00:21.15][01…  ->  [{"time": 12.34, "text": "Đêm nay mưa rơi ngoài hiên vắng"}…
parse_lrc("[00:12.34]Đêm nay mưa rơi ngoài hiên vắng\n[00:16.80]Anh ngồi nhớ em từng phút giây\n[00:21.15][01…  ->  [{"time": 12.34, "text": "Đêm nay mưa rơi ngoài hiên vắng"}…
parse_lrc("[00:12.34]Đêm nay mưa rơi ngoài hiên vắng\n[00:16.80]Anh ngồi nhớ em từng phút giây\n[00:21.15][01…  ->  [{"time": 12.34, "text": "Đêm nay mưa rơi ngoài hiên vắng"}…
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
(`fast-anything verify backend.lyrics_service.parse_lrc`).
