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
