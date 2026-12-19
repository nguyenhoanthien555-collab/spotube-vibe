# Port `backend.lyrics_service.clean_track_title` to Rust

You're in a Rust crate fast-anything generated for this: `C:\Users\Hoan Thien\orca\workspaces\Spotube\Spotube\.fast\ports\backend.lyrics_service.clean_track_title`.
Write `clean_track_title` in `src/lib.rs` so it behaves **exactly** like the Python below, and runs fast.
Only edit files in this folder. Don't touch the Python project.

## The original (backend/lyrics_service.py:104)

```python
def clean_track_title(title: str) -> str:
    """Strip YouTube noise: smart pipe picking, track numbers, brackets, speed-up clauses, MV/Lyrics/HD."""
    s = (title or "").strip()
    # Pick the first non-noise pipe-separated segment (handles both "Song | MV" and "Vietsub | Song - Artist | Lyrics")
    if "|" in s or "｜" in s:
        parts = [p.strip() for p in re.split(r"[|｜]", s) if p.strip()]
        chosen = ""
        for p in parts:
            cand = _clean_segment_noise(p)
            if len(cand) >= 2:
                chosen = cand
                break
        if not chosen and parts:
            for p in parts:
                cand = _clean_segment_noise(p)
                if cand:
                    chosen = cand
                    break
        return chosen
    return _clean_segment_noise(s)
```

## Helpers it calls

Port these as private Rust functions in the same crate (they stay in Python for everyone else).

```python
def _clean_segment_noise(seg: str) -> str:
    """Strip brackets, trailing variant clauses, and YouTube noise words from a single segment."""
    t = (seg or "").strip()
    t = re.sub(r"^\d{1,2}\s*[\.\-\s]\s*(?=[A-Za-zÀ-ỹ\u3040-\u9fff])", "", t)
    t = re.sub(r"\s*[\(\[\【][^)\]\】]*[\)\]\】]", " ", t)
    t = re.sub(
        r"\s*[/\-–—]\s*(?:speed\s*up|sped\s*up|slowed|reverb|remix|cover|live|acoustic|official|m/?v|lyrics?|audio|ver\.?|version|hd|4k|prod\.?|ft\.?|feat\.?).*$",
        "",
        t,
        flags=re.I,
    )
    if " / " in t:
        first = t.split(" / ", 1)[0].strip()
        if len(first) >= 2:
            t = first
    t = _JUNK_WORDS.sub(" ", t)
    return re.sub(r"\s+", " ", t).strip(" -–—/|｜")
```

## Real calls

fast-anything recorded 400 real calls (out of 4,320 while the app ran). A few:

```
clean_track_title("Anh Đã Ổn Hơn (Official MV) | 4K Lyrics")  ->  "Anh Đã Ổn Hơn"
clean_track_title("Superpowers (Official MV) | 4K Lyrics")  ->  "Superpowers"
clean_track_title("Cry (Official MV) | 4K Lyrics")  ->  "Cry"
clean_track_title("Phép Màu (Đàn Cá Gỗ Original Soundtrack) (feat. Minh Tốc & Lam) (Official MV) | 4K Lyrics")  ->  "Phép Màu"
clean_track_title("Mộng Chiều Xuân (Official MV) | 4K Lyrics")  ->  "Mộng Chiều Xuân"
clean_track_title("Apocalypse (Official MV) | 4K Lyrics")  ->  "Apocalypse"
clean_track_title("Payphone (feat. Wiz Khalifa) (Official MV) | 4K Lyrics")  ->  "Payphone"
clean_track_title("Heather (Official MV) | 4K Lyrics")  ->  "Heather"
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
- Note: calls _clean_segment_noise, they get ported together with it.

## Check

Run `cargo check` here. Then fast-anything builds the crate in release mode and replays all 500 recorded calls against it
(`fast-anything verify backend.lyrics_service.clean_track_title`).
