//! Rust port of backend.lyrics_service.build_query_variants (backend/lyrics_service.py:124).

use pyo3::prelude::*;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;
use unicode_normalization::char::canonical_combining_class;
use unicode_normalization::UnicodeNormalization;

static RE_PIPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[|｜]").unwrap());
static RE_TRACK_NUM_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{1,2}\s*[\.\-\s]\s*").unwrap());
static RE_BRACKETS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*[(\[【][^)\]】]*[)\]】]").unwrap());
static RE_TRAILING_VARIANT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\s*[/\-–—]\s*(?:speed\s*up|sped\s*up|slowed|reverb|remix|cover|live|acoustic|official|m/?v|lyrics?|audio|ver\.?|version|hd|4k|prod\.?|ft\.?|feat\.?).*$",
    )
    .unwrap()
});
static RE_JUNK_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:official|m/?v|music\s*video|lyrics?\s*video|lyrics?|audio|video|hd|4k|hq|1080p|720p|vietsub|engsub|karaoke|full\s*hd|full|visualizer|prod\.?|ft\.?|feat\.?)\b",
    )
    .unwrap()
});
static RE_WS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
static RE_MTP_UPPER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bMTP\b").unwrap());
static RE_MTP_FOLD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bm[\-\s]?tp\b").unwrap());
static RE_TOPIC_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s*-\s*Topic$").unwrap());
static RE_ARTIST_SPLIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)[,&×]|feat\.?|ft\.?").unwrap());
static RE_GENERIC_UPLOADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:tv|lyrics?|music|channel|official|vevo|beat|audio|records?|entertainment|media|studio|vibes?|chill|lofi|radio|mix|topic|vietsub|engsub|subteam|karaoke|cover|remix|nightcore|speed\s*up|sped\s*up|slowed|edm|nhac|am\s*nhac|moi\s*ngay|tong\s*hop|giai\s*tri|playlist|sound)\b",
    )
    .unwrap()
});
static RE_DASH_SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+[-–—]\s+").unwrap());

#[inline]
fn is_track_title_start(ch: char) -> bool {
    ch.is_ascii_alphabetic()
        || ('\u{00C0}'..='\u{1EF9}').contains(&ch)
        || ('\u{3040}'..='\u{9FFF}').contains(&ch)
}

#[inline]
fn fold_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    if s.is_ascii() {
        for b in s.bytes() {
            out.push((b as char).to_ascii_lowercase());
        }
    } else {
        let lower = s.to_lowercase();
        let replaced = lower.replace('đ', "d");
        for ch in replaced.nfkd() {
            if canonical_combining_class(ch) == 0 {
                out.push(ch);
            }
        }
    }
    if out.contains("tp") && RE_MTP_FOLD.is_match(&out) {
        return RE_MTP_FOLD.replace_all(&out, "mtp").into_owned();
    }
    out
}

fn clean_segment_noise(seg: &str) -> String {
    let mut s = seg.trim().to_string();
    if let Some(m) = RE_TRACK_NUM_PREFIX.find(&s) {
        if let Some(next_ch) = s[m.end()..].chars().next() {
            if is_track_title_start(next_ch) {
                s = s[m.end()..].to_string();
            }
        }
    }
    if s.contains('(') || s.contains('[') || s.contains('【') {
        s = RE_BRACKETS.replace_all(&s, " ").into_owned();
    }
    if s.contains('/') || s.contains('-') || s.contains('–') || s.contains('—') {
        s = RE_TRAILING_VARIANT.replace_all(&s, "").into_owned();
    }
    if let Some((first_raw, _)) = s.split_once(" / ") {
        let first = first_raw.trim();
        if first.chars().count() >= 2 {
            s = first.to_string();
        }
    }
    s = RE_JUNK_WORDS.replace_all(&s, " ").into_owned();
    let collapsed = RE_WS.replace_all(&s, " ");
    collapsed
        .trim_matches(|c: char| matches!(c, ' ' | '-' | '–' | '—' | '/' | '|' | '｜'))
        .to_string()
}

