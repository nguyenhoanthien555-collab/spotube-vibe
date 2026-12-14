use crate::desktop::DesktopSource;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sora_mobile_core::{
    lyrics::{Lyrics, TRANSLATION_LINE_LIMIT, TranslationMode},
    queue::Track,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::LazyLock,
    time::Duration,
};
use url::Url;

#[derive(Clone, Debug)]
pub struct LyricCandidate {
    pub title: String,
    pub artist: String,
    pub duration: u32,
    pub synced_count: usize,
    pub lyrics: Lyrics,
}

#[derive(Default, Deserialize, Serialize)]
pub struct LyricsOverrides {
    entries: HashMap<String, Lyrics>,
}

impl LyricsOverrides {
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("tmp");
        let data = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        fs::write(&tmp, data)?;
        fs::rename(&tmp, path)
    }

    pub fn get(&self, track_id: &str) -> Option<&Lyrics> {
        self.entries.get(track_id)
    }

    pub fn set(&mut self, track_id: String, lyrics: Lyrics) {
        if self.entries.len() >= 300 && !self.entries.contains_key(&track_id)
            && let Some(first) = self.entries.keys().next().cloned()
        {
            self.entries.remove(&first);
        }
        self.entries.insert(track_id, lyrics);
    }

    pub fn set_offset(&mut self, track_id: &str, base: &Lyrics, offset: f64) -> Lyrics {
        let mut updated = self.entries.get(track_id).cloned().unwrap_or_else(|| base.clone());
        updated.offset = (offset.clamp(-5.0, 5.0) * 10.0).round() / 10.0;
        self.set(track_id.to_owned(), updated.clone());
        updated
    }
}

pub fn search_lrclib(query: &str) -> Result<Vec<LyricCandidate>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let mut search_url = Url::parse("https://lrclib.net/api/search").expect("static LRCLIB search");
    search_url.query_pairs_mut().append_pair("q", q);
    let mut response = http_agent()
        .get(search_url.as_str())
        .header("User-Agent", concat!("Sora/", env!("CARGO_PKG_VERSION"), " (Spotube Vibe)"))
        .call()
        .map_err(|e| format!("Không tìm được lời: {e}"))?;
    let candidates: Vec<LrcLib> = response
        .body_mut()
        .with_config()
        .limit(512 * 1024)
        .read_json()
        .unwrap_or_default();
    let mut out = Vec::new();
    for cand in candidates.into_iter().take(18) {
        let synced_raw = cand.synced_lyrics.as_deref().unwrap_or("");
        let plain = cand.plain_lyrics.unwrap_or_default();
        let lyrics = Lyrics::from_lrc(synced_raw, plain, "LRCLIB (Custom)".into());
        if lyrics.is_empty() {
            continue;
        }
        let synced_count = lyrics.synced.len();
        out.push(LyricCandidate {
            title: cand.track_name.unwrap_or_else(|| "Không rõ tên".into()),
            artist: cand.artist_name.unwrap_or_else(|| "Không rõ nghệ sĩ".into()),
            duration: cand.duration.unwrap_or(0.0).max(0.0) as u32,
            synced_count,
            lyrics,
        });
    }
    if let Ok(ne_cands) = search_netease_candidates(q, 0, 3) {
        out.extend(ne_cands);
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.synced_count > 0));
    out.truncate(14);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLib {
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

fn http_agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(14)))
            .max_redirects(2)
            .build()
            .into()
    });
    &AGENT
}

pub fn lookup(source: Option<&DesktopSource>, track: &Track) -> Result<Lyrics, String> {
    let mut fallback = None;
    if let Some(source) = source
        && let Ok(lyrics) = source.lyrics(track)
        && !lyrics.is_empty()
    {
        if !lyrics.synced.is_empty() {
            return Ok(lyrics);
        }
        fallback = Some(lyrics);
    }
    match get_lrclib(track) {
        Ok(lyrics) if !lyrics.synced.is_empty() => Ok(lyrics),
        Ok(lyrics) if !lyrics.is_empty() => Ok(fallback.unwrap_or(lyrics)),
        Ok(_) => Ok(fallback.unwrap_or_default()),
        Err(error) => fallback.ok_or_else(|| error.to_string()),
    }
}

