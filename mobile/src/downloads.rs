use crate::queue::Track;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    Aac,
    Flac,
    M4a,
    Mp3,
    Ogg,
    Wav,
    Webm,
}

impl AudioFormat {
    pub fn from_extension(extension: &str) -> Option<Self> {
        match extension.to_ascii_lowercase().as_str() {
            "aac" => Some(Self::Aac),
            "flac" => Some(Self::Flac),
            "m4a" => Some(Self::M4a),
            "mp3" => Some(Self::Mp3),
            "ogg" | "oga" => Some(Self::Ogg),
            "wav" => Some(Self::Wav),
            "webm" => Some(Self::Webm),
            _ => None,
        }
    }

    fn filename(self) -> &'static str {
        match self {
            Self::Aac => "audio.aac",
            Self::Flac => "audio.flac",
            Self::M4a => "audio.m4a",
            Self::Mp3 => "audio.mp3",
            Self::Ogg => "audio.ogg",
            Self::Wav => "audio.wav",
            Self::Webm => "audio.webm",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DownloadedTrack {
    pub track: Track,
    pub audio_path: PathBuf,
    pub bytes: u64,
}

#[derive(Debug, Eq, PartialEq)]
pub enum PlaybackSource {
    Downloaded(PathBuf),
    Online,
    UnavailableOffline,
}

#[derive(Deserialize, Serialize)]
struct DownloadMetadata {
    track: Track,
    format: AudioFormat,
    bytes: u64,
}

impl DownloadMetadata {
    fn into_entry(self, directory: &Path) -> io::Result<DownloadedTrack> {
        let audio_path = directory.join(self.format.filename());
        let audio = fs::metadata(&audio_path)?;
        if !audio.is_file() || self.bytes == 0 || audio.len() != self.bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "incomplete audio",
            ));
        }
        Ok(DownloadedTrack {
            track: self.track,
            audio_path,
            bytes: self.bytes,
        })
    }
}

#[derive(Default)]
struct Library {
    tracks: BTreeMap<String, DownloadedTrack>,
    listeners: Vec<mpsc::Sender<DownloadedTrack>>,
}

pub struct Downloads {
    root: PathBuf,
    library: Mutex<Library>,
}

impl Downloads {
    pub fn open(root: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        let mut library = Library::default();
        for child in fs::read_dir(&root)? {
            let directory = child?.path();
            if directory.extension().and_then(|ext| ext.to_str()) != Some("download") {
                continue;
            }
            let entry = File::open(directory.join("track.json"))
                .and_then(|file| Ok(serde_json::from_reader::<_, DownloadMetadata>(file)?))
                .and_then(|metadata| metadata.into_entry(&directory));
            if let Ok(entry) = entry {
                library.tracks.insert(entry.track.id.clone(), entry);
            }
        }
        Ok(Self {
            root,
            library: Mutex::new(library),
        })
    }

    /// Returns the current library and subscribes to new downloads in a single operation.
    pub fn subscribe(&self) -> (Vec<DownloadedTrack>, mpsc::Receiver<DownloadedTrack>) {
        let (sender, receiver) = mpsc::channel();
        let mut library = self.library.lock().unwrap();
        library.listeners.push(sender);
        (library.tracks.values().cloned().collect(), receiver)
    }

    pub fn audio_path(&self, track_id: &str) -> Option<PathBuf> {
        self.library
            .lock()
            .unwrap()
            .tracks
            .get(track_id)
            .map(|entry| entry.audio_path.clone())
            .filter(|path| path.is_file())
    }

    pub fn playback_source(&self, track_id: &str, online: bool) -> PlaybackSource {
        match self.audio_path(track_id) {
            Some(path) => PlaybackSource::Downloaded(path),
            None if online => PlaybackSource::Online,
            None => PlaybackSource::UnavailableOffline,
        }
    }

    /// Streams into staging and publishes only after the complete audio and metadata are saved.
    pub fn save(
        &self,
        track: Track,
        format: AudioFormat,
        audio: impl Read,
        expected_bytes: Option<u64>,
    ) -> io::Result<DownloadedTrack> {
        if track.id.trim().is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "track ID is empty",
            ));
        }
        if let Some(entry) = self.library.lock().unwrap().tracks.get(&track.id).cloned() {
            return Ok(entry);
        }
        self.stage(track, format, audio, expected_bytes, false)
            .map(|(entry, _)| entry)
    }

    /// Imports an audio document under a stable ID derived from the complete file contents.
    pub fn import(
        &self,
        mut metadata: Track,
        format: AudioFormat,
        audio: impl Read,
        expected_bytes: Option<u64>,
    ) -> io::Result<bool> {
        metadata.source = "local".into();
        metadata.path = None;
        self.stage(metadata, format, audio, expected_bytes, true)
            .map(|(_, imported)| imported)
    }

    fn stage(
        &self,
        mut track: Track,
        format: AudioFormat,
        mut audio: impl Read,
        expected_bytes: Option<u64>,
        importing: bool,
    ) -> io::Result<(DownloadedTrack, bool)> {
        let staging = tempfile::Builder::new()
            .prefix(".partial-")
            .tempdir_in(&self.root)?;
        let mut file = File::create(staging.path().join(format.filename()))?;
        let bytes = if importing {
            let mut hasher = Sha256::new();
            let bytes = io::copy(&mut HashingReader(&mut audio, &mut hasher), &mut file)?;
            track.id = format!("local::{:x}", hasher.finalize());
            bytes
        } else {
            io::copy(&mut audio, &mut file)?
        };
        if bytes == 0 || expected_bytes.is_some_and(|expected| expected != bytes) {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete audio",
            ));
        }
        file.sync_all()?;
        drop(file);

        let metadata = DownloadMetadata {
            track,
            format,
            bytes,
        };
        let metadata_file = File::create(staging.path().join("track.json"))?;
        serde_json::to_writer(&metadata_file, &metadata)?;
        metadata_file.sync_all()?;
        drop(metadata_file);

        let directory = self.root.join(format!(
            "{:x}.download",
            Sha256::digest(metadata.track.id.as_bytes())
        ));
        let mut library = self.library.lock().unwrap();
        if let Some(entry) = library.tracks.get(&metadata.track.id) {
            return Ok((entry.clone(), false));
        }
        fs::rename(staging.path(), &directory)?;
        let entry = metadata.into_entry(&directory)?;
        library.tracks.insert(entry.track.id.clone(), entry.clone());
        library
            .listeners
            .retain(|listener| listener.send(entry.clone()).is_ok());
        Ok((entry, true))
    }
}

struct HashingReader<'a, R>(&'a mut R, &'a mut Sha256);

impl<R: Read> Read for HashingReader<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.0.read(buffer)?;
        self.1.update(&buffer[..read]);
        Ok(read)
    }
}
