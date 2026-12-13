use crate::desktop::{Collection, DesktopSource, LibraryContent, LibraryKind};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
use sora_mobile_core::queue::Track;
use std::{fs::File, io, path::Path, time::Duration};
use url::Url;

mod browser;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use browser::BrowserReturn;
pub use browser::{open_browser, take_browser_return};

#[derive(Clone, Deserialize, Serialize)]
pub struct GoogleSession {
    source: String,
    pub name: String,
    session: String,
}

impl GoogleSession {
    pub fn for_source(&self, source: &DesktopSource) -> bool {
        self.source == source.address()
    }

    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        match File::open(path) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(path: &Path, account: Option<&Self>) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        serde_json::to_writer(file.as_file_mut(), &account)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleFlow {
    pub flow: String,
    pub authorization_url: Url,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct ScopeStatus {
    #[serde(default)]
    available: bool,
    #[serde(default)]
    authenticated: bool,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct AccountName {
    name: String,
}

#[allow(dead_code)]
#[derive(Deserialize)]
struct ClaimResponse {
    session: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum GoogleLibrary {
    Playlists { items: Vec<Collection> },
    Tracks { title: String, tracks: Vec<Track> },
}

#[derive(Default)]
pub struct AccountStatus {
    pub available: bool,
    pub pc_authenticated: bool,
    pub account: Option<Result<String, ureq::Error>>,
}

pub struct GoogleClient(DesktopSource);

impl GoogleClient {
    pub fn new(source: DesktopSource) -> Self {
        Self(source)
    }

    #[allow(dead_code)]
    pub fn status(&self, account: Option<&GoogleSession>) -> AccountStatus {
        let agent = agent();
        let desktop = self.0.endpoint("api/auth/status");
        let google = self.0.endpoint("api/mobile/google/status");
        let pc_authenticated = agent
            .get(desktop.as_str())
            .call()
            .and_then(|r| read::<ScopeStatus>(r))
            .is_ok_and(|status| status.authenticated);
        let available = agent
            .get(google.as_str())
            .call()
            .and_then(|r| read::<ScopeStatus>(r))
            .is_ok_and(|status| status.available);
        let account = account.map(|account| {
            let url = self.0.endpoint("api/mobile/google/account");
            agent
                .get(url.as_str())
                .header("Authorization", format!("Bearer {}", account.session))
                .call()
                .and_then(|r| read::<AccountName>(r))
                .map(|account| account.name)
        });
        AccountStatus {
            available,
            pc_authenticated,
            account,
        }
    }

    #[allow(dead_code)]
    pub fn start(&self) -> Result<GoogleFlow, ureq::Error> {
        let url = self.0.endpoint("api/mobile/google/start");
        read(agent().post(url.as_str()).send_empty()?)
    }

    #[allow(dead_code)]
    pub fn claim(&self, flow: String, confirmation: String) -> Result<GoogleSession, ureq::Error> {
        let url = self.0.endpoint("api/mobile/google/claim");
        let result: ClaimResponse = read(agent().post(url.as_str()).send_json(json!({
            "flow": flow, "confirmation": confirmation,
        }))?)?;
        Ok(GoogleSession {
            source: self.0.address().into(),
            session: result.session,
            name: result.name,
        })
    }

    pub fn logout(&self, account: &GoogleSession) -> Result<(), ureq::Error> {
        let url = self.0.endpoint("api/mobile/google/logout");
        agent()
            .post(url.as_str())
            .header("Authorization", format!("Bearer {}", account.session))
            .send_empty()?;
        Ok(())
    }

    pub fn library(
        &self,
        account: &GoogleSession,
        kind: LibraryKind,
        id: Option<&str>,
    ) -> Result<LibraryContent, ureq::Error> {
        let path = match (kind, id) {
            (LibraryKind::Playlists, Some(_)) => "api/mobile/google/library/playlist",
            (LibraryKind::Playlists, None) => "api/mobile/google/library/playlists",
            (LibraryKind::Liked, _) => "api/mobile/google/library/liked",
            _ => unreachable!("Google library only supports playlists and liked music"),
        };
        let mut url = self.0.endpoint(path);
        if let Some(id) = id {
            url.query_pairs_mut().append_pair("playlist_id", id);
        }
        let data = read(
            agent()
                .get(url.as_str())
                .header("Authorization", format!("Bearer {}", account.session))
                .call()?,
        )?;
        Ok(match data {
            GoogleLibrary::Playlists { mut items } => {
                for item in &mut items {
                    item.id.insert_str(0, "google:");
                }
                items.extend(self.0.local_playlists().unwrap_or_default());
                LibraryContent::Collections(items, true)
            }
            GoogleLibrary::Tracks { title, tracks } => LibraryContent::Tracks {
                title,
                subtitle: "YouTube · Nhạc".into(),
                songs: tracks
                    .into_iter()
                    .filter_map(|track| self.0.song(track))
                    .collect(),
            },
        })
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(25)))
        .timeout_connect(Some(Duration::from_secs(5)))
        .max_redirects(0)
        .build()
        .into()
}

fn read<T: DeserializeOwned>(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<T, ureq::Error> {
    response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_json()
}

pub fn valid_login_url(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("accounts.google.com")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.path() == "/o/oauth2/v2/auth"
        && url.fragment().is_none()
}
