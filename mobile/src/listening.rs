use crate::queue::Track;
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, TimeDelta, Timelike};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs::File, io, path::Path};

const MAX_SESSIONS: usize = 8_000;
pub const MIN_LISTENED_MS: u64 = 8_000;
const MAX_LISTENED_MS: u64 = 7_200_000;

#[derive(Clone, Copy, Default)]
pub enum Period {
    #[default]
    Week,
    Month,
    All,
}

impl Period {
    pub fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Month,
            2 => Self::All,
            _ => Self::Week,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Session {
    pub id: String,
    pub track: Track,
    pub timestamp: i64,
    pub milliseconds: u64,
}

#[derive(Default, Deserialize, Serialize)]
pub struct History {
    sessions: Vec<Session>,
}

#[derive(Default)]
pub struct Summary {
    pub milliseconds: u64,
    pub plays: usize,
    pub tracks: usize,
    pub artists: usize,
    pub streak: u32,
    pub peak_hour: Option<usize>,
    pub daily: Vec<(String, u64)>,
    pub top_tracks: Vec<(Track, u32)>,
    pub top_artists: Vec<(String, u64)>,
}

impl History {
    pub fn read(path: &Path) -> io::Result<Self> {
        match File::open(path) {
            Ok(file) => {
                let mut history: Self = serde_json::from_reader(file)?;
                history.trim();
                Ok(history)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let directory = path.parent().filter(|path| !path.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(temporary.as_file_mut(), self)?;
        temporary.as_file().sync_all()?;
        temporary.persist(path)?;
        Ok(())
    }

    pub fn record(&mut self, mut session: Session) {
        if session.milliseconds < MIN_LISTENED_MS || session.track.id.is_empty() {
            return;
        }
        session.milliseconds = session.milliseconds.min(MAX_LISTENED_MS);
        if let Some(previous) = self.sessions.last_mut()
            && previous.id == session.id
        {
            previous.milliseconds = previous.milliseconds.max(session.milliseconds);
        } else {
            self.sessions.push(session);
            self.trim();
        }
    }

    pub fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    pub fn replace_sessions(&mut self, sessions: Vec<Session>) {
        self.sessions = sessions;
        self.trim();
    }

    fn trim(&mut self) {
        let extra = self.sessions.len().saturating_sub(MAX_SESSIONS);
        self.sessions.drain(..extra);
    }

    pub fn summary(&self, period: Period, now: DateTime<Local>) -> Summary {
        let cutoff = match period {
            Period::Week => (now - TimeDelta::days(7)).timestamp(),
            Period::Month => (now - TimeDelta::days(30)).timestamp(),
            Period::All => i64::MIN,
        };
        let mut summary = Summary::default();
        let (mut tracks, mut artists, mut days) = (HashMap::new(), HashMap::new(), HashMap::<NaiveDate, u64>::new());
        let mut hours = [0u64; 24];
        for event in self.sessions.iter().filter(|event| event.timestamp >= cutoff) {
            let Some(stamp) = DateTime::from_timestamp(event.timestamp, 0) else { continue };
            let local = stamp.with_timezone(&Local);
            let ms = event.milliseconds.min(MAX_LISTENED_MS);
            summary.milliseconds = summary.milliseconds.saturating_add(ms);
            summary.plays += 1;
            *days.entry(local.date_naive()).or_default() += ms;
            hours[local.hour() as usize] += ms;

            let track = tracks.entry(event.track.id.as_str()).or_insert((&event.track, 0u32, 0u64));
            track.1 += 1;
            track.2 += ms;
            let artist = event.track.artist.split(',').next().unwrap_or_default().trim();
            let artist = if artist.is_empty() { "Nghệ sĩ chưa rõ" } else { artist };
            let group = artists.entry(artist.to_lowercase()).or_insert((artist, 0u64, 0u32));
            group.1 += ms;
            group.2 += 1;
        }
        summary.tracks = tracks.len();
        summary.artists = artists.len();
        let mut tracks: Vec<_> = tracks.into_values().collect();
        tracks.sort_by(|a, b| (b.1, b.2).cmp(&(a.1, a.2)).then(a.0.title.cmp(&b.0.title)));
        summary.top_tracks = tracks.into_iter().take(10).map(|(track, plays, _)| (track.clone(), plays)).collect();
        let mut artists: Vec<_> = artists.into_values().collect();
        artists.sort_by(|a, b| (b.1, b.2).cmp(&(a.1, a.2)).then(a.0.cmp(b.0)));
        summary.top_artists = artists.into_iter().take(8).map(|(name, ms, _)| (name.to_owned(), ms)).collect();

        let chart_days = if matches!(period, Period::Week) { 7 } else { 14 };
        let today = now.date_naive();
        summary.daily = (0..chart_days).rev().filter_map(|offset| {
            let date = today.checked_sub_days(Days::new(offset))?;
            let label = format!("{:02}/{:02}", date.day(), date.month());
            Some((label, days.get(&date).copied().unwrap_or_default()))
        }).collect();
        let mut day = Some(today);
        if !days.contains_key(&today) {
            day = today.pred_opt();
        }
        while let Some(date) = day.filter(|date| days.contains_key(date)) {
            summary.streak += 1;
            day = date.pred_opt();
        }
        summary.peak_hour = hours.into_iter().enumerate().rev().max_by_key(|(_, ms)| *ms)
            .filter(|(_, ms)| *ms > 0)
            .map(|(hour, _)| hour);
        summary
    }
}

pub fn now() -> DateTime<Local> {
    Local::now()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(history: &mut History, id: &str, when: DateTime<Local>, milliseconds: u64) {
        history.record(Session {
            id: id.into(),
            track: serde_json::from_str(r#"{"id":"song","title":"Song","artist":"Artist, Guest"}"#).unwrap(),
            timestamp: when.timestamp(),
            milliseconds,
        });
    }

    #[test]
    fn summarises_ranges_and_keeps_checkpoint_updates_in_one_play() {
        let mut history = History::default();
        let now = now();
        record(&mut history, "old", now - TimeDelta::days(10), 20_000);
        record(&mut history, "yesterday", now - TimeDelta::days(1), 11_000);
        record(&mut history, "today", now, 8_000);
        record(&mut history, "today", now, 10_000);
        record(&mut history, "skip", now, 3_000);
        let weekly = history.summary(Period::Week, now);
        assert_eq!((weekly.plays, weekly.milliseconds, weekly.streak), (2, 21_000, 2));
        assert_eq!((weekly.tracks, weekly.artists), (1, 1));
        assert_eq!(weekly.top_tracks[0].1, 2);
        assert_eq!(weekly.top_artists[0], ("Artist".into(), 21_000));
        assert_eq!(weekly.daily.len(), 7);
        assert_eq!(history.summary(Period::Month, now).plays, 3);

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("listening.json");
        history.save(&path).unwrap();
        assert_eq!(History::read(&path).unwrap().summary(Period::All, now).milliseconds, 41_000);
    }
}
