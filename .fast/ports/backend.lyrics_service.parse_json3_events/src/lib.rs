//! Rust port of backend.lyrics_service.parse_json3_events (backend/lyrics_service.py:324).

use pyo3::exceptions::PyTypeError;
use pyo3::intern;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use regex::Regex;
use std::sync::LazyLock;

static RE_CREDIT_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:作词|作曲|编曲|制作人|混音|母带|和声|录音|监制|词|曲|演唱|歌手|Lyricist|Composer|Arranger)\s*[:：]",
    )
    .unwrap()
});

#[inline]
fn round_ms_to_sec(ms: f64) -> f64 {
    if ms == 0.0 {
        return 0.0;
    }
    let val = (ms / 1000.0 * 1000.0).round_ties_even() / 1000.0;
    if val == 0.0 { 0.0 } else { val }
}

#[pyfunction]
fn parse_json3_events<'py>(py: Python<'py>, events: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyList>> {
    if events.is_none() || !events.is_truthy()? {
        return Ok(PyList::empty(py));
    }
    let iter = events
        .try_iter()
        .map_err(|_| PyTypeError::new_err("events must be iterable"))?;

    let k_segs = intern!(py, "segs");
    let k_utf8 = intern!(py, "utf8");
    let k_start = intern!(py, "tStartMs");
    let k_time = intern!(py, "time");
    let k_text = intern!(py, "text");

    let mut parsed: Vec<(f64, String)> = Vec::with_capacity(64);
    let mut joined = String::with_capacity(128);
    let mut collapsed = String::with_capacity(128);

    for item in iter {
        let ev = item?;
        let ev_dict = ev
            .cast::<PyDict>()
            .map_err(|_| PyTypeError::new_err("event must be a dict"))?;

        joined.clear();
        if let Some(segs_obj) = ev_dict.get_item(k_segs)? {
            if segs_obj.is_truthy()? {
                for seg_item in segs_obj.try_iter()? {
                    let seg = seg_item?;
                    let seg_dict = seg.cast::<PyDict>()?;
                    if let Some(u) = seg_dict.get_item(k_utf8)? {
                        let s: &str = u.extract()?;
                        joined.push_str(s);
                    }
                }
            }
        }

        // Python: .replace("\n", " ").strip() then re.sub(r"\s+", " ", txt)
        collapsed.clear();
        let mut prev_space = true;
        for ch in joined.chars() {
            if ch == '\n' || ch.is_whitespace() {
                if !prev_space {
                    collapsed.push(' ');
                    prev_space = true;
                }
            } else {
                collapsed.push(ch);
                prev_space = false;
            }
        }
        if collapsed.ends_with(' ') {
            collapsed.pop();
        }

        if collapsed.is_empty() || RE_CREDIT_LINE.is_match(&collapsed) {
            continue;
        }

        let start_ms: f64 = match ev_dict.get_item(k_start)? {
            Some(v) if v.is_truthy()? => {
                if let Ok(i) = v.extract::<i64>() {
                    i as f64
                } else {
                    v.extract::<f64>()?
                }
            }
            _ => 0.0,
        };

        parsed.push((round_ms_to_sec(start_ms), collapsed.clone()));
    }

    if parsed.len() < 6 {
        return Ok(PyList::empty(py));
    }

    let out = PyList::empty(py);
    for (t, text) in parsed {
        let d = PyDict::new(py);
        d.set_item(k_time, t)?;
        d.set_item(k_text, text)?;
        out.append(d)?;
    }
    Ok(out)
}

#[pymodule]
fn fa_backend_lyrics_service_parse_json3_events(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(parse_json3_events, m)?)?;
    Ok(())
}
