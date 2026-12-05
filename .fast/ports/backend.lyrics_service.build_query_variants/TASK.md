# Port `backend.lyrics_service.build_query_variants` to Rust

You're in a Rust crate fast-anything generated for this: `C:\Users\Hoan Thien\orca\workspaces\Spotube\Spotube\.fast\ports\backend.lyrics_service.build_query_variants`.
Write `build_query_variants` in `src/lib.rs` so it behaves **exactly** like the Python below, and runs fast.
Only edit files in this folder. Don't touch the Python project.

## The original (backend/lyrics_service.py:124)

```python
def build_query_variants(title: str, artist: str) -> list[tuple[str, str]]:
    """Generate smart ordered (query_text, artist_hint) pairs."""
    clean = clean_track_title(title)
    # Normalize "MTP" -> "M-TP" for LRCLib exact spelling too
    clean_norm = re.sub(r"\bMTP\b", "M-TP", clean, flags=re.I)
    p_art = primary_artist(artist)
    generic_ch = is_generic_uploader(p_art)

    variants: list[tuple[str, str]] = []
    seen: set[tuple[str, str]] = set()

    def add(t: str, a: str) -> None:
        t2, a2 = re.sub(r"\s+", " ", t).strip(), a.strip()
        key = (t2.lower(), a2.lower())
        if t2 and key not in seen:
            seen.add(key)
            variants.append((t2, a2))

    # 1. Clean title + real artist (skip artist if uploader looks like a reupload TV/Lyrics channel)
    if not generic_ch:
        add(clean_norm, p_art)
        if clean_norm.lower() != clean.lower():
            add(clean, p_art)

    # 2. Clean title alone (handles "Em Đừng Đi Sơn Tùng M-TP" where artist is inside title!)
    add(clean_norm, "")
    if clean_norm.lower() != clean.lower():
        add(clean, "")

    # 3. If clean title has >= 5 words (often "<Song Name> <Artist Name>"), try trimming last 1-2 words
    #    e.g. "Em Đừng Đi Sơn Tùng M-TP" -> "Em Đừng Đi Sơn Tùng" (hits LRCLib cleanly!)
    words = clean.split()
    if len(words) >= 5:
        add(" ".join(words[:-1]), "" if generic_ch else p_art)
        if not generic_ch:
            add(" ".join(words[:-1]), "")

    # 4. Bilingual split on " - " (e.g. "アメヲマツ、 - Ame Wo Matsu")
    if " - " in clean:
        for part in [p.strip() for p in clean.split(" - ") if len(p.strip()) >= 2]:
            if not generic_ch:
                add(part, p_art)
            add(part, "")

    # 4.5 Unaccented normalized variant (catches LRCLib/NetEase uploads stripped of Vietnamese diacritics)
    unacc = _fold(clean_norm).strip()
    if unacc and unacc != clean_norm.lower():
        if not generic_ch:
            add(unacc, _fold(p_art).strip())
        add(unacc, "")

    # 5. Fallback with raw channel artist if we skipped it earlier
    if generic_ch and p_art:
        add(clean_norm, p_art)

    return variants[:7]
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
def clean_track_title(title: str) -> str:
    """Strip YouTube noise: full-width/ASCII pipes, track numbers, brackets, speed-up clauses, MV/Lyrics/HD."""
    s = (title or "").strip()
    # Cut after ASCII '|' or full-width Japanese '｜'
    if "|" in s or "｜" in s:
        left = re.split(r"[|｜]", s, maxsplit=1)[0].strip()
        if len(left) >= 2:
            s = left
    # Strip leading album track numbers like "04 Chiec Khan Gio Am" or "01. Title"
    s = re.sub(r"^\d{1,2}\s*[\.\-\s]\s*(?=[A-Za-zÀ-ỹ\u3040-\u9fff])", "", s)
    # Remove (...), [...], 【...】
    s = re.sub(r"\s*[\(\[\【][^)\]\】]*[\)\]\】]", " ", s)
    # Remove trailing clauses after - or / that contain speed up / cover / remix / official / mv
    s = re.sub(
        r"\s*[/\-–—]\s*(?:speed\s*up|sped\s*up|slowed|reverb|remix|cover|live|acoustic|official|m/?v|lyrics?|audio|ver\.?|version|hd|4k|prod\.?|ft\.?|feat\.?).*$",
        "",
        s,
        flags=re.I,
    )
    if " / " in s:
        first = s.split(" / ", 1)[0].strip()
        if len(first) >= 2:
            s = first
    # Strip standalone YouTube noise words (e.g. "Em Đừng Đi Sơn Tùng MTP MV Lyrics HD")
    s = _JUNK_WORDS.sub(" ", s)
    s = re.sub(r"\s+", " ", s).strip(" -–—/|｜")
    return s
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

fast-anything recorded 144 real calls (out of 180 while the app ran). A few:

```
build_query_variants("Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP")  ->  [("Sơn Tùng M-TP", "Sơn Tùng M-TP"), ("Sơn Tùng M-TP", ""),…
build_query_variants("Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP")  ->  [("Sơn Tùng M-TP", "Sơn Tùng M-TP"), ("Sơn Tùng M-TP", ""),…
build_query_variants("Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP")  ->  [("Sơn Tùng M-TP", "Sơn Tùng M-TP"), ("Sơn Tùng M-TP", ""),…
build_query_variants("Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP")  ->  [("Sơn Tùng M-TP", "Sơn Tùng M-TP"), ("Sơn Tùng M-TP", ""),…
build_query_variants("Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP")  ->  [("Sơn Tùng M-TP", "Sơn Tùng M-TP"), ("Sơn Tùng M-TP", ""),…
build_query_variants("Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP")  ->  [("Sơn Tùng M-TP", "Sơn Tùng M-TP"), ("Sơn Tùng M-TP", ""),…
build_query_variants("Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP")  ->  [("Sơn Tùng M-TP", "Sơn Tùng M-TP"), ("Sơn Tùng M-TP", ""),…
build_query_variants("Sơn Tùng M-TP | Chúng Ta Của Hiện Tại (Official Music Video) [HD]", "Sơn Tùng M-TP")  ->  [("Sơn Tùng M-TP", "Sơn Tùng M-TP"), ("Sơn Tùng M-TP", ""),…
```

36 more recorded calls are held out: verify checks them too and reports a mismatch there without the values.

## Rules

- Same result for every input, edge cases included: empty input, zero, negatives, NaN and infinity, non-ASCII text, very long input. verify tests these too.
- Python `str` indexes by Unicode code point: use `.chars()` (or bytes only after checking `is_ascii()`).
- Python ints don't overflow. `i64` is fine unless the recorded values are bigger.
- Floats must match within 1e-9 of their size (or of the largest value in the same list), and zeros keep their sign: -0.0 is not 0.0. Keep the same order of float operations.
- `.sum()` of an empty float iterator is -0.0 in Rust: start float sums with `fold(0.0, |a, x| a + x)`.
- Where Python raises, raise too (`PyValueError::new_err(...)`, `PyKeyError`, ...).
- Make it fast: no needless allocation or cloning, borrow inputs, `with_capacity`, fast paths for common cases.
- std only, unless a crate clearly pays off. Keep the function and module names as they are.
- Note: calls _fold, clean_track_title, is_generic_uploader, they get ported together with it.

## Check

Run `cargo check` here. Then fast-anything builds the crate in release mode and replays all 180 recorded calls against it
(`fast-anything verify backend.lyrics_service.build_query_variants`).
