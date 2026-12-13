use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const HIGHLIGHT_LEAD_SECONDS: f64 = 0.15;
pub const TRANSLATION_LINE_LIMIT: usize = 300;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TranslationMode {
    #[default]
    Off,
    Vi,
    Roman,
    En,
}

impl TranslationMode {
    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Vi,
            2 => Self::Roman,
            3 => Self::En,
            _ => Self::Off,
        }
    }

    pub fn index(self) -> i32 {
        match self {
            Self::Off => 0,
            Self::Vi => 1,
            Self::Roman => 2,
            Self::En => 3,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct LyricLine {
    pub time: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Lyrics {
    #[serde(deserialize_with = "ordered_lines")]
    pub synced: Vec<LyricLine>,
    pub plain: String,
    pub source: String,
    pub offset: f64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    translations: BTreeMap<TranslationMode, Vec<String>>,
}

fn ordered_lines<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<LyricLine>, D::Error> {
    let mut lines = Vec::<LyricLine>::deserialize(deserializer)?;
    lines.retain(|line| line.time.is_finite() && line.time >= 0.0 && !line.text.trim().is_empty());
    lines.sort_by(|left, right| left.time.total_cmp(&right.time));
    Ok(lines)
}

impl Lyrics {
    pub fn from_lrc(lrc: &str, plain: String, source: String) -> Self {
        let mut synced = Vec::new();
        for line in lrc.lines() {
            let mut text = line.trim();
            let mut timestamps = Vec::new();
            while let Some((tag, rest)) = text
                .strip_prefix('[')
                .and_then(|value| value.split_once(']'))
            {
                let Some(seconds) = lrc_timestamp(tag) else {
                    break;
                };
                timestamps.push(seconds);
                text = rest.trim_start();
            }
            if !text.is_empty() {
                synced.extend(timestamps.into_iter().map(|time| LyricLine {
                    time,
                    text: text.to_owned(),
                }));
            }
        }
        synced.sort_by(|left, right| left.time.total_cmp(&right.time));
        Self {
            synced,
            plain,
            source,
            offset: 0.0,
            translations: BTreeMap::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.synced.is_empty() && self.plain.trim().is_empty()
    }

    /// The lyrics service supplies synced lines in timestamp order.
    pub fn active_line(&self, position_seconds: f64) -> Option<usize> {
        let position = position_seconds + self.offset;
        self.synced
            .partition_point(|line| position >= line.time - HIGHLIGHT_LEAD_SECONDS)
            .checked_sub(1)
    }

    pub fn seek_position(&self, index: usize) -> Option<f64> {
        self.synced
            .get(index)
            .map(|line| (line.time - self.offset).max(0.0))
    }

    pub fn translation(&self, mode: TranslationMode) -> Option<&[String]> {
        self.translations.get(&mode).map(Vec::as_slice)
    }

    pub fn save_translation(&mut self, mode: TranslationMode, lines: Vec<String>) -> bool {
        if mode == TranslationMode::Off
            || lines.len() != self.synced.len().min(TRANSLATION_LINE_LIMIT)
            || !lines.iter().any(|line| !line.trim().is_empty())
        {
            return false;
        }
        self.translations.insert(mode, lines);
        true
    }
}

fn lrc_timestamp(value: &str) -> Option<f64> {
    let (minutes, clock) = value.split_once(':')?;
    let minutes: u32 = minutes.parse().ok()?;
    let (seconds, decimal) = clock.split_once(['.', ':']).unwrap_or((clock, ""));
    let seconds: u32 = seconds.parse().ok()?;
    if seconds >= 60 || decimal.len() > 3 || !decimal.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let fraction = if decimal.is_empty() {
        0.0
    } else {
        f64::from(decimal.parse::<u32>().ok()?) / 10_f64.powi(decimal.len() as i32)
    };
    Some(f64::from(minutes) * 60.0 + f64::from(seconds) + fraction)
}
