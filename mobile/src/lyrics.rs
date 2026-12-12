use serde::{Deserialize, Serialize};

const HIGHLIGHT_LEAD_SECONDS: f64 = 0.15;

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
