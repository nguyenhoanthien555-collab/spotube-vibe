use serde::Deserialize;
use sora_mobile_core::{downloads::AudioFormat, queue::Track};
use std::{
    io::{self, Cursor},
    sync::LazyLock,
    time::Duration,
};
use url::Url;

#[derive(Clone, Deserialize)]
pub struct Song {
    #[serde(flatten)]
    pub track: Track,
    pub stream_url: Url,
    pub download_url: Option<Url>,
    pub format: Option<AudioFormat>,
}

#[derive(Deserialize)]
struct Catalog {
    tracks: Vec<Song>,
}

impl Catalog {
    fn into_tracks(self) -> Vec<Song> {
        self.tracks
            .into_iter()
            .filter(|song| {
                !song.track.id.is_empty()
                    && allowed_url(&song.stream_url)
                    && song.download_url.as_ref().is_none_or(allowed_url)
            })
            .collect()
    }
}

pub fn builtin() -> &'static [Song] {
    static TRACKS: LazyLock<Vec<Song>> = LazyLock::new(|| {
        serde_json::from_str::<Catalog>(include_str!("../music/default-catalog.json"))
            .expect("valid built-in Sora catalog")
            .into_tracks()
    });
    &TRACKS
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_body(Some(Duration::from_secs(90)))
        .max_redirects(0)
        .build()
        .into()
}

pub fn allowed_url(url: &Url) -> bool {
    if !url.username().is_empty() || url.password().is_some() || url.host().is_none() {
        return false;
    }
    url.scheme() == "https"
        || (cfg!(debug_assertions) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1"))
}

pub fn get(address: &str) -> Result<Vec<Song>, Box<dyn std::error::Error>> {
    let url = Url::parse(address.trim())?;
    if !allowed_url(&url) {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "Nguồn nhạc cần dùng HTTPS").into(),
        );
    }
    let catalog: Catalog = agent().get(url.as_str()).call()?.body_mut().read_json()?;
    Ok(catalog.into_tracks())
}

#[allow(dead_code)]
pub fn cover(address: &str) -> Option<image::RgbaImage> {
    let url = Url::parse(address).ok()?;
    if !allowed_url(&url) {
        return None;
    }
    let mut response = agent().get(url.as_str()).call().ok()?;
    if response.status() != 200 {
        return None;
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_to_vec()
        .ok()?;
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(24 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    Some(image.thumbnail(512, 512).into_rgba8())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn builtin_offers_distinct_tracks_with_https_playback_and_downloads() {
        let tracks = builtin();
        assert!(!tracks.is_empty());
        let mut ids = HashSet::new();
        for song in tracks {
            assert!(ids.insert(&song.track.id));
            assert_eq!(song.stream_url.scheme(), "https");
            assert_eq!(song.download_url.as_ref(), Some(&song.stream_url));
        }
    }
}
