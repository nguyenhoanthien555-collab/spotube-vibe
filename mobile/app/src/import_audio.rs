use sora_mobile_core::{
    downloads::{AudioFormat, Downloads},
    queue::Track,
};
use std::{
    fs::File,
    io,
    path::Path,
    sync::{Mutex, mpsc},
};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod ios;

pub enum Selection {
    File(SelectedAudio),
    Unreadable,
}

pub struct SelectedAudio {
    file: File,
    name: String,
    mime: String,
    title: String,
    artist: String,
    album: String,
    duration: u32,
    size: Option<u64>,
}

impl SelectedAudio {
    pub fn save(self, downloads: &Downloads) -> io::Result<bool> {
        let path = Path::new(&self.name);
        let format = path
            .extension()
            .and_then(|extension| extension.to_str())
            .and_then(AudioFormat::from_extension)
            .or_else(|| match self.mime.as_str() {
                "audio/aac" | "audio/x-aac" => Some(AudioFormat::Aac),
                "audio/flac" | "audio/x-flac" => Some(AudioFormat::Flac),
                "audio/mp4" | "audio/x-m4a" => Some(AudioFormat::M4a),
                "audio/mpeg" => Some(AudioFormat::Mp3),
                "audio/ogg" | "application/ogg" => Some(AudioFormat::Ogg),
                "audio/wav" | "audio/x-wav" => Some(AudioFormat::Wav),
                "audio/webm" => Some(AudioFormat::Webm),
                _ => None,
            })
            .filter(|format| {
                !cfg!(target_os = "ios") || !matches!(format, AudioFormat::Ogg | AudioFormat::Webm)
            })
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "unsupported audio format")
            })?;
        let fallback = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("Nhạc trên máy");
        let track = Track {
            id: String::new(),
            title: if self.title.trim().is_empty() {
                fallback.to_owned()
            } else {
                self.title
            },
            artist: self.artist,
            album: self.album,
            duration: self.duration,
            thumbnail: String::new(),
            source: String::new(),
            path: None,
            lyrics: None,
        };
        downloads.import(track, format, self.file, self.size)
    }
}

static PICKER: Mutex<Option<mpsc::Sender<Selection>>> = Mutex::new(None);

pub fn open(sender: mpsc::Sender<Selection>) -> io::Result<()> {
    *PICKER.lock().unwrap() = Some(sender);
    #[cfg(target_os = "android")]
    let result = android::open();
    #[cfg(target_os = "ios")]
    let result = ios::open();
    if result.is_err() {
        finish();
    }
    result
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn publish(item: Selection) {
    if let Some(sender) = PICKER.lock().unwrap().as_ref() {
        let _ = sender.send(item);
    }
}

fn finish() {
    PICKER.lock().unwrap().take();
}
