# Port `backend.lyrics_service.score_candidate` to Rust

You're in a Rust crate fast-anything generated for this: `E:\Spotube\.fast\ports\backend.lyrics_service.score_candidate`.
Write `score_candidate` in `src/lib.rs` so it behaves **exactly** like the Python below, and runs fast.
Only edit files in this folder. Don't touch the Python project.

## The original (backend/lyrics_service.py:175)

```python
def score_candidate(
    cand: dict[str, Any],
    raw_title: str,
    clean_title: str,
    raw_artist: str,
    track_duration: int,
) -> float:
    """Strictly score a lyrics candidate [0..100+]; rejects wrong-artist / wrong-song collisions."""
    c_title = cand.get("title") or ""
    c_artist = cand.get("artist") or ""
    c_dur = int(cand.get("duration") or 0)
    has_synced = bool(cand.get("hasSynced"))
    line_count = int(cand.get("lineCount") or 0)

    q_title_toks = set(_tokens(clean_title))
    q_raw_toks = set(_tokens(raw_title))
    q_art_toks = set(_tokens(primary_artist(raw_artist)))
    c_title_toks = set(_tokens(c_title))
    c_art_toks = set(_tokens(c_artist))

    if not q_title_toks or not c_title_toks:
        return -100.0

    # 1. Title overlap: how much of candidate title appears in our cleaned title?
    title_inter = q_title_toks & c_title_toks
    c_title_cov = len(title_inter) / len(c_title_toks)
    # How much of our cleaned title is explained by candidate (title + artist)?
    combined_cand_toks = c_title_toks | c_art_toks
    q_explained = len(q_title_toks & combined_cand_toks) / len(q_title_toks)

    if c_title_cov < 0.5:
        return -50.0  # Completely different song title

    score = 0.0
    score += c_title_cov * 38.0
    score += q_explained * 32.0

    # Exact folded title equality bonus
    if _fold(c_title).strip() == _fold(clean_title).strip():
        score += 14.0

    # 2. Artist verification (CRITICAL to prevent wrong-artist collisions like Lạc/Trung Quân vs Lạc Quan/Wowy!)
    generic_ch = is_generic_uploader(raw_artist)
    all_raw_art_toks = set(_tokens(raw_artist))
    art_in_artist = (len(all_raw_art_toks & c_art_toks) / len(q_art_toks)) if q_art_toks else 0.0
    # Only count artist-in-title when >=2 artist tokens match raw_title (e.g. "Sơn Tùng MTP") OR uploader is generic/variant
    art_title_hits = len(q_raw_toks & c_art_toks)
    art_in_title = (art_title_hits / len(c_art_toks)) if c_art_toks else 0.0
    strong_art_in_title = (art_in_title >= 0.5 and (art_title_hits >= 2 or generic_ch or bool(_SPEED_VARIANT.search(raw_title))))

    # Extra unexplained words in clean_title beyond candidate title
    extra_title_words = q_title_toks - c_title_toks
    q_title_pure_cov = len(title_inter) / len(q_title_toks)

    if art_in_artist >= 0.5:
        score += 36.0
    elif strong_art_in_title:
        score += 32.0
    elif art_in_artist > 0:
        score += 14.0
    else:
        # Candidate artist matched NEITHER track artist NOR genuine artist-in-title!
        if not generic_ch and not bool(_SPEED_VARIANT.search(raw_title)):
            # Hard reject completely different singer on a genuine artist track
            # (e.g. "SUPERCAR / Zach Templar" MUST NEVER match "SUPERCAR / Sơn Tùng M-TP"!)
            return -50.0
        elif extra_title_words:
            # e.g. clean_title="Em Đừng Đi Sơn Tùng MTP", cand=("Em Đừng Đi", "Lương Gia Huy")
            score -= 48.0
        else:
            score -= 12.0

    # 3. Duration verification (skipped for speed-up/slowed/cover tracks)
    is_variant = bool(_SPEED_VARIANT.search(raw_title))
    if track_duration > 20 and c_dur > 20 and not is_variant:
        diff = abs(track_duration - c_dur)
        if diff <= 5:
            score += 18.0
        elif diff <= 12:
            score += 10.0
        elif diff <= 25:
            score += 2.0
        elif diff <= 45:
            score -= 18.0
        else:
            score -= 40.0

    # 4. Prefer synced lyrics with real substance over tiny/plain ones
    if has_synced and line_count >= 6:
        score += 12.0
    elif has_synced:
        score += 4.0

    return round(score, 2)
```

## Helpers it calls

Port these as private Rust functions in the same crate (they stay in Python for everyone else).

```python
def _fold(s: str) -> str:
    """Lowercase and strip Vietnamese/Latin diacritics while keeping CJK/Kana/Hangul intact."""
    s = (s or "").lower().replace("đ", "d")
    s = unicodedata.normalize("NFKD", s)
    s = "".join(ch for ch in s if not unicodedata.combining(ch))
    # Normalize common Vietnamese/pop artist spelling variants
    s = re.sub(r"\bm[\-\s]?tp\b", "mtp", s)
    return s
```

```python
def _tokens(s: str) -> list[str]:
    folded = _fold(s)
    # Extract alphanumeric words and contiguous CJK/Kana/Hangul blocks
    return re.findall(r"[a-z0-9]+|[\u3040-\u30ff\u3400-\u9fff\uac00-\ud7af]+", folded)
```

```python
def is_generic_uploader(artist: str) -> bool:
    if not artist or not artist.strip():
        return True
    return bool(_GENERIC_UPLOADER.search(artist))
```

```python
def primary_artist(artist: str) -> str:
    s = (artist or "").strip()
    s = re.sub(r"\s*-\s*Topic$", "", s, flags=re.I)
    s = re.split(r"[,&×]|feat\.?|ft\.?", s, maxsplit=1, flags=re.I)[0].strip()
    return s
```

## Real calls

fast-anything recorded 400 real calls (out of 28,800 while the app ran). A few:

```
score_candidate({"title": "Chúng Ta Của Hiện Tại", "artist": "Sơn Tùng M-TP", "duration": 301, "hasSynced": T…  ->  -50.0
score_candidate({"title": "Em Đừng Đi", "artist": "Lương Gia Huy", "duration": 215, "hasSynced": False, "line…  ->  -50.0
score_candidate({"title": "Em Đừng Đi", "artist": "Lương Gia Huy", "duration": 215, "hasSynced": False, "line…  ->  -50.0
score_candidate({"title": "Biên Giới Long Bình", "artist": "Obito Official", "duration": 178, "hasSynced": Tr…  ->  -50.0
score_candidate({"title": "Chúng Ta Của Hiện Tại (Remix)", "artist": "DJ Producer TV Official", "duration": 2…  ->  -50.0
score_candidate({"title": "Chúng Ta Của Hiện Tại (Remix)", "artist": "DJ Producer TV Official", "duration": 2…  ->  -50.0
score_candidate({"title": "Chúng Ta Của Hiện Tại (Remix)", "artist": "DJ Producer TV Official", "duration": 2…  ->  -50.0
score_candidate({"title": "Em Đừng Đi", "artist": "Lương Gia Huy", "duration": 215, "hasSynced": False, "line…  ->  -50.0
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
- Note: calls _fold, _tokens, is_generic_uploader, they get ported together with it.

## Check

Run `cargo check` here. Then fast-anything builds the crate in release mode and replays all 500 recorded calls against it
(`fast-anything verify backend.lyrics_service.score_candidate`).
