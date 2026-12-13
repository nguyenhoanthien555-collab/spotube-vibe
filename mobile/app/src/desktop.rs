use crate::catalog::{self, Song};
use serde::Deserialize;
use serde_json::json;
use sora_mobile_core::{lyrics::{Lyrics, TranslationMode}, queue::Track};
use std::{collections::HashSet, io, net::Ipv4Addr, time::Duration};
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopSource(Url);

#[derive(Deserialize)]
pub struct Rating {
    pub editable: bool,
    pub liked: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingChange {
    pub liked: bool,
    pub remote_synced: bool,
}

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
struct CollectionSearchResponse {
    items: Vec<CollectionItem>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct CollectionItem {
    kind: String,
    #[serde(flatten)]
    collection: Collection,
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

#[derive(Clone, Copy)]
pub enum LibraryKind {
    Playlists,
    Liked,
    Albums,
    Artists,
}

impl LibraryKind {
    pub fn from_ui(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Playlists),
            1 => Some(Self::Liked),
            2 => Some(Self::Albums),
            3 => Some(Self::Artists),
            _ => None,
        }
    }

    pub fn for_search(index: i32) -> Option<Self> {
        match index {
            1 => Some(Self::Albums),
            2 => Some(Self::Artists),
            3 => Some(Self::Playlists),
            _ => None,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Playlists => "Playlists",
            Self::Liked => "Liked Songs",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
        }
    }

    fn list_path(self) -> &'static str {
        match self {
            Self::Playlists => "api/library/playlists",
            Self::Liked => "api/library/liked",
            Self::Albums => "api/library/albums",
            Self::Artists => "api/library/artists",
        }
    }

    fn detail_path(self) -> Option<&'static str> {
        match self {
            Self::Playlists => Some("api/playlist/"),
            Self::Albums => Some("api/album/"),
            Self::Artists => Some("api/artist/"),
            Self::Liked => None,
        }
    }
}

#[derive(Clone, Deserialize)]
pub struct Collection {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default)]
    pub thumbnail: String,
}

#[derive(Deserialize)]
struct CollectionsResponse {
    #[serde(default)]
    items: Vec<Collection>,
    #[serde(default, rename = "localItems")]
    local_items: Vec<Collection>,
    authenticated: bool,
    error: Option<String>,
}

#[derive(Deserialize)]
struct CollectionResponse {
    title: String,
    #[serde(default)]
    subtitle: String,
    tracks: Vec<Track>,
    error: Option<String>,
}

#[derive(Deserialize)]
struct RadioResponse {
    tracks: Vec<Track>,
    error: Option<String>,
}

pub enum LibraryContent {
    Collections(Vec<Collection>, bool),
    Tracks {
        title: String,
        subtitle: String,
        songs: Vec<Song>,
    },
}

pub enum PlaylistChange {
    Create(String, String),
    Rename(String, String),
    Add(String, Track),
    Remove(String, String),
    Delete(String),
}

