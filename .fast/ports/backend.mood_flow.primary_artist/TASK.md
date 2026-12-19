# Port `backend.mood_flow.primary_artist` to Rust

You're in a Rust crate fast-anything generated for this: `C:\Users\Hoan Thien\orca\workspaces\Spotube\Spotube\.fast\ports\backend.mood_flow.primary_artist`.
Write `primary_artist` in `src/lib.rs` so it behaves **exactly** like the Python below, and runs fast.
Only edit files in this folder. Don't touch the Python project.

## The original (backend/mood_flow.py:112)

```python
def primary_artist(artist: str) -> str:
    s = str(artist or "").strip()
    if not s:
        return "unknown"
    head = s.split(",", 1)[0].split("&", 1)[0].split("feat.", 1)[0].split("ft.", 1)[0].strip()
    return _fold(head) or "unknown"
```

## Helpers it calls

Port these as private Rust functions in the same crate (they stay in Python for everyone else).

```python
def _fold(text: str) -> str:
    raw = (text or "").lower().replace("đ", "d")
    norm = unicodedata.normalize("NFKD", raw)
    return "".join(ch for ch in norm if not unicodedata.combining(ch))
```

## Real calls

fast-anything recorded 400 real calls (out of 7,632 while the app ran). A few:

```
primary_artist("Steve Lacy")  ->  "steve lacy"
primary_artist("Maroon 5")  ->  "maroon 5"
primary_artist("MAYDAYs")  ->  "maydays"
primary_artist("The 1975")  ->  "the 1975"
primary_artist("liana flores")  ->  "liana flores"
primary_artist("Sơn Tùng M-TP")  ->  "son tung m-tp"
primary_artist("Daniel Caesar")  ->  "daniel caesar"
primary_artist("RPT MCK")  ->  "rpt mck"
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
- Note: calls _fold, they get ported together with it.

## Check

Run `cargo check` here. Then fast-anything builds the crate in release mode and replays all 500 recorded calls against it
(`fast-anything verify backend.mood_flow.primary_artist`).
