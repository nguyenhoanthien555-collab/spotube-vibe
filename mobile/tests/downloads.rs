use sora_mobile_core::downloads::{AudioFormat, Downloads, PlaybackSource};
use sora_mobile_core::queue::Track;
use std::fs;
use std::io::{self, Read};
use std::sync::{Barrier, mpsc};
use std::thread;
use std::time::Duration;

fn track() -> Track {
    serde_json::from_str(r#"{"id":"track-a","title":"Bài hát","lyrics":{"synced":[{"time":3.5,"text":"Hai"},{"time":1.0,"text":"Một"}]}}"#).unwrap()
}

#[test]
fn publishes_completed_audio_to_an_open_library_and_resolves_it_offline() {
    let root = tempfile::tempdir().unwrap();
    let downloads = Downloads::open(root.path().to_owned()).unwrap();
    let (snapshot, changes) = downloads.subscribe();
    assert!(snapshot.is_empty());
    assert_eq!(
        downloads.playback_source("track-a", true),
        PlaybackSource::Online
    );
    assert_eq!(
        downloads.playback_source("track-a", false),
        PlaybackSource::UnavailableOffline
    );

    let contents = b"sample audio";
    let saved = downloads
        .save(
            track(),
            AudioFormat::M4a,
            &contents[..],
            Some(contents.len() as u64),
        )
        .unwrap();
    let event = changes.recv_timeout(Duration::from_secs(1)).unwrap();
    assert_eq!(event.track, track());
    assert_eq!(event.audio_path, saved.audio_path);
    assert_eq!(event.bytes, contents.len() as u64);
    assert_eq!(fs::read(&event.audio_path).unwrap(), contents);
    assert_eq!(
        downloads.playback_source("track-a", false),
        PlaybackSource::Downloaded(event.audio_path.clone())
    );

    let reopened = Downloads::open(root.path().to_owned()).unwrap();
    let (snapshot, _) = reopened.subscribe();
    assert_eq!(snapshot[0].audio_path, event.audio_path);
    assert_eq!(snapshot[0].bytes, event.bytes);
    let lyrics = snapshot[0].track.lyrics.as_ref().unwrap();
    assert_eq!(lyrics.synced[0].text, "Một");
    assert_eq!(lyrics.active_line(3.5), Some(1));
}

struct PausedDownload {
    started: Option<mpsc::Sender<()>>,
    resume: mpsc::Receiver<()>,
}

impl Read for PausedDownload {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let Some(started) = self.started.take() else {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "lost network",
            ));
        };
        started.send(()).unwrap();
        self.resume.recv().unwrap();
        buffer[0] = 42;
        Ok(1)
    }
}

#[test]
fn importing_identical_audio_under_another_name_publishes_once() {
    let root = tempfile::tempdir().unwrap();
    let downloads = Downloads::open(root.path().to_owned()).unwrap();
    let (_, changes) = downloads.subscribe();
    let contents = b"sample document";
    assert!(
        downloads
            .import(track(), AudioFormat::Mp3, &contents[..], Some(15))
            .unwrap()
    );
    let entry = changes.try_recv().unwrap();
    assert!(entry.track.id.starts_with("local::"));
    assert_eq!(entry.track.source, "local");
    assert!(entry.track.path.is_none());
    let mut renamed = track();
    renamed.title = "Renamed".into();
    assert!(
        !downloads
            .import(renamed, AudioFormat::Mp3, &contents[..], None)
            .unwrap()
    );
    assert!(changes.try_recv().is_err());
    assert!(matches!(
        downloads.playback_source(&entry.track.id, false),
        PlaybackSource::Downloaded(_)
    ));
    assert_eq!(fs::read(&entry.audio_path).unwrap(), contents);

    let reopened = Downloads::open(root.path().to_owned()).unwrap();
    assert_eq!(reopened.subscribe().0.len(), 1);
    assert_eq!(reopened.audio_path(&entry.track.id), Some(entry.audio_path));
}

#[test]
fn interrupted_download_is_hidden_and_can_be_retried() {
    let root = tempfile::tempdir().unwrap();
    let downloads = Downloads::open(root.path().to_owned()).unwrap();
    let (_, changes) = downloads.subscribe();
    let (started_tx, started_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();

    thread::scope(|scope| {
        let transfer = scope.spawn(|| {
            downloads.save(
                track(),
                AudioFormat::Mp3,
                PausedDownload {
                    started: Some(started_tx),
                    resume: resume_rx,
                },
                Some(2),
            )
        });
        started_rx.recv().unwrap();
        assert!(matches!(changes.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert_eq!(
            downloads.playback_source("track-a", false),
            PlaybackSource::UnavailableOffline
        );
        resume_tx.send(()).unwrap();
        assert_eq!(
            transfer.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::ConnectionReset
        );
    });

    assert!(matches!(changes.try_recv(), Err(mpsc::TryRecvError::Empty)));
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    let error = downloads
        .save(track(), AudioFormat::Mp3, &b"a"[..], Some(2))
        .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    downloads
        .save(track(), AudioFormat::Mp3, &b"abc"[..], Some(3))
        .unwrap();
    assert!(changes.try_recv().is_ok());
}

#[test]
fn concurrent_completions_publish_one_library_entry() {
    let root = tempfile::tempdir().unwrap();
    let downloads = Downloads::open(root.path().to_owned()).unwrap();
    let (_, changes) = downloads.subscribe();
    let start = Barrier::new(2);
    thread::scope(|scope| {
        let save = || {
            start.wait();
            downloads
                .save(track(), AudioFormat::Flac, &b"file"[..], Some(4))
                .unwrap()
                .audio_path
        };
        let first = scope.spawn(save);
        let second = scope.spawn(save);
        assert_eq!(first.join().unwrap(), second.join().unwrap());
    });
    assert_eq!(changes.try_iter().count(), 1);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}