fn clean_title(title: &str) -> String {
    let mut t = title.trim();
    if let Some(idx) = t.find('|').or_else(|| t.find('｜')) {
        let left = t[..idx].trim();
        if left.chars().count() >= 2 {
            t = left;
        }
    }
    let mut out = String::with_capacity(t.len());
    let mut depth = 0usize;
    let mut close = '\0';
    for ch in t.chars() {
        if depth == 0 {
            match ch {
                '(' => {
                    depth = 1;
                    close = ')';
                }
                '[' => {
                    depth = 1;
                    close = ']';
                }
                '【' => {
                    depth = 1;
                    close = '】';
                }
                _ => out.push(ch),
            }
        } else if ch == close {
            depth = 0;
        }
    }
    let mut cleaned = out.split_whitespace().collect::<Vec<_>>().join(" ");
    for marker in [
        " - Official Video",
        " - Official Audio",
        " - Official MV",
        " - Lyrics",
        " Official MV",
        " Official Video",
        " Official Audio",
        " Music Video",
        " Lyric Video",
    ] {
        if let Some(idx) = cleaned.to_lowercase().find(&marker.to_lowercase()) {
            cleaned.truncate(idx);
        }
    }
    cleaned.trim_matches(|c: char| c.is_whitespace() || c == '-' || c == '–').to_owned()
}

fn primary_artist(artist: &str) -> String {
    let s = artist.trim().trim_end_matches("- Topic").trim();
    s.split([',', '&', '×'])
        .next()
        .unwrap_or(s)
        .split("feat.")
        .next()
        .unwrap_or(s)
        .split("ft.")
        .next()
        .unwrap_or(s)
        .trim()
        .to_owned()
}

fn get_lrclib(track: &Track) -> Result<Lyrics, ureq::Error> {
    let clean = clean_title(&track.title);
    let title = if clean.is_empty() { track.title.trim() } else { clean.as_str() };
    let artist = primary_artist(&track.artist);
    if title.is_empty() {
        return Ok(Lyrics::default());
    }
    let mut fallback_plain: Option<Lyrics> = None;

    if !artist.is_empty() {
        let mut url = Url::parse("https://lrclib.net/api/get").expect("static LRCLIB address");
        {
            let mut params = url.query_pairs_mut();
            params
                .append_pair("track_name", title)
                .append_pair("artist_name", &artist);
            if !track.album.is_empty() {
                params.append_pair("album_name", &track.album);
            }
            if (1..=3600).contains(&track.duration) {
                params.append_pair("duration", &track.duration.to_string());
            }
        }
        match http_agent()
            .get(url.as_str())
            .header("User-Agent", concat!("Sora/", env!("CARGO_PKG_VERSION"), " (Spotube Vibe)"))
            .call()
        {
            Ok(mut response) => {
                let data: LrcLib = response
                    .body_mut()
                    .with_config()
                    .limit(256 * 1024)
                    .read_json()?;
                let lyrics = Lyrics::from_lrc(
                    data.synced_lyrics.as_deref().unwrap_or(""),
                    data.plain_lyrics.unwrap_or_default(),
                    "LRCLIB".into(),
                );
                if !lyrics.synced.is_empty() {
                    return Ok(lyrics);
                }
                if !lyrics.is_empty() {
                    fallback_plain = Some(lyrics);
                }
            }
            Err(ureq::Error::StatusCode(404)) => {}
            Err(_) => {}
        }
    }

    // Search LRCLib with strong synced priority (try "title artist", then "title" alone if needed)
    let mut queries = Vec::new();
    if !artist.is_empty() {
        queries.push(format!("{title} {artist}"));
    }
    queries.push(title.to_owned());
    for query in queries {
        let mut search_url =
            Url::parse("https://lrclib.net/api/search").expect("static LRCLIB search");
        search_url.query_pairs_mut().append_pair("q", &query);
        if let Ok(mut response) = http_agent()
            .get(search_url.as_str())
            .header(
                "User-Agent",
                concat!("Sora/", env!("CARGO_PKG_VERSION"), " (Spotube Vibe)"),
            )
            .call()
        {
            let candidates: Vec<LrcLib> = response
                .body_mut()
                .with_config()
                .limit(512 * 1024)
                .read_json()
                .unwrap_or_default();
            if let Some(cand) = pick_best_lrclib(&candidates, title, &artist, track.duration) {
                let lyrics = Lyrics::from_lrc(
                    cand.synced_lyrics.as_deref().unwrap_or(""),
                    cand.plain_lyrics.clone().unwrap_or_default(),
                    "LRCLIB".into(),
                );
                if !lyrics.synced.is_empty() {
                    return Ok(lyrics);
                }
                if fallback_plain.is_none() && !lyrics.is_empty() {
                    fallback_plain = Some(lyrics);
                }
            }
        }
    }

    // NetEase Cloud Music synced LRC fallback (great coverage for V-Pop / Asian tracks)
    if let Some(ne_lyrics) = get_netease(title, &artist, track.duration) {
        return Ok(ne_lyrics);
    }

    Ok(fallback_plain.unwrap_or_default())
}

