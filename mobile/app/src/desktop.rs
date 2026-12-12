use crate::catalog::{self, Song};
use serde::Deserialize;
use sora_mobile_core::queue::Track;
use std::{collections::HashSet, io, time::Duration};
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopSource(Url);

#[derive(Deserialize)]
struct TrackItem {
    kind: String,
    #[serde(flatten)]
    track: Track,
}

#[derive(Deserialize)]
struct SearchResponse {
    items: Vec<TrackItem>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct HomeResponse {
    sections: Vec<HomeSection>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct HomeSection {
    items: Vec<TrackItem>,
}

impl DesktopSource {
    pub fn parse(address: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let mut url = Url::parse(address.trim())?;
        let local_forward = url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.username().is_empty()
            && url.password().is_none();
        if !(catalog::allowed_url(&url) || local_forward)
            || url.query().is_some()
            || url.fragment().is_some()
            || url.cannot_be_a_base()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Nhập địa chỉ HTTPS của máy chủ Sora",
            )
            .into());
        }
        if !url.path().ends_with('/') {
            url.set_path(&format!("{}/", url.path()));
        }
        Ok(Self(url))
    }

    pub fn address(&self) -> &str {
        self.0.as_str()
    }

    fn endpoint(&self, path: &str) -> Url {
        self.0.join(path).expect("relative Sora endpoint")
    }

    pub fn stream_url(&self, id: &str) -> Option<Url> {
        is_video_id(id).then(|| {
            let mut url = self.endpoint(&format!("api/stream/{id}"));
            if cfg!(target_os = "ios") {
                url.query_pairs_mut().append_pair("format", "m4a");
            }
            url
        })
    }

    pub fn song(&self, mut track: Track) -> Option<Song> {
        let stream_url = self.stream_url(&track.id)?;
        track.source = "sora-pc".into();
        Some(Song {
            track,
            download_url: Some(stream_url.clone()),
            stream_url,
            format: None,
        })
    }

    pub fn search(&self, query: &str) -> Result<Vec<Song>, Box<dyn std::error::Error>> {
        let mut url = self.endpoint("api/search");
        url.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("filter", "songs");
        let response: SearchResponse = self.get(url)?;
        Ok(tracks(response.error, response.items)?
            .into_iter()
            .filter_map(|track| self.song(track))
            .collect())
    }

    pub fn home(&self) -> Result<Vec<Song>, Box<dyn std::error::Error>> {
        let response: HomeResponse = self.get(self.endpoint("api/home"))?;
        let items = response
            .sections
            .into_iter()
            .flat_map(|section| section.items);
        Ok(tracks(response.error, items)?
            .into_iter()
            .filter_map(|track| self.song(track))
            .collect())
    }

    fn get<T: serde::de::DeserializeOwned>(
        &self,
        url: Url,
    ) -> Result<T, Box<dyn std::error::Error>> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(12)))
            .max_redirects(0)
            .build()
            .into();
        let response = agent
            .get(url.as_str())
            .header("Accept", "application/json")
            .call()?
            .body_mut()
            .with_config()
            .limit(2 * 1024 * 1024)
            .read_to_vec()?;
        Ok(serde_json::from_slice(&response)?)
    }
}

fn is_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn tracks(
    error: Option<String>,
    items: impl IntoIterator<Item = TrackItem>,
) -> io::Result<Vec<Track>> {
    if let Some(error) = error.filter(|error| !error.is_empty()) {
        return Err(io::Error::other(error));
    }
    let mut seen = HashSet::new();
    Ok(items
        .into_iter()
        .filter(|item| {
            item.kind == "track"
                && is_video_id(&item.track.id)
                && !item.track.title.trim().is_empty()
        })
        .filter_map(|item| seen.insert(item.track.id.clone()).then_some(item.track))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interprets_the_pc_search_schema_without_treating_collections_as_tracks() {
        let response: SearchResponse = serde_json::from_str(
            r#"{
          "items": [
            {"kind":"track","id":"Ei8UnOPJX7w","title":"Hello","artist":"Adele"},
            {"kind":"album","id":"abcdefghijk","title":"25"},
            {"kind":"track","id":"../../state","title":"Invalid"},
            {"kind":"track","id":"Ei8UnOPJX7w","title":"Duplicate"}
          ]
        }"#,
        )
        .unwrap();
        let tracks = tracks(response.error, response.items).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].title, "Hello");
        assert_eq!(tracks[0].artist, "Adele");
        let source = DesktopSource::parse("https://music.example/").unwrap();
        assert_eq!(
            source.song(tracks[0].clone()).unwrap().track.source,
            "sora-pc"
        );
    }

    #[test]
    fn keeps_endpoints_inside_the_configured_path_and_validates_track_ids() {
        let source = DesktopSource::parse("https://music.example/sora").unwrap();
        assert_eq!(source.address(), "https://music.example/sora/");
        assert_eq!(
            source.stream_url("Ei8UnOPJX7w").unwrap().path(),
            "/sora/api/stream/Ei8UnOPJX7w"
        );
        assert!(source.stream_url("../anything").is_none());
        assert!(DesktopSource::parse("https://example.org/?other=1").is_err());
        assert!(DesktopSource::parse("https://name:secret@example.org/").is_err());
    }
}
