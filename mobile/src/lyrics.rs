use serde::{Deserialize, Serialize};

const HIGHLIGHT_LEAD_SECONDS: f64 = 0.15;

#[derive(Debug, Deserialize, PartialEq, Serialize)]
pub struct LyricLine {
    pub time: f64,
    pub text: String,
}

#[derive(Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Lyrics {
    pub synced: Vec<LyricLine>,
    pub plain: String,
    pub source: String,
    pub offset: f64,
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