fn strip_netease_credits(lrc: &str) -> String {
    let mut kept = Vec::new();
    for line in lrc.lines() {
        let body = line
            .rsplit(']')
            .next()
            .unwrap_or(line)
            .trim();
        let is_credit = body.starts_with("作词")
            || body.starts_with("作曲")
            || body.starts_with("编曲")
            || body.starts_with("制作人")
            || body.starts_with("词：")
            || body.starts_with("曲：")
            || body.starts_with("词:")
            || body.starts_with("曲:")
            || body.starts_with("混音")
            || body.starts_with("录音");
        if !is_credit {
            kept.push(line);
        }
    }
    kept.join("\n")
}

fn search_netease_candidates(
    query: &str,
    duration: u32,
    max_fetches: usize,
) -> Result<Vec<LyricCandidate>, String> {
    let form = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("s", query)
        .append_pair("type", "1")
        .append_pair("limit", "4")
        .finish();
    let mut resp = http_agent()
        .post("https://music.163.com/api/search/get")
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .header("Referer", "https://music.163.com/")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(form.as_str())
        .map_err(|e| format!("NetEase search failed: {e}"))?;
    let val: Value = resp
        .body_mut()
        .with_config()
        .limit(256 * 1024)
        .read_json()
        .map_err(|e| format!("NetEase JSON error: {e}"))?;
    let Some(songs) = val
        .get("result")
        .and_then(|r| r.get("songs"))
        .and_then(Value::as_array)
    else {
        return Ok(Vec::new());
    };
    let q_words = word_set(query);
    let mut ranked: Vec<(i32, i64, String, String, u32)> = songs
        .iter()
        .filter_map(|song| {
            let sid = song.get("id")?.as_i64()?;
            let name = song.get("name")?.as_str()?.to_owned();
            let artists = song
                .get("artists")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| a.get("name").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            let dur_s = (song.get("duration").and_then(Value::as_u64).unwrap_or(0) / 1000) as u32;
            let mut score = 0i32;
            let combined = word_set(&format!("{name} {artists}"));
            score += (q_words.intersection(&combined).count() as i32) * 20;
            if duration > 0 && dur_s > 0 {
                let diff = duration.abs_diff(dur_s);
                if diff <= 4 {
                    score += 30;
                } else if diff <= 12 {
                    score += 12;
                } else if diff > 35 {
                    score -= 40;
                }
            }
            Some((score, sid, name, artists, dur_s))
        })
        .collect();
    ranked.sort_by_key(|r| std::cmp::Reverse(r.0));
    let mut out = Vec::new();
    for (_, sid, name, artists, dur_s) in ranked.into_iter().take(max_fetches) {
        let lyric_url = format!("https://music.163.com/api/song/lyric?id={sid}&lv=1&tv=-1");
        let Ok(mut lr) = http_agent()
            .get(&lyric_url)
            .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .header("Referer", "https://music.163.com/")
            .call()
        else {
            continue;
        };
        let Ok(lv) = lr.body_mut().with_config().limit(256 * 1024).read_json::<Value>() else {
            continue;
        };
        let raw_lrc = lv
            .get("lrc")
            .and_then(|o| o.get("lyric"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let clean_lrc = strip_netease_credits(raw_lrc);
        let lyrics = Lyrics::from_lrc(&clean_lrc, String::new(), "NetEase".into());
        if !lyrics.synced.is_empty() {
            let synced_count = lyrics.synced.len();
            out.push(LyricCandidate {
                title: name,
                artist: artists,
                duration: dur_s,
                synced_count,
                lyrics,
            });
        }
    }
    Ok(out)
}

fn get_netease(title: &str, artist: &str, duration: u32) -> Option<Lyrics> {
    let query = if artist.is_empty() {
        title.to_owned()
    } else {
        format!("{title} {artist}")
    };
    let cands = search_netease_candidates(&query, duration, 2).ok()?;
    let t_words = word_set(title);
    cands
        .into_iter()
        .find(|c| {
            let cw = word_set(&c.title);
            !t_words.is_empty() && t_words.intersection(&cw).count() > 0 && !c.lyrics.synced.is_empty()
        })
        .map(|c| c.lyrics)
}

fn word_set(s: &str) -> HashSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn pick_best_lrclib<'a>(
    candidates: &'a [LrcLib],
    title: &str,
    artist: &str,
    duration: u32,
) -> Option<&'a LrcLib> {
    let t_words = word_set(title);
    let a_words = word_set(artist);
    candidates
        .iter()
        .filter(|c| {
            c.synced_lyrics.as_deref().is_some_and(|s| !s.trim().is_empty())
                || c.plain_lyrics.as_deref().is_some_and(|s| !s.trim().is_empty())
        })
        .max_by_key(|c| {
            let mut score = 0i32;
            if c.synced_lyrics.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                score += 140;
            }
            if let Some(ct) = &c.track_name {
                let cw = word_set(ct);
                let overlap = t_words.intersection(&cw).count() as i32;
                score += overlap * 25;
            }
            if !a_words.is_empty()
                && let Some(ca) = &c.artist_name
            {
                let cw = word_set(ca);
                let overlap = a_words.intersection(&cw).count() as i32;
                score += overlap * 20;
            }
            if duration > 0
                && let Some(cd) = c.duration
            {
                let diff = (cd - f64::from(duration)).abs();
                if diff <= 3.0 {
                    score += 35;
                } else if diff <= 12.0 {
                    score += 15;
                } else if diff > 35.0 {
                    score -= 40;
                }
            }
            score
        })
}

