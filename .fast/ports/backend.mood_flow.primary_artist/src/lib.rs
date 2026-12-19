//! Rust port of backend.mood_flow.primary_artist (backend/mood_flow.py:112).

use pyo3::prelude::*;
use std::borrow::Cow;
use unicode_normalization::char::canonical_combining_class;
use unicode_normalization::UnicodeNormalization;

#[inline]
fn fold_text(text: &str) -> String {
    if text.is_ascii() {
        let mut out = String::with_capacity(text.len());
        for b in text.bytes() {
            out.push((b as char).to_ascii_lowercase());
        }
        return out;
    }
    let lower = text.to_lowercase();
    let replaced = lower.replace('đ', "d");
    let mut out = String::with_capacity(replaced.len());
    for ch in replaced.nfkd() {
        if canonical_combining_class(ch) == 0 {
            out.push(ch);
        }
    }
    out
}

#[inline]
fn split_once_head<'a>(s: &'a str, sep: &str) -> &'a str {
    match s.split_once(sep) {
        Some((head, _)) => head,
        None => s,
    }
}

#[pyfunction]
fn primary_artist(artist: &Bound<'_, PyAny>) -> PyResult<String> {
    if artist.is_none() || !artist.is_truthy()? {
        return Ok("unknown".to_string());
    }
    let cow: Cow<'_, str> = if let Ok(s) = artist.extract::<&str>() {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(artist.str()?.extract::<String>()?)
    };
    let s = cow.trim();
    if s.is_empty() {
        return Ok("unknown".to_string());
    }
    let mut head = split_once_head(s, ",");
    head = split_once_head(head, "&");
    head = split_once_head(head, "feat.");
    head = split_once_head(head, "ft.");
    let folded = fold_text(head.trim());
    if folded.is_empty() {
        Ok("unknown".to_string())
    } else {
        Ok(folded)
    }
}

#[pymodule]
fn fa_backend_mood_flow_primary_artist(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(primary_artist, m)?)?;
    Ok(())
}
