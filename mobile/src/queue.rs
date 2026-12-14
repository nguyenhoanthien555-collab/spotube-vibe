use crate::lyrics::{Lyrics, TranslationMode};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::File,
    io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub duration: u32,
    #[serde(default)]
    pub thumbnail: String,
    #[serde(default)]
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lyrics: Option<Lyrics>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Next {
    Play(usize),
    ExtendRadio,
    Stop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Previous {
    Play(usize),
    Restart,
    Stop,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", from = "SavedQueue")]
pub struct Queue {
    queue: Vec<Track>,
    recent: Vec<Track>,
    current_index: usize,
    shuffle: bool,
    repeat: Repeat,
    endless_playback: bool,
}

pub struct QueueWriter {
    pending: mpsc::Sender<Queue>,
    worker: thread::JoinHandle<()>,
}

impl QueueWriter {
    pub fn start(
        path: PathBuf,
        report_error: impl Fn(io::Error) + Send + 'static,
    ) -> io::Result<Self> {
        let (pending, updates) = mpsc::channel::<Queue>();
        let worker = thread::Builder::new()
            .name("sora-queue-save".into())
            .spawn(move || {
                while let Ok(mut newest) = updates.recv() {
                    for update in updates.try_iter() {
                        newest = update;
                    }
                    if let Err(error) = newest.save(&path) {
                        report_error(error);
                    }
                }
            })?;
        Ok(Self { pending, worker })
    }

    pub fn enqueue(&self, queue: &Queue) -> bool {
        self.pending.send(queue.clone()).is_ok()
    }

    pub fn close(self) -> thread::Result<()> {
        drop(self.pending);
        self.worker.join()
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SavedQueue {
    queue: Vec<Track>,
    recent: Vec<Track>,
    current_index: i64,
    shuffle: bool,
    repeat: Repeat,
    endless_playback: bool,
}

impl Default for SavedQueue {
    fn default() -> Self {
        Self {
            queue: Vec::new(),
            recent: Vec::new(),
            current_index: 0,
            shuffle: false,
            repeat: Repeat::Off,
            endless_playback: true,
        }
    }
}

impl From<SavedQueue> for Queue {
    fn from(saved: SavedQueue) -> Self {
        let mut queue = Self {
            queue: Vec::new(),
            recent: saved.recent,
            current_index: 0,
            shuffle: saved.shuffle,
            repeat: saved.repeat,
            endless_playback: saved.endless_playback,
        };
        queue.replace(
            saved.queue,
            usize::try_from(saved.current_index.max(0)).unwrap_or(usize::MAX),
        );
        queue.recent.truncate(50);
        queue
    }
}

impl Default for Queue {
    fn default() -> Self {
        SavedQueue::default().into()
    }
}

impl Queue {
    pub fn read(path: &Path) -> io::Result<Self> {
        match File::open(path) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let directory = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(temporary.as_file_mut(), self)?;
        temporary.as_file().sync_all()?;
        temporary.persist(path)?;
        Ok(())
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn endless_playback(&self) -> bool {
        self.endless_playback
    }

    pub fn set_shuffle(&mut self, shuffle: bool) {
        self.shuffle = shuffle;
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    pub fn set_endless_playback(&mut self, enabled: bool) {
        self.endless_playback = enabled;
    }

    pub fn tracks(&self) -> &[Track] {
        &self.queue
    }

    pub fn recent(&self) -> &[Track] {
        &self.recent
    }

    pub fn record_current_playback(&mut self) -> bool {
        let Some(track) = self.current().filter(|track| !track.id.is_empty()) else {
            return false;
        };
        if self
            .recent
            .first()
            .is_some_and(|recent| recent.id == track.id)
        {
            return false;
        }
        let mut track = track.clone();
        track.lyrics = None;
        self.recent.retain(|recent| recent.id != track.id);
        self.recent.insert(0, track);
        self.recent.truncate(50);
        true
    }

    pub fn clear_recent(&mut self) {
        self.recent.clear();
    }

    pub fn replace_recent(&mut self, mut tracks: Vec<Track>) {
        for track in &mut tracks {
            track.lyrics = None;
        }
        tracks.truncate(50);
        self.recent = tracks;
    }

    pub fn current_index(&self) -> Option<usize> {
        (!self.queue.is_empty()).then_some(self.current_index)
    }

    pub fn current(&self) -> Option<&Track> {
        self.queue.get(self.current_index)
    }

    pub fn save_current_translation(&mut self, mode: TranslationMode, lines: Vec<String>) -> bool {
        let Some(index) = self.current_index() else { return false };
        self.queue[index].lyrics.as_mut().is_some_and(|lyrics| lyrics.save_translation(mode, lines))
    }

    pub fn save_current_lyrics(&mut self, id: &str, lyrics: Lyrics) -> bool {
        let Some(index) = self.current_index() else {
            return false;
        };
        let track = &mut self.queue[index];
        if track.id != id {
            return false;
        }
        track.lyrics = Some(lyrics);
        true
    }

    pub fn replace(&mut self, tracks: Vec<Track>, start: usize) {
        self.current_index = start.min(tracks.len().saturating_sub(1));
        self.queue = tracks;
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index >= self.queue.len() {
            return false;
        }
        self.current_index = index;
        true
    }

    pub fn enqueue(&mut self, track: Track, play_next: bool) {
        if play_next && !self.queue.is_empty() {
            self.queue.insert(self.current_index + 1, track);
        } else {
            self.queue.push(track);
        }
    }

    pub fn append_recommendations(&mut self, tracks: Vec<Track>) -> bool {
        let mut seen: HashSet<_> = self.queue.iter().map(|track| track.id.clone()).collect();
        let previous_len = self.queue.len();
        self.queue.extend(
            tracks
                .into_iter()
                .filter(|track| !track.id.is_empty() && seen.insert(track.id.clone())),
        );
        self.queue.len() != previous_len
    }

    pub fn remove_upcoming(&mut self, index: usize) -> Option<Track> {
        if index <= self.current_index || index >= self.queue.len() {
            return None;
        }
        Some(self.queue.remove(index))
    }

    pub fn clear_upcoming(&mut self) -> bool {
        let keep = self.current_index.saturating_add(1).min(self.queue.len());
        if keep >= self.queue.len() {
            return false;
        }
        self.queue.truncate(keep);
        true
    }

    pub fn move_upcoming(&mut self, from: usize, to: usize) -> bool {
        let upcoming = (self.current_index + 1)..self.queue.len();
        if !upcoming.contains(&from) || !upcoming.contains(&to) {
            return false;
        }
        let track = self.queue.remove(from);
        self.queue.insert(to, track);
        true
    }

    pub fn set_modes(&mut self, shuffle: bool, repeat: Repeat, endless_playback: bool) {
        self.shuffle = shuffle;
        self.repeat = repeat;
        self.endless_playback = endless_playback;
    }

    /// `shuffle_pick` chooses an index among the other tracks. It stays under
    /// the caller's control so the player can preload the same choice it plays.
    pub fn next(&self, manual: bool, shuffle_pick: usize) -> Next {
        self.next_available(manual, shuffle_pick, |_| true)
    }

    pub fn next_available(
        &self,
        manual: bool,
        shuffle_pick: usize,
        available: impl Fn(&Track) -> bool,
    ) -> Next {
        let Some(current) = self.current_index() else {
            return Next::Stop;
        };
        if !manual && self.repeat == Repeat::One && available(&self.queue[current]) {
            return Next::Play(current);
        }
        let len = self.queue.len();
        if self.shuffle && len > 1 {
            let choices: Vec<_> = (0..len)
                .filter(|&index| index != current && available(&self.queue[index]))
                .collect();
            if !choices.is_empty() {
                return Next::Play(choices[shuffle_pick % choices.len()]);
            }
        }
        if let Some(index) = (current + 1..len).find(|&index| available(&self.queue[index])) {
            return Next::Play(index);
        }
        if self.repeat == Repeat::All
            && let Some(index) = (0..=current).find(|&index| available(&self.queue[index]))
        {
            return Next::Play(index);
        }
        if self.endless_playback {
            return Next::ExtendRadio;
        }
        Next::Stop
    }

    pub fn previous(&self, position_ms: u64) -> Previous {
        self.previous_available(position_ms, |_| true)
    }

    pub fn previous_available(
        &self,
        position_ms: u64,
        available: impl Fn(&Track) -> bool,
    ) -> Previous {
        let Some(current) = self.current_index() else {
            return Previous::Stop;
        };
        if position_ms > 3500 && available(&self.queue[current]) {
            return Previous::Restart;
        }
        if let Some(index) = (0..current)
            .rev()
            .find(|&index| available(&self.queue[index]))
        {
            return Previous::Play(index);
        }
        if self.repeat == Repeat::All
            && let Some(index) = (current..self.queue.len())
                .rev()
                .find(|&index| available(&self.queue[index]))
        {
            return Previous::Play(index);
        }
        if available(&self.queue[current]) {
            Previous::Restart
        } else {
            Previous::Stop
        }
    }
}