pub fn translate_standalone(
    mode: TranslationMode,
    lines: &[String],
) -> Result<Vec<String>, String> {
    if mode == TranslationMode::Off || lines.is_empty() {
        return Ok(Vec::new());
    }
    let count = lines.len().min(TRANSLATION_LINE_LIMIT);
    let slice = &lines[..count];
    if mode == TranslationMode::Roman {
        if let Ok(gtx) = gtx_translate(slice, "en", true)
            && gtx.iter().any(|line| !line.is_empty())
        {
            return Ok(gtx);
        }
        return Ok(slice.iter().map(|line| romanize_offline(line)).collect());
    }
    let tl = match mode {
        TranslationMode::En => "en",
        _ => "vi",
    };
    match gtx_translate(slice, tl, false) {
        Ok(lines) if lines.iter().any(|l| !l.is_empty()) => Ok(lines),
        err => match mymemory_translate(slice, tl) {
            Ok(lines) if lines.iter().any(|l| !l.is_empty()) => Ok(lines),
            _ => err,
        },
    }
}

fn detect_source_lang(lines: &[String]) -> &'static str {
    let mut sample = String::new();
    for line in lines.iter().take(24) {
        sample.push_str(line);
        sample.push(' ');
    }
    if sample.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)) {
        return "ja";
    }
    if sample.chars().any(|c| ('\u{ac00}'..='\u{d7af}').contains(&c)) {
        return "ko";
    }
    if sample.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        return "zh-CN";
    }
    if sample.chars().any(|c| ('\u{0400}'..='\u{04ff}').contains(&c)) {
        return "ru";
    }
    "en"
}