fn clean_track_title(title: &str) -> String {
    let s = title.trim();
    if s.contains('|') || s.contains('｜') {
        let parts: Vec<&str> = RE_PIPE.split(s).map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
        for p in &parts {
            let cand = clean_segment_noise(p);
            if cand.chars().count() >= 2 {
                return cand;
            }
        }
        for p in &parts {
            let cand = clean_segment_noise(p);
            if !cand.is_empty() {
                return cand;
            }
        }
        return String::new();
    }
    clean_segment_noise(s)
}

#[inline]
fn primary_artist(artist: &str) -> &str {
    let mut s = artist.trim();
    if let Some(m) = RE_TOPIC_SUFFIX.find(s) {
        s = &s[..m.start()];
    }
    if let Some(m) = RE_ARTIST_SPLIT.find(s) {
        s = &s[..m.start()];
    }
    s.trim()
}

#[inline]
fn is_generic_uploader(artist: &str) -> bool {
    if artist.trim().is_empty() {
        return true;
    }
    let folded = fold_str(artist);
    RE_GENERIC_UPLOADER.is_match(&folded)
}

#[pyfunction]
fn build_query_variants(title: &str, artist: &str) -> Vec<(String, String)> {
    let clean = clean_track_title(title);
    let clean_norm = if RE_MTP_UPPER.is_match(&clean) {
        RE_MTP_UPPER.replace_all(&clean, "M-TP").into_owned()
    } else {
        clean.clone()
    };
    let p_art = primary_artist(artist);
    let generic_ch = is_generic_uploader(p_art);

    let mut variants: Vec<(String, String)> = Vec::with_capacity(7);
    let mut seen: HashSet<(String, String)> = HashSet::with_capacity(8);

    let mut add = |t: &str, a: &str| {
        let t2 = RE_WS.replace_all(t, " ").trim().to_string();
        let a2 = a.trim().to_string();
        if !t2.is_empty() {
            let key = (t2.to_lowercase(), a2.to_lowercase());
            if seen.insert(key) {
                variants.push((t2, a2));
            }
        }
    };

    let clean_lower = clean.to_lowercase();
    let clean_norm_lower = clean_norm.to_lowercase();

    // 1. Clean title + real artist
    if !generic_ch {
        add(&clean_norm, p_art);
        if clean_norm_lower != clean_lower {
            add(&clean, p_art);
        }
    }

    // 2. Clean title alone
    add(&clean_norm, "");
    if clean_norm_lower != clean_lower {
        add(&clean, "");
    }

    // 3. Trim last word when >= 5 words
    let words: Vec<&str> = clean.split_whitespace().collect();
    if words.len() >= 5 {
        let trimmed = words[..words.len() - 1].join(" ");
        add(&trimmed, if generic_ch { "" } else { p_art });
        if !generic_ch {
            add(&trimmed, "");
        }
    }

    // 4. Split on ASCII/Unicode dash (" - ", " – ", " — ")
    let dash_parts: Vec<&str> = RE_DASH_SPLIT
        .split(&clean)
        .map(|p| p.trim())
        .filter(|p| p.chars().count() >= 2)
        .collect();
    if dash_parts.len() >= 2 {
        if generic_ch && dash_parts.len() == 2 {
            add(dash_parts[0], dash_parts[1]);
            add(dash_parts[1], dash_parts[0]);
        }
        for part in dash_parts {
            if !generic_ch {
                add(part, p_art);
            }
            add(part, "");
        }
    }

    // 4.5 Unaccented normalized variant
    let unacc_raw = fold_str(&clean_norm);
    let unacc = unacc_raw.trim();
    if !unacc.is_empty() && unacc != clean_norm_lower {
        if !generic_ch {
            let art_fold = fold_str(p_art);
            add(unacc, art_fold.trim());
        }
        add(unacc, "");
    }

    // 5. Fallback with raw channel artist
    if generic_ch && !p_art.is_empty() {
        add(&clean_norm, p_art);
    }

    variants.truncate(7);
    variants
}

#[pymodule]
fn fa_backend_lyrics_service_build_query_variants(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(build_query_variants, m)?)?;
    Ok(())
}
