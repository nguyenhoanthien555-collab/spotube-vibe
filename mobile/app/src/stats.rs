use sora_mobile_core::{
    listening::{self, History, MIN_LISTENED_MS, Period, Session, Summary},
    queue::Track,
};
use std::{io, path::PathBuf, sync::mpsc, thread, time::Instant};

pub enum Update {
    Summary(i32, Summary),
    Cleared(i32, Summary),
    Error(String),
}

enum Work {
    Save(Session),
    Summarise(i32),
    Clear(i32),
}

pub struct Recorder {
    jobs: mpsc::Sender<Work>,
    worker: thread::JoinHandle<()>,
    session: Option<Session>,
    sample: Option<(u32, Instant)>,
    saved: u64,
}

impl Recorder {
    pub fn start(path: PathBuf, send: impl Fn(Update) + Send + 'static) -> io::Result<Self> {
        let (jobs, pending) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("sora-listening".into())
            .spawn(move || {
                let mut history = match History::read(&path) {
                    Ok(history) => history,
                    Err(error) => {
                        send(Update::Error(error.to_string()));
                        return;
                    }
                };
                for job in pending {
                    match job {
                        Work::Save(session) => {
                            history.record(session);
                            if let Err(error) = history.save(&path) {
                                send(Update::Error(error.to_string()));
                            }
                        }
                        Work::Summarise(index) => {
                            send(Update::Summary(index, history.summary(Period::from_index(index), listening::now())));
                        }
                        Work::Clear(index) => {
                            let empty = History::default();
                            match empty.save(&path) {
                                Ok(()) => {
                                    history = empty;
                                    send(Update::Cleared(index, history.summary(Period::from_index(index), listening::now())));
                                }
                                Err(error) => send(Update::Error(error.to_string())),
                            }
                        }
                    }
                }
            })?;
        Ok(Self { jobs, worker, session: None, sample: None, saved: 0 })
    }

    pub fn start_track(&mut self, mut track: Track) {
        self.finish_track();
        track.lyrics = None;
        track.path = None;
        self.session = Some(Session {
            id: format!("{:032x}", fastrand::u128(..)),
            track,
            timestamp: listening::now().timestamp(),
            milliseconds: 0,
        });
    }

    pub fn sample(&mut self, position: u32, playing: bool, speed: u16) -> bool {
        let Some(session) = self.session.as_mut() else { return false };
        let now = Instant::now();
        if let Some((previous, measured)) = self.sample.take() {
            let wall = now.duration_since(measured).as_millis() as f64;
            let heard = f64::from(position.saturating_sub(previous)) * 100.0 / f64::from(speed.max(1));
            session.milliseconds += heard.min(wall) as u64;
        }
        self.sample = playing.then_some((position, now));
        let checkpoint = if self.saved == 0 { MIN_LISTENED_MS } else { 15_000 };
        if session.milliseconds.saturating_sub(self.saved) >= checkpoint {
            return self.flush();
        }
        false
    }

    pub fn reset_sample(&mut self) {
        self.sample = None;
    }

    pub fn flush(&mut self) -> bool {
        if let Some(session) = &self.session
            && session.milliseconds >= MIN_LISTENED_MS
            && session.milliseconds > self.saved
            && self.jobs.send(Work::Save(session.clone())).is_ok()
        {
            self.saved = session.milliseconds;
            return true;
        }
        false
    }

    pub fn finish_track(&mut self) {
        self.flush();
        self.session = None;
        self.sample = None;
        self.saved = 0;
    }

    pub fn summary(&mut self, period: i32) -> bool {
        self.flush();
        self.jobs.send(Work::Summarise(period)).is_ok()
    }

    pub fn clear(&mut self, period: i32, playing: Option<Track>) -> bool {
        if self.jobs.send(Work::Clear(period)).is_err() {
            return false;
        }
        self.session = None;
        self.reset_sample();
        self.saved = 0;
        if let Some(track) = playing {
            self.start_track(track);
        }
        true
    }

    pub fn close(mut self) {
        self.finish_track();
        drop(self.jobs);
        let _ = self.worker.join();
    }
}