fn decode_basic_html(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn mymemory_translate(lines: &[String], tl: &str) -> Result<Vec<String>, String> {
    let src = detect_source_lang(lines);
    if src == tl {
        return Ok(lines.to_vec());
    }
    let pair = format!("{src}|{tl}");
    let mut cache: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut out = vec![String::new(); lines.len()];
    let mut any_ok = false;

    for (idx, raw) in lines.iter().enumerate() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == "♪" {
            continue;
        }
        if let Some(cached) = cache.get(trimmed) {
            out[idx] = cached.clone();
            if !cached.is_empty() {
                any_ok = true;
            }
            continue;
        }
        if cache.len() >= 40 {
            continue;
        }
        let mut url = Url::parse("https://api.mymemory.translated.net/get")
            .expect("static MyMemory URL");
        {
            let mut params = url.query_pairs_mut();
            let q: String = trimmed.chars().take(480).collect();
            params.append_pair("q", &q).append_pair("langpair", &pair);
        }
        let mut resp = http_agent()
            .get(url.as_str())
            .header("User-Agent", "Mozilla/5.0")
            .call()
            .map_err(|e| format!("Lỗi MyMemory: {e}"))?;
        let data: Value = resp
            .body_mut()
            .with_config()
            .limit(128 * 1024)
            .read_json()
            .map_err(|e| format!("Lỗi đọc MyMemory: {e}"))?;
        let text = data
            .pointer("/responseData/translatedText")
            .and_then(Value::as_str)
            .map(decode_basic_html)
            .unwrap_or_default()
            .trim()
            .to_owned();
        let valid = !text.is_empty() && !text.to_ascii_uppercase().contains("MYMEMORY WARNING");
        if valid {
            any_ok = true;
            cache.insert(trimmed.to_owned(), text.clone());
            out[idx] = text;
        } else {
            cache.insert(trimmed.to_owned(), String::new());
        }
    }
    if any_ok {
        Ok(out)
    } else {
        Err("Không lấy được bản dịch lúc này".into())
    }
}

fn gtx_translate(lines: &[String], tl: &str, roman_only: bool) -> Result<Vec<String>, String> {
    let mut out = vec![String::new(); lines.len()];
    let mut chunks: Vec<Vec<usize>> = Vec::new();
    let mut current = Vec::new();
    let mut cur_len = 0usize;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed == "♪" {
            continue;
        }
        if !current.is_empty() && (cur_len + trimmed.len() > 1200 || current.len() >= 25) {
            chunks.push(current);
            current = Vec::new();
            cur_len = 0;
        }
        current.push(idx);
        cur_len += trimmed.len() + 1;
    }
    if !current.is_empty() {
        chunks.push(current);
    }

    for idxs in chunks {
        let joined = idxs
            .iter()
            .map(|&i| lines[i].trim())
            .collect::<Vec<_>>()
            .join("\n");
        let mut url = Url::parse("https://translate.googleapis.com/translate_a/single")
            .expect("static GTX URL");
        {
            let mut params = url.query_pairs_mut();
            params
                .append_pair("client", "gtx")
                .append_pair("sl", "auto")
                .append_pair("tl", tl)
                .append_pair("dt", if roman_only { "rm" } else { "t" })
                .append_pair("q", &joined);
        }
        let data: Value = http_agent()
            .get(url.as_str())
            .header("User-Agent", "Mozilla/5.0")
            .call()
            .map_err(|e| format!("Lỗi dịch lời: {e}"))?
            .body_mut()
            .with_config()
            .limit(512 * 1024)
            .read_json()
            .map_err(|e| format!("Lỗi đọc bản dịch: {e}"))?;

        let segments = data
            .get(0)
            .and_then(Value::as_array)
            .ok_or("Phản hồi dịch không hợp lệ")?;

        let combined: String = if roman_only {
            segments
                .iter()
                .filter_map(|seg| seg.get(3).and_then(Value::as_str))
                .collect()
        } else {
            segments
                .iter()
                .filter_map(|seg| seg.get(0).and_then(Value::as_str))
                .collect()
        };
        let split: Vec<&str> = combined.lines().collect();
        for (j, &idx) in idxs.iter().enumerate() {
            if let Some(tr) = split.get(j) {
                out[idx] = tr.trim().to_owned();
            }
        }
    }
    Ok(out)
}

