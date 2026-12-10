use serde::Deserialize;
use sora_mobile_core::{downloads::AudioFormat, queue::Track};
use std::{io, time::Duration};
use url::Url;

#[derive(Clone, Deserialize)]
pub struct Song {
    #[serde(flatten)]
    pub track: Track,
    pub stream_url: Url,
    pub download_url: Option<Url>,
    pub format: AudioFormat,
}

#[derive(Deserialize)]
struct Catalog {
    tracks: Vec<Song>,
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
    Ok(catalog
        .tracks
        .into_iter()
        .filter(|song| {
            !song.track.id.is_empty()
                && allowed_url(&song.stream_url)
                && song.download_url.as_ref().is_none_or(allowed_url)
        })
        .collect())
}