impl DesktopSource {
    pub fn parse(address: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let mut url = Url::parse(address.trim())?;
        let local_forward = url.scheme() == "http"
            && (url.host_str() == Some("127.0.0.1") || local_pairing(&url))
            && url.username().is_empty()
            && url.password().is_none();
        if !(catalog::allowed_url(&url) || local_forward)
            || url.query().is_some()
            || url.fragment().is_some()
            || url.cannot_be_a_base()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Nhập địa chỉ từ Sora PC hoặc địa chỉ HTTPS của máy chủ Sora",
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

    pub fn check(&self) -> Result<(), Box<dyn std::error::Error>> {
        #[derive(Deserialize)]
        struct AuthStatus {
            #[serde(rename = "authenticated")]
            _authenticated: bool,
        }
        let _: AuthStatus =
            self.get_with_timeout(self.endpoint("api/auth/status"), Duration::from_secs(6))?;
        Ok(())
    }

    pub(crate) fn endpoint(&self, path: &str) -> Url {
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
        let response: SearchResponse = self.get(self.search_url(query, "songs"))?;
        Ok(tracks(response.error, response.items)?
            .into_iter()
            .filter_map(|track| self.song(track))
            .collect())
    }

    pub fn search_collections(
        &self,
        query: &str,
        kind: LibraryKind,
    ) -> Result<Vec<Collection>, Box<dyn std::error::Error>> {
        let (filter, item_kind) = match kind {
            LibraryKind::Albums => ("albums", "album"),
            LibraryKind::Artists => ("artists", "artist"),
            LibraryKind::Playlists => ("playlists", "playlist"),
            LibraryKind::Liked => return Err(io::Error::other("Bộ lọc tìm kiếm không hợp lệ").into()),
        };
        let response: CollectionSearchResponse = self.get(self.search_url(query, filter))?;
        if let Some(error) = response.error.filter(|error| !error.is_empty()) {
            return Err(io::Error::other(error).into());
        }
        Ok(response
            .items
            .into_iter()
            .filter(|item| item.kind == item_kind && valid_collection_id(&item.collection.id))
            .map(|item| item.collection)
            .collect())
    }

    fn search_url(&self, query: &str, filter: &str) -> Url {
        let mut url = self.endpoint("api/search");
        url.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("filter", filter);
        url
    }

    pub fn search_radio(&self, seed: &Track) -> Result<Vec<Track>, Box<dyn std::error::Error>> {
        if !is_video_id(&seed.id) {
            return Ok(Vec::new());
        }
        let mut url = self.endpoint(&format!("api/radio/{}", seed.id));
        url.query_pairs_mut()
            .append_pair("mode", "hybrid")
            .append_pair("limit", "18")
            .append_pair("title", &seed.title)
            .append_pair("artist", &seed.artist);
        let response: RadioResponse = self.get(url)?;
        if let Some(error) = response.error.filter(|error| !error.is_empty()) {
            return Err(io::Error::other(error).into());
        }
        Ok(response
            .tracks
            .into_iter()
            .filter_map(|track| self.song(track).map(|song| song.track))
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

    pub fn library(
        &self,
        kind: LibraryKind,
        id: Option<&str>,
    ) -> Result<LibraryContent, Box<dyn std::error::Error>> {
        let url = match id {
            Some(id) => {
                let path = kind
                    .detail_path()
                    .filter(|_| valid_collection_id(id))
                    .ok_or_else(|| io::Error::other("Mục thư viện không hợp lệ"))?;
                let mut url = self.endpoint(path);
                url.path_segments_mut()
                    .expect("Sora URL path")
                    .pop_if_empty()
                    .push(id);
                url
            }
            None => self.endpoint(kind.list_path()),
        };
        if id.is_some() || matches!(kind, LibraryKind::Liked) {
            let response: CollectionResponse = self.get(url)?;
            if let Some(error) = response.error.filter(|error| !error.is_empty()) {
                return Err(io::Error::other(error).into());
            }
            return Ok(LibraryContent::Tracks {
                title: response.title,
                subtitle: response.subtitle,
                songs: response
                    .tracks
                    .into_iter()
                    .filter_map(|track| self.song(track))
                    .collect(),
            });
        }
        let response: CollectionsResponse = self.get(url)?;
        if response.items.is_empty()
            && let Some(error) = response.error.filter(|error| !error.is_empty())
        {
            return Err(io::Error::other(error).into());
        }
        Ok(LibraryContent::Collections(
            response
                .items
                .into_iter()
                .filter(|item| valid_collection_id(&item.id))
                .collect(),
            response.authenticated,
        ))
    }

    pub fn local_playlists(&self) -> Result<Vec<Collection>, Box<dyn std::error::Error>> {
        let response: CollectionsResponse = self.get(self.endpoint("api/library/playlists"))?;
        Ok(response
            .local_items
            .into_iter()
            .filter(|item| item.id.starts_with("localpl_") && valid_collection_id(&item.id))
            .collect())
    }

    pub fn playlist_editing(&self) -> bool {
        #[derive(Deserialize)]
        struct Access {
            editable: bool,
        }
        local_pairing(&self.0)
            && self
                .get_with_timeout::<Access>(self.endpoint("api/mobile/playlist-access"), Duration::from_secs(4))
                .is_ok_and(|access| access.editable)
    }

    pub fn change_playlist(&self, change: PlaylistChange) -> Result<(), ureq::Error> {
        let body = match change {
            PlaylistChange::Create(title, request_id) => json!({"action": "create", "title": title, "request_id": request_id}),
            PlaylistChange::Rename(id, title) => json!({"action": "rename", "playlist_id": id, "title": title}),
            PlaylistChange::Delete(id) => json!({"action": "delete", "playlist_id": id}),
            PlaylistChange::Remove(id, track_id) => json!({"action": "remove", "playlist_id": id, "track_id": track_id}),
            PlaylistChange::Add(id, track) => json!({
                "action": "add", "playlist_id": id, "track": {
                    "id": track.id, "title": track.title, "artist": track.artist,
                    "album": track.album, "duration": track.duration, "thumbnail": track.thumbnail,
                }
            }),
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(8)))
            .max_redirects(0)
            .build()
            .into();
        agent.post(self.endpoint("api/mobile/edit-playlist").as_str()).send_json(&body)?;
        Ok(())
    }

    pub fn can_add_to_playlist(track: &Track) -> bool {
        track.source == "sora-pc" && is_video_id(&track.id)
    }

    pub fn rating(&self, id: &str) -> Result<Rating, Box<dyn std::error::Error>> {
        let mut url = self.endpoint("api/mobile/rating");
        url.query_pairs_mut().append_pair("id", id);
        self.get_with_timeout(url, Duration::from_secs(5))
    }

    #[allow(dead_code)]
    pub fn change_rating(&self, id: &str, liked: bool) -> Result<RatingChange, ureq::Error> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(15)))
            .max_redirects(0)
            .build()
            .into();
        agent
            .post(self.endpoint("api/mobile/rating").as_str())
            .send_json(json!({"id": id, "liked": liked}))?
            .body_mut()
            .read_json()
    }

    pub fn lyrics(&self, track: &Track) -> Result<Lyrics, Box<dyn std::error::Error>> {
        let mut url = self.endpoint("api/lyrics");
        url.query_pairs_mut()
            .append_pair("track_id", &track.id)
            .append_pair("title", &track.title)
            .append_pair("artist", &track.artist)
            .append_pair("duration", &track.duration.to_string());
        self.get_with_timeout(url, Duration::from_secs(24))
    }

    pub fn translate_lyrics(&self, id: &str, mode: TranslationMode, lines: Vec<String>) -> Result<Vec<String>, ureq::Error> {
        #[derive(Deserialize)]
        struct Translation {
            ok: bool,
            items: Vec<String>,
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(45)))
            .max_redirects(0)
            .build()
            .into();
        let response: Translation = agent
            .post(self.endpoint("api/lyrics/translate").as_str())
            .send_json(json!({"trackId": id, "mode": mode, "lines": lines}))?
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_json()?;
        Ok(if response.ok { response.items } else { Vec::new() })
    }

    fn get<T: serde::de::DeserializeOwned>(
        &self,
        url: Url,
    ) -> Result<T, Box<dyn std::error::Error>> {
        self.get_with_timeout(url, Duration::from_secs(12))
    }

    fn get_with_timeout<T: serde::de::DeserializeOwned>(
        &self,
        url: Url,
        timeout: Duration,
    ) -> Result<T, Box<dyn std::error::Error>> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(timeout))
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

fn local_pairing(url: &Url) -> bool {
    let is_private = url
        .host_str()
        .and_then(|value| value.parse::<Ipv4Addr>().ok())
        .is_some_and(|address| address.is_private());
    let token = url.path().trim_end_matches('/').strip_prefix("/m/");
    is_private
        && url.port().is_some()
        && token.is_some_and(|token| {
            token.len() == 40 && token.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

fn valid_collection_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 160
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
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
    fn accepts_cleartext_pairing_only_with_a_local_ipv4_and_pairing_path() {
        let token = "a".repeat(40);
        let source = DesktopSource::parse(&format!("http://192.168.1.6:32001/m/{token}/")).unwrap();
        assert_eq!(
            source.stream_url("abcdefghijk").unwrap().path(),
            format!("/m/{token}/api/stream/abcdefghijk")
        );
        assert!(DesktopSource::parse(&format!("http://8.8.8.8:32001/m/{token}/")).is_err());
        assert!(DesktopSource::parse("http://192.168.1.6:32001/").is_err());
        assert!(DesktopSource::parse("http://192.168.1.6:32001/m/short/").is_err());
    }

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