fn romanize_offline(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        let code = ch as u32;
        if (0xAC00..=0xD7A3).contains(&code) {
            const L: [&str; 19] = ["g", "kk", "n", "d", "tt", "r", "m", "b", "pp", "s", "ss", "", "j", "jj", "ch", "k", "t", "p", "h"];
            const V: [&str; 21] = ["a", "ae", "ya", "yae", "eo", "e", "yeo", "ye", "o", "wa", "wae", "oe", "yo", "u", "wo", "we", "wi", "yu", "eu", "ui", "i"];
            const T: [&str; 28] = ["", "k", "k", "k", "n", "n", "n", "t", "l", "l", "l", "l", "l", "l", "l", "l", "m", "p", "p", "t", "t", "ng", "t", "t", "k", "t", "p", "t"];
            let s_idx = (code - 0xAC00) as usize;
            let l_i = s_idx / 588;
            let v_i = (s_idx % 588) / 28;
            let t_i = s_idx % 28;
            if out.ends_with(|c: char| c.is_ascii_alphabetic()) {
                out.push('-');
            }
            out.push_str(L[l_i]);
            out.push_str(V[v_i]);
            out.push_str(T[t_i]);
            continue;
        }
        let norm = if (0x30A1..=0x30F6).contains(&code) {
            char::from_u32(code - 0x60).unwrap_or(ch)
        } else {
            ch
        };
        let mapped = match norm {
            'あ' | 'ぁ' => "a", 'い' | 'ぃ' => "i", 'う' | 'ぅ' => "u", 'え' | 'ぇ' => "e", 'お' | 'ぉ' => "o",
            'か' => "ka", 'き' => "ki", 'く' => "ku", 'け' => "ke", 'こ' => "ko",
            'さ' => "sa", 'し' => "shi", 'す' => "su", 'せ' => "se", 'そ' => "so",
            'た' => "ta", 'ち' => "chi", 'つ' => "tsu", 'て' => "te", 'と' => "to",
            'な' => "na", 'に' => "ni", 'ぬ' => "nu", 'ね' => "ne", 'の' => "no",
            'は' => "ha", 'ひ' => "hi", 'ふ' => "fu", 'へ' => "he", 'ほ' => "ho",
            'ま' => "ma", 'み' => "mi", 'む' => "mu", 'め' => "me", 'も' => "mo",
            'や' | 'ゃ' => "ya", 'ゆ' | 'ゅ' => "yu", 'よ' | 'ょ' => "yo",
            'ら' => "ra", 'り' => "ri", 'る' => "ru", 'れ' => "re", 'ろ' => "ro",
            'わ' => "wa", 'を' => "wo", 'ん' => "n",
            'が' => "ga", 'ぎ' => "gi", 'ぐ' => "gu", 'げ' => "ge", 'ご' => "go",
            'ざ' => "za", 'じ' => "ji", 'ず' => "zu", 'ぜ' => "ze", 'ぞ' => "zo",
            'だ' => "da", 'ぢ' => "ji", 'づ' => "zu", 'で' => "de", 'ど' => "do",
            'ば' => "ba", 'び' => "bi", 'ぶ' => "bu", 'べ' => "be", 'ぼ' => "bo",
            'ぱ' => "pa", 'ぴ' => "pi", 'ぷ' => "pu", 'ぺ' => "pe", 'ぽ' => "po",
            'っ' => "",
            other => {
                out.push(other);
                continue;
            }
        };
        out.push_str(mapped);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_youtube_noise_from_titles_and_artists() {
        assert_eq!(clean_title("Lovers Rock (Official Video) | TV Girl"), "Lovers Rock");
        assert_eq!(clean_title("Chạy Ngay Đi - Official MV [4K]"), "Chạy Ngay Đi");
        assert_eq!(primary_artist("TV Girl - Topic"), "TV Girl");
        assert_eq!(primary_artist("Sơn Tùng M-TP feat. Snoop Dogg"), "Sơn Tùng M-TP");
    }

    #[test]
    fn offline_romanizer_converts_kana_and_hangul() {
        assert_eq!(romanize_offline("さくら"), "sakura");
        assert_eq!(romanize_offline("사랑"), "sa-rang");
    }

    #[test]
    fn prefers_synced_candidate_over_plain_and_strips_netease_credits() {
        let plain_only = LrcLib {
            track_name: Some("Giá Như Anh Là Em".into()),
            artist_name: Some("Lệ Quyên".into()),
            duration: Some(260.0),
            plain_lyrics: Some("Thêm một bước tim vỡ một chút".into()),
            synced_lyrics: None,
        };
        let synced = LrcLib {
            track_name: Some("Giá Như Anh Là Em".into()),
            artist_name: Some("Lệ Quyên".into()),
            duration: Some(262.0),
            plain_lyrics: None,
            synced_lyrics: Some("[00:15.56] Thêm một bước tim vỡ một chút".into()),
        };
        let list = [plain_only, synced];
        let picked = pick_best_lrclib(&list, "Giá Như Anh Là Em", "Lệ Quyên", 260).unwrap();
        assert!(picked.synced_lyrics.is_some());

        let cleaned = strip_netease_credits(
            "[00:00.000] 作词 : Hùng Quân\n[00:01.000] 作曲 : Hùng Quân\n[00:15.560] Thêm một bước",
        );
        assert_eq!(cleaned, "[00:15.560] Thêm một bước");
    }
}
