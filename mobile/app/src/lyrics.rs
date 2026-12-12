use crate::desktop::DesktopSource;
use serde::Deserialize;
use sora_mobile_core::{lyrics::Lyrics, queue::Track};
use std::time::Duration;
use url::Url;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrcLib {
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

pub fn lookup(source: Option<&DesktopSource>, track: &Track) -> Result<Lyrics, String> {
    if let Some(source) = source {
        return source.lyrics(track).map_err(|error| error.to_string());
    }
    get_lrclib(track).map_err(|error| error.to_string())
}

fn get_lrclib(track: &Track) -> Result<Lyrics, ureq::Error> {
    if track.title.trim().is_empty() || track.artist.trim().is_empty() {
        return Ok(Lyrics::default());
    }
    let mut url = Url::parse("https://lrclib.net/api/get").expect("static LRCLIB address");
    let mut params = url.query_pairs_mut();
    params
        .append_pair("track_name", &track.title)
        .append_pair("artist_name", &track.artist);
    if !track.album.is_empty() {
        params.append_pair("album_name", &track.album);
    }
    if (1..=3600).contains(&track.duration) {
        params.append_pair("duration", &track.duration.to_string());
    }
    drop(params);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(14)))
        .max_redirects(0)
        .build()
        .into();
    let mut response = match agent
        .get(url.as_str())
        .header(
            "User-Agent",
            concat!("Sora/", env!("CARGO_PKG_VERSION"), " (Spotube Vibe)"),
        )
        .call()
    {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(404)) => return Ok(Lyrics::default()),
        Err(error) => return Err(error),
    };
    let data: LrcLib = response
        .body_mut()
        .with_config()
        .limit(192 * 1024)
        .read_json()?;
    Ok(Lyrics::from_lrc(
        data.synced_lyrics.as_deref().unwrap_or(""),
        data.plain_lyrics.unwrap_or_default(),
        "LRCLIB".into(),
    ))
}
