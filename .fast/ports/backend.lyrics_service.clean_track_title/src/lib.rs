//! Rust port of backend.lyrics_service.clean_track_title (backend/lyrics_service.py:104).

use pyo3::prelude::*;
use regex::Regex;
use std::sync::LazyLock;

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

#[inline]
fn is_track_title_start(ch: char) -> bool {
    ch.is_ascii_alphabetic()
        || ('\u{00C0}'..='\u{1EF9}').contains(&ch)
        || ('\u{3040}'..='\u{9FFF}').contains(&ch)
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

#[pyfunction]
fn clean_track_title(title: Option<&str>) -> String {
    let s = title.unwrap_or("").trim();
    if s.contains('|') || s.contains('｜') {
        let parts: Vec<&str> = RE_PIPE
            .split(s)
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();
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

#[pymodule]
fn fa_backend_lyrics_service_clean_track_title(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(clean_track_title, m)?)?;
    Ok(())
}
