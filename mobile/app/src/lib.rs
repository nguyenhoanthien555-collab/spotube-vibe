mod catalog;
mod desktop;
mod google_account;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod import_audio;
mod lyrics;
mod player;
mod stats;
mod youtube;

use catalog::Song;
use desktop::{Collection, DesktopSource, LibraryContent, LibraryKind, PlaylistChange, Rating, RatingChange};
#[cfg(any(target_os = "android", target_os = "ios"))]
use google_account::BrowserReturn;
use google_account::{AccountStatus, GoogleClient, GoogleFlow, GoogleSession};
use player::{Command, Media, Update};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use sora_mobile_core::{
    downloads::{AudioFormat, DownloadedTrack, Downloads, PlaybackSource},
    listening::Summary as ListeningSummary,
    lyrics::Lyrics,
    queue::{Next, Previous, Queue, QueueWriter, Repeat, Track},
    settings::Settings,
    sleep::SleepDeadline,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use youtube::SearchScope;

slint::include_modules!();

#[derive(Default)]
struct State {
    catalog: Vec<Song>,
    desktop: Option<DesktopSource>,
    google: Option<GoogleSession>,
    google_path: PathBuf,
    google_flow: Option<String>,
    google_generation: u64,
    pending_external: Option<Track>,
    playlist_track: Option<Track>,
    playlist_create: Option<(String, String)>,
    desktop_home: Vec<Song>,
    visible: Vec<Song>,
    search_collections: Vec<Collection>,
    library_songs: Vec<Song>,
    library_collections: Vec<Collection>,
    library_kind: Option<LibraryKind>,
    library_id: Option<String>,
    library_generation: u64,
    home_rows: Rc<VecModel<SongRow>>,
    search_rows: Rc<VecModel<SongRow>>,
    download_rows: Rc<VecModel<SongRow>>,
    local_rows: Rc<VecModel<SongRow>>,
    recent_rows: Rc<VecModel<SongRow>>,
    queue_rows: Rc<VecModel<SongRow>>,
    library_rows: Rc<VecModel<SongRow>>,
    collection_rows: Rc<VecModel<SongRow>>,
    downloaded: Vec<DownloadedTrack>,
    saved_ids: HashSet<String>,
    downloading: HashSet<String>,
    queue: Queue,
    queue_writer: Option<QueueWriter>,
    recorder: Option<stats::Recorder>,
    listening_tracks: Vec<Track>,
    settings: Settings,
    settings_path: PathBuf,
    loaded: bool,
    opening: bool,
    streaming: bool,
    playback_generation: u64,
    sleep_deadline: Option<SleepDeadline>,
    sleep_at_end: bool,
    sleep_request: u64,
    rating_probe: Option<(u64, u64)>,
    rating_change: Option<(u64, String)>,
    rating_editable: bool,
    search_radio_generation: Option<u64>,
    cover_for: String,
    covers: HashMap<String, slint::Image>,
    cover_order: VecDeque<String>,
    cover_requests: HashSet<String>,
    cover_generation: u64,
    catalog_generation: u64,
    desktop_generation: u64,
    search_generation: Arc<AtomicU64>,
    lyrics_attempt: Option<(u64, String)>,
}

impl State {
    fn saved_tracks(&self, local: bool) -> impl Iterator<Item = &DownloadedTrack> {
        self.downloaded.iter().filter(move |entry| (entry.track.source == "local") == local)
    }

    fn google_account(&self) -> Option<&GoogleSession> {
        let source = self.desktop.as_ref()?;
        self.google
            .as_ref()
            .filter(|account| account.for_source(source))
    }

    fn home(&self) -> &[Song] {
        if self.desktop_home.is_empty() {
            &self.catalog
        } else {
            &self.desktop_home
        }
    }

    fn song(&self, id: &str) -> Option<Song> {
        self.desktop_home
            .iter()
            .chain(&self.visible)
            .chain(&self.library_songs)
            .chain(&self.catalog)
            .chain(catalog::builtin())
            .find(|song| {
                song.track.id == id
                    && song.stream_url.scheme() != "file"
                    && !youtube::is_external(&song.track)
            })
            .cloned()
            .or_else(|| {
                let track = self
                    .queue
                    .tracks()
                    .iter()
                    .chain(self.queue.recent())
                    .find(|track| track.id == id && track.source == "sora-pc")?;
                self.desktop.as_ref()?.song(track.clone())
            })
    }

    fn can_replay(&self, track: &Track) -> bool {
        self.saved_ids.contains(&track.id)
            || (!self.settings.offline && self.song(&track.id).is_some())
    }

    fn tracks_on_page(&self, page: i32) -> &[Song] {
        match page {
            0 => self.home(),
            7 | 8 => &self.library_songs,
            _ => &self.visible,
        }
    }

    fn download_action(&self, id: &str, has_url: bool) -> (&'static str, bool) {
        if self.saved_ids.contains(id) {
            ("Đã tải", false)
        } else if self.downloading.contains(id) {
            ("Đang tải", false)
        } else if has_url && !self.settings.offline {
            ("Tải", true)
        } else {
            ("", false)
        }
    }

    fn queue_download(&mut self, song: Song, sender: &mpsc::Sender<Song>) -> bool {
        let id = song.track.id.clone();
        if !self.download_action(&id, song.download_url.is_some()).1 || sender.send(song).is_err() {
            return false;
        }
        self.downloading.insert(id);
        true
    }

    fn can_play(&self, track: &Track, downloads: &Downloads) -> bool {
        !self.settings.offline || downloads.audio_path(&track.id).is_some()
    }

    fn next_track(&mut self, downloads: &Downloads, manual: bool) -> Option<usize> {
        let next = self
            .queue
            .next_available(manual, fastrand::usize(..), |track| {
                self.can_play(track, downloads)
            });
        match next {
            Next::Play(index) => Some(index),
            Next::Stop => None,
            Next::ExtendRadio => {
                let current = self.queue.current()?;
                let track = self
                    .home()
                    .iter()
                    .map(|song| &song.track)
                    .filter(|candidate| self.can_play(candidate, downloads))
                    .filter(|candidate| {
                        !self
                            .queue
                            .tracks()
                            .iter()
                            .any(|queued| queued.id == candidate.id)
                    })
                    .min_by_key(|candidate| candidate.artist != current.artist)?
                    .clone();
                let index = self.queue.tracks().len();
                self.queue.enqueue(track, false);
                Some(index)
            }
        }
    }
}

enum Event {
    Catalog(u64, String, Result<Vec<Song>, String>),
    DesktopConnection(u64, Result<Option<DesktopSource>, String>),
    DesktopCatalog(u64, Result<Vec<Song>, String>),
    PlaylistAccess(u64, bool),
    PlaylistChoices(u64, Result<Vec<Collection>, String>),
    PlaylistChanged(u64, u64, i32, Result<(), ureq::Error>),
    Rating(u64, u64, Option<Rating>),
    RatingChanged(u64, String, Result<RatingChange, ureq::Error>),
    Search(u64, Result<SearchResults, String>),
    SearchRadio(u64, Vec<Track>),
    Library(u64, Result<LibraryContent, String>),
    Google(u64, AccountUpdate),
    Lyrics(u64, String, Result<Lyrics, String>),
    DownloadFinished(String, Result<(), String>),
    QueueWriteFailed(String),
    Listening(stats::Update),
    #[cfg(any(target_os = "android", target_os = "ios"))]
    ImportFinished { saved: usize, existing: usize, unreadable: usize },
    Cover(u64, String, Option<image::RgbaImage>),
}

enum SearchResults {
    Songs(Vec<Song>),
    Collections(Vec<Collection>),
}

enum AccountUpdate {
    Status(AccountStatus),
    Start(Result<GoogleFlow, ureq::Error>),
    Claim(Result<GoogleSession, ureq::Error>),
    Logout(Result<(), ureq::Error>),
}

fn refresh_account(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    if state.settings.offline || state.google_flow.is_some() {
        return;
    }
    let Some(source) = state.desktop.clone() else {
        return;
    };
    state.google_generation += 1;
    let generation = state.google_generation;
    let account = state.google_account().cloned();
    let sender = sender.clone();
    ui.set_account_busy(true);
    std::thread::spawn(move || {
        let status = GoogleClient::new(source).status(account.as_ref());
        let _ = sender.send(Event::Google(generation, AccountUpdate::Status(status)));
    });
}

fn store_google_account(ui: &SoraWindow, state: &mut State, account: Option<GoogleSession>) {
    if GoogleSession::save(&state.google_path, account.as_ref()).is_err() {
        ui.set_account_notice("Không lưu được phiên Google trên thiết bị.".into());
    }
    state.google = account;
    ui.set_google_name(
        state
            .google_account()
            .map_or("", |account| &account.name)
            .into(),
    );
}

fn row(track: &Track, download_label: &str, can_download: bool) -> SongRow {
    SongRow {
        id: track.id.as_str().into(),
        title: track.title.as_str().into(),
        artist: track.artist.as_str().into(),
        download_label: download_label.into(),
        can_download,
        needs_source: youtube::is_external(track) && download_label != "Đã tải",
        ..SongRow::default()
    }
}

fn update_rows(model: &VecModel<SongRow>, rows: Vec<SongRow>) {
    let previous_count = model.row_count();
    if previous_count > rows.len() || model.iter().zip(&rows).any(|(old, new)| old.id != new.id) {
        model.set_vec(rows);
        return;
    }
    for (index, row) in rows.into_iter().enumerate() {
        if index >= previous_count {
            model.push(row);
        } else if model.row_data(index).as_ref() != Some(&row) {
            model.set_row_data(index, row);
        }
    }
}

fn track_row(state: &State, track: &Track, label: &str, available: bool) -> SongRow {
    let mut row = row(track, label, available);
    if let Some(artwork) = state.covers.get(&track.thumbnail) {
        row.artwork = artwork.clone();
        row.has_art = true;
    }
    row
}

fn render_downloads(ui: &SoraWindow, state: &mut State) {
    state
        .downloaded
        .sort_by(|left, right| left.track.title.cmp(&right.track.title));
    let bytes: u64 = state
        .downloaded
        .iter()
        .map(|entry| entry.bytes)
        .sum();
    ui.set_saved_storage(
        format!(
            "Nhạc trên thiết bị · {} bài · {:.1} MB",
            state.downloaded.len(),
            bytes as f64 / 1_000_000.0
        )
        .into(),
    );
    update_download_rows(state);
}

fn update_download_rows(state: &State) {
    for (local, model) in [(false, &state.download_rows), (true, &state.local_rows)] {
        update_rows(
            model,
            state.saved_tracks(local)
                .map(|entry| track_row(state, &entry.track, "", false))
                .collect(),
        );
    }
}

fn update_recent_rows(state: &State) {
    update_rows(
        &state.recent_rows,
        state
            .queue
            .recent()
            .iter()
            .map(|track| track_row(state, track, "", false))
            .collect(),
    );
}

fn save_settings(ui: &SoraWindow, state: &State) {
    if let Err(error) = state.settings.save(&state.settings_path) {
        ui.set_status(format!("Không lưu được cài đặt: {error}").into());
    }
}

fn filter_catalog(state: &mut State, query: &str) {
    let query = query.trim().to_lowercase();
    let matches = |track: &Track| {
        query.is_empty()
            || track.title.to_lowercase().contains(&query)
            || track.artist.to_lowercase().contains(&query)
    };
    let mut seen = HashSet::new();
    let mut songs = Vec::new();
    for entry in state
        .downloaded
        .iter()
        .filter(|entry| matches(&entry.track))
    {
        if let Ok(url) = url::Url::from_file_path(&entry.audio_path) {
            if seen.insert(entry.track.id.as_str()) {
                songs.push(Song {
                    track: entry.track.clone(),
                    stream_url: url,
                    download_url: None,
                    format: None,
                });
            }
        }
    }
    if !state.settings.offline {
        songs.extend(
            state
                .catalog
                .iter()
                .filter(|song| matches(&song.track) && seen.insert(song.track.id.as_str()))
                .cloned(),
        );
    }
    state.visible = songs;
    update_catalog_rows(state, &state.visible, &state.search_rows);
}

fn request_covers(
    state: &mut State,
    sender: &mpsc::Sender<Event>,
    urls: impl IntoIterator<Item = String>,
) {
    if state.settings.offline {
        return;
    }
    let urls = urls
        .into_iter()
        .filter(|url| {
            !url.is_empty()
                && !state.covers.contains_key(url)
                && state.cover_requests.insert(url.clone())
        })
        .collect::<Vec<_>>();
    if urls.is_empty() {
        return;
    }
    let sender = sender.clone();
    let generation = state.cover_generation;
    std::thread::spawn(move || {
        for url in urls {
            let artwork = catalog::cover(&url);
            if sender.send(Event::Cover(generation, url, artwork)).is_err() {
                break;
            }
        }
    });
}

fn search_catalog(
    source: Option<&DesktopSource>,
    query: &str,
    scope: SearchScope,
    cancelled: &(impl Fn() -> bool + Sync),
    preview: impl FnOnce(Vec<Song>),
) -> Result<Vec<Song>, String> {
    if let Some(source) =
        source.filter(|_| scope == SearchScope::Music && !youtube::is_watch_link(query))
    {
        if let Ok(songs) = source.search(query) {
            if !songs.is_empty() {
                return Ok(songs);
            }
        }
    }
    let from_source = |songs: Vec<Song>| match source {
        Some(source) => songs
            .into_iter()
            .filter_map(|song| source.song(song.track))
            .collect(),
        None => songs,
    };
    youtube::search(query, scope, cancelled, |songs| preview(from_source(songs)))
        .map(from_source)
        .map_err(|error| error.to_string())
}

fn request_search_radio(state: &mut State, sender: &mpsc::Sender<Event>) {
    let (Some(source), Some(seed)) = (state.desktop.clone(), state.queue.current().cloned()) else {
        return;
    };
    let generation = state.playback_generation;
    state.search_radio_generation = Some(generation);
    let sender = sender.clone();
    std::thread::spawn(move || {
        let tracks = source.search_radio(&seed).unwrap_or_default();
        let _ = sender.send(Event::SearchRadio(generation, tracks));
    });
}

fn update_catalog_rows(state: &State, songs: &[Song], model: &VecModel<SongRow>) {
    update_rows(
        model,
        songs
            .iter()
            .map(|song| {
                let (label, available) =
                    state.download_action(&song.track.id, song.download_url.is_some());
                track_row(state, &song.track, label, available)
            })
            .collect(),
    );
}

fn refresh_catalog(ui: &SoraWindow, state: &State) {
    update_catalog_rows(state, state.home(), &state.home_rows);
    if state.search_collections.is_empty() {
        update_catalog_rows(state, &state.visible, &state.search_rows);
    } else {
        render_collections(state, &state.search_collections, &state.search_rows);
    }
    update_catalog_rows(state, &state.library_songs, &state.library_rows);
    render_current_download(ui, state);
    let available = state
        .library_songs
        .iter()
        .filter(|song| state.download_action(&song.track.id, song.download_url.is_some()).1)
        .count();
    ui.set_library_download_count(available as i32);
}

fn render_collections(state: &State, collections: &[Collection], model: &VecModel<SongRow>) {
    let rows = collections
        .iter()
        .map(|entry| {
            let artwork = state.covers.get(&entry.thumbnail);
            SongRow {
                id: entry.id.as_str().into(),
                title: entry.title.as_str().into(),
                artist: entry.subtitle.as_str().into(),
                artwork: artwork.cloned().unwrap_or_default(),
                has_art: artwork.is_some(),
                ..SongRow::default()
            }
        })
        .collect();
    update_rows(model, rows);
}

fn fetch_library(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    let id = state.library_id.clone();
    ui.set_library_playlists(matches!(state.library_kind, Some(LibraryKind::Playlists)));
    ui.set_playlist_local(id.as_ref().is_some_and(|id| id.starts_with("localpl_")));
    state.library_generation += 1;
    let generation = state.library_generation;
    state.library_songs.clear();
    ui.set_library_download_count(0);
    ui.set_library_subtitle("".into());
    ui.set_library_loading(false);
    if id.is_none() {
        state.library_collections.clear();
        render_collections(state, &state.library_collections, &state.collection_rows);
    }
    state.library_rows.set_vec(Vec::new());
    if state.settings.offline {
        ui.set_library_status("Tắt Offline để mở thư viện Sora PC".into());
        return;
    }
    let (Some(kind), Some(source)) = (state.library_kind, state.desktop.clone()) else {
        ui.set_library_status("Kết nối Sora PC để mở thư viện".into());
        return;
    };
    ui.set_library_status("Đang tải thư viện…".into());
    ui.set_library_loading(true);
    let sender = sender.clone();
    let google = state.google_account().cloned();
    std::thread::spawn(move || {
        let google_id = id
            .as_deref()
            .and_then(|value| value.strip_prefix("google:"));
        let result = match (google, kind, id.is_none(), google_id) {
            (Some(account), LibraryKind::Playlists, true, _)
            | (Some(account), LibraryKind::Liked, _, _)
            | (Some(account), LibraryKind::Playlists, false, Some(_)) => GoogleClient::new(source)
                .library(&account, kind, google_id)
                .map_err(|error| error.to_string()),
            _ => source
                .library(kind, id.as_deref())
                .map_err(|error| error.to_string()),
        };
        let _ = sender.send(Event::Library(generation, result));
    });
}

fn render_queue(ui: &SoraWindow, state: &State) {
    let queue = &state.queue;
    ui.set_queue_current(queue.current_index().map_or(-1, |index| index as i32));
    ui.set_shuffle(queue.shuffle());
    ui.set_endless(queue.endless_playback());
    ui.set_repeat(match queue.repeat() {
        Repeat::Off => 0,
        Repeat::All => 1,
        Repeat::One => 2,
    });
    update_rows(
        &state.queue_rows,
        queue
            .tracks()
            .iter()
            .map(|track| row(track, "", false))
            .collect(),
    );
}

fn save_queue(ui: &SoraWindow, state: &State) {
    render_queue(ui, state);
    persist_queue(ui, state);
}

fn persist_queue(ui: &SoraWindow, state: &State) {
    if !state.queue_writer.as_ref().is_some_and(|writer| writer.enqueue(&state.queue)) {
        ui.set_status("Không lưu được hàng đợi".into());
    }
}

fn listening_duration(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0..=59 => format!("{seconds} giây"),
        60..=3599 => format!("{} phút", seconds / 60),
        _ => format!("{} giờ {} phút", seconds / 3600, seconds / 60 % 60),
    }
}

fn render_listening(ui: &SoraWindow, state: &mut State, summary: ListeningSummary) {
    ui.set_listening_notice(if summary.plays == 0 {
        "Chưa có lượt nghe trong khoảng thời gian này.".into()
    } else {
        "".into()
    });
    ui.set_has_listening_history(summary.plays > 0);
    let row = |label: &str, value: String| ListeningRow { label: label.into(), value: value.into() };
    let peak = summary.peak_hour.map_or_else(|| "—".to_owned(), |hour| {
        format!("{hour:02}:00 – {:02}:00", (hour + 1) % 24)
    });
    let totals = vec![
        row("Thời gian nghe", listening_duration(summary.milliseconds)),
        row("Lượt phát", summary.plays.to_string()),
        row("Bài đã nghe", summary.tracks.to_string()),
        row("Nghệ sĩ", summary.artists.to_string()),
        row("Chuỗi ngày", format!("{} ngày", summary.streak)),
        row("Giờ nghe nhiều nhất", peak),
    ];
    let max = summary.daily.iter().map(|(_, ms)| *ms).max().unwrap_or(0).max(1);
    let days = summary.daily.into_iter().map(|(label, ms)| ListeningDay {
        label: label.into(),
        value: listening_duration(ms).into(),
        progress: ms as f32 / max as f32,
    }).collect::<Vec<_>>();
    let mut tracks = Vec::new();
    state.listening_tracks.clear();
    for (track, plays) in summary.top_tracks {
        tracks.push(row(&track.title, format!("{plays} lượt")));
        state.listening_tracks.push(track);
    }
    let artists = summary.top_artists.into_iter().map(|(artist, ms)| row(&artist, listening_duration(ms))).collect::<Vec<_>>();
    ui.set_listening_totals(ModelRc::new(VecModel::from(totals)));
    ui.set_listening_days(ModelRc::new(VecModel::from(days)));
    ui.set_listening_tracks(ModelRc::new(VecModel::from(tracks)));
    ui.set_listening_artists(ModelRc::new(VecModel::from(artists)));
}

fn render_sleep_timer(ui: &SoraWindow, state: &State) {
    let status = if let Some(deadline) = state.sleep_deadline {
        let remaining = deadline.remaining(Instant::now());
        let seconds = remaining.as_secs() + u64::from(remaining.subsec_nanos() != 0);
        format!("Còn {}:{:02}", seconds / 60, seconds % 60)
    } else if state.sleep_at_end {
        "Dừng khi hết bài".to_owned()
    } else {
        String::new()
    };
    if ui.get_sleep_status().as_str() != status {
        ui.set_sleep_status(status.into());
    }
}

fn render_track(ui: &SoraWindow, state: &State) {
    let track = state.queue.current();
    let id = track.map_or("", |track| &track.id);
    if ui.get_playing_id().as_str() != id {
        ui.set_lyrics_status("".into());
        ui.set_lyrics_retry(false);
        ui.set_playing_liked(false);
    }
    ui.set_playing_id(id.into());
    ui.set_playing_title(track.map_or("", |track| &track.title).into());
    ui.set_playing_artist(track.map_or("", |track| &track.artist).into());
    ui.set_playing_playlist_eligible(track.is_some_and(DesktopSource::can_add_to_playlist));
    render_lyrics(ui, track.and_then(|track| track.lyrics.as_ref()));
    render_current_download(ui, state);
}

fn request_rating(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    if ui.get_page() != 5 || state.rating_change.is_some() {
        return;
    }
    let track = state.queue.current().filter(|track| DesktopSource::can_add_to_playlist(track));
    let (Some(source), Some(track)) = (state.desktop.as_ref(), track) else {
        state.rating_editable = false;
        ui.set_rating_busy(false);
        return;
    };
    if state.settings.offline || state.google_account().is_some() {
        state.rating_probe = None;
        state.rating_editable = false;
        ui.set_rating_busy(false);
        ui.set_playing_liked(false);
        return;
    }
    let key = (state.desktop_generation, state.playback_generation);
    if state.rating_probe == Some(key) {
        return;
    }
    state.rating_probe = Some(key);
    state.rating_editable = false;
    ui.set_rating_busy(true);
    let (source, id, sender) = (source.clone(), track.id.clone(), sender.clone());
    std::thread::spawn(move || {
        let rating = source.rating(&id).ok();
        let _ = sender.send(Event::Rating(key.0, key.1, rating));
    });
}

fn render_lyrics(ui: &SoraWindow, lyrics: Option<&Lyrics>) {
    let rows = lyrics.map_or_else(Vec::new, |lyrics| {
        lyrics
            .synced
            .iter()
            .map(|line| slint::SharedString::from(line.text.as_str()))
            .collect()
    });
    let plain = lyrics.map_or_else(String::new, |lyrics| {
        if lyrics.plain.is_empty() {
            lyrics
                .synced
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            lyrics.plain.clone()
        }
    });
    ui.set_plain_lyrics(plain.into());
    ui.set_lyric_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_active_lyric(
        lyrics
            .and_then(|lyrics| lyrics.active_line(f64::from(ui.get_elapsed()) / 1000.0))
            .map_or(-1, |index| index as i32),
    );
}

fn request_lyrics(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    let Some(track) = state.queue.current() else {
        return;
    };
    if ui.get_page() != 5
        || state.settings.offline
        || track
            .lyrics
            .as_ref()
            .is_some_and(|lyrics| !lyrics.is_empty())
    {
        return;
    }
    let generation = state.desktop_generation;
    if state
        .lyrics_attempt
        .as_ref()
        .is_some_and(|(prior_generation, id)| *prior_generation == generation && *id == track.id)
    {
        return;
    }
    state.lyrics_attempt = Some((generation, track.id.clone()));
    ui.set_lyrics_status("Đang tải lời bài hát…".into());
    ui.set_lyrics_retry(false);
    let (track, source, sender) = (track.clone(), state.desktop.clone(), sender.clone());
    std::thread::spawn(move || {
        let result = lyrics::lookup(source.as_ref(), &track);
        let _ = sender.send(Event::Lyrics(generation, track.id, result));
    });
}

fn render_current_download(ui: &SoraWindow, state: &State) {
    let (label, available) = state.queue.current().map_or(("", false), |track| {
        let has_url = state
            .song(&track.id)
            .is_some_and(|song| song.download_url.is_some());
        state.download_action(&track.id, has_url)
    });
    ui.set_current_download_label(label.into());
    ui.set_can_download_current(available);
}

fn play(
    ui: &SoraWindow,
    state: &mut State,
    downloads: &Downloads,
    controls: &mpsc::Sender<Command>,
) {
    if let Some(recorder) = &mut state.recorder {
        recorder.finish_track();
    }
    save_queue(ui, state);
    state.loaded = false;
    state.opening = false;
    state.streaming = false;
    state.playback_generation += 1;
    state.search_radio_generation = None;
    ui.set_elapsed(0.0);
    ui.set_duration(0.0);
    ui.set_playing(false);
    render_track(ui, state);
    let Some(track) = state.queue.current() else {
        return;
    };
    let media = match downloads.playback_source(&track.id, !state.settings.offline) {
        PlaybackSource::Downloaded(path) => Some(Media::File(path)),
        PlaybackSource::Online => state
            .song(&track.id)
            .map(|song| Media::Online(song.stream_url.to_string())),
        PlaybackSource::UnavailableOffline => {
            let _ = controls.send(Command::Stop(state.playback_generation));
            ui.set_status("Bật Offline · bài này chưa tải".into());
            return;
        }
    };
    let Some(media) = media else {
        let _ = controls.send(Command::Stop(state.playback_generation));
        ui.set_status("Bài hát này chưa sẵn sàng để phát".into());
        return;
    };
    ui.set_status("Đang mở bài hát…".into());
    state.streaming = matches!(media, Media::Online(_));
    state.loaded = controls
        .send(Command::Load(
            state.playback_generation,
            media,
            f32::from(state.settings.volume) / 100.0,
            f32::from(state.settings.speed) / 100.0,
        ))
        .is_ok();
    state.opening = state.loaded;
}

fn transfer(downloads: &Downloads, song: Song) -> Result<(), Box<dyn std::error::Error>> {
    let address = song
        .download_url
        .as_ref()
        .ok_or("Nguồn nhạc không cấp URL tải")?;
    let mut response = catalog::agent()
        .get(address.as_str())
        .config()
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_recv_body(Some(Duration::from_secs(15 * 60)))
        .build()
        .call()?;
    if response.status() != 200 {
        return Err("Nguồn nhạc không trả về tệp đầy đủ".into());
    }
    let size = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok());
    let format = song
        .format
        .or_else(|| {
            let mime = response
                .headers()
                .get("content-type")?
                .to_str()
                .ok()?
                .split(';')
                .next()?;
            match mime.trim() {
                "audio/mpeg" | "audio/mp3" => Some(AudioFormat::Mp3),
                "audio/aac" => Some(AudioFormat::Aac),
                "audio/mp4" | "audio/x-m4a" | "audio/m4a" => Some(AudioFormat::M4a),
                "audio/webm" => Some(AudioFormat::Webm),
                "audio/ogg" | "application/ogg" => Some(AudioFormat::Ogg),
                "audio/flac" => Some(AudioFormat::Flac),
                "audio/wav" | "audio/x-wav" => Some(AudioFormat::Wav),
                _ => None,
            }
        })
        .ok_or("Nguồn nhạc trả về định dạng tải xuống chưa hỗ trợ")?;
    downloads.save(song.track, format, response.body_mut().as_reader(), size)?;
    Ok(())
}

pub fn run(data_directory: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let ui = SoraWindow::new()?;
    let downloads = Arc::new(Downloads::open(data_directory.join("downloads"))?);
    let (downloaded, new_downloads) = downloads.subscribe();
    let saved_ids = downloaded.iter().map(|entry| entry.track.id.clone()).collect();
    let queue_path = data_directory.join("queue.json");
    let queue = Queue::read(&queue_path).unwrap_or_else(|error| {
        ui.set_status(format!("Không đọc được hàng đợi: {error}").into());
        Queue::default()
    });
    let settings_path = data_directory.join("settings.json");
    let google_path = data_directory.join("google_session.json");
    let settings = Settings::read(&settings_path).unwrap_or_else(|error| {
        ui.set_status(format!("Không đọc được cài đặt: {error}").into());
        Settings::default()
    });
    let theme = ui.global::<Theme>();
    let preset = theme
        .get_presets()
        .iter()
        .find(|preset| preset.id.as_str() == settings.theme);
    theme.set_selected(preset.map_or(0, |preset| preset.index));
    ui.set_volume(f32::from(settings.volume));
    ui.set_speed(i32::from(settings.speed));
    ui.set_offline(settings.offline);
    ui.set_desktop_url(settings.desktop_url.as_str().into());
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    let (events, updates) = mpsc::channel();
    let queue_events = events.clone();
    let queue_writer = QueueWriter::start(queue_path, move |error| {
        let _ = queue_events.send(Event::QueueWriteFailed(error.to_string()));
    })?;
    let listening_events = events.clone();
    let recorder = stats::Recorder::start(data_directory.join("listening.json"), move |update| {
        let _ = listening_events.send(Event::Listening(update));
    })?;
    let state = Rc::new(RefCell::new(State {
        catalog: catalog::builtin().to_vec(),
        downloaded,
        saved_ids,
        queue,
        queue_writer: Some(queue_writer),
        recorder: Some(recorder),
        settings,
        settings_path,
        google: GoogleSession::read(&google_path).unwrap_or_default(),
        google_path,
        ..State::default()
    }));
    let (download_jobs, download_queue) = mpsc::channel::<Song>();
    {
        let (downloads, events) = (downloads.clone(), events.clone());
        std::thread::spawn(move || {
            for song in download_queue {
                let id = song.track.id.clone();
                let result = transfer(&downloads, song).map_err(|error| error.to_string());
                if events.send(Event::DownloadFinished(id, result)).is_err() {
                    break;
                }
            }
        });
    }
    let cover_events = events.clone();
    let (controls, playback) = player::spawn();
    let playback = RefCell::new(playback);
    {
        let mut state = state.borrow_mut();
        ui.set_home_songs(ModelRc::from(state.home_rows.clone()));
        ui.set_songs(ModelRc::from(state.search_rows.clone()));
        ui.set_downloaded(ModelRc::from(state.download_rows.clone()));
        ui.set_local_songs(ModelRc::from(state.local_rows.clone()));
        ui.set_recent_songs(ModelRc::from(state.recent_rows.clone()));
        ui.set_import_available(cfg!(any(target_os = "android", target_os = "ios")));
        ui.set_queue_rows(ModelRc::from(state.queue_rows.clone()));
        ui.set_library_tracks(ModelRc::from(state.library_rows.clone()));
        ui.set_library_collections(ModelRc::from(state.collection_rows.clone()));
        if state.settings.offline {
            filter_catalog(&mut state, "");
        }
        update_recent_rows(&state);
    }
    render_downloads(&ui, &mut state.borrow_mut());
    render_queue(&ui, &state.borrow());
    render_track(&ui, &state.borrow());
    refresh_catalog(&ui, &mut state.borrow_mut());
    let configuration = data_directory.join("catalog.txt");

    {
        let weak = ui.as_weak();
        theme.on_filter(move |category| {
            let ui = weak.unwrap();
            let theme = ui.global::<Theme>();
            let choices = theme
                .get_presets()
                .iter()
                .filter(|preset| category.is_empty() || preset.category == category)
                .collect::<Vec<_>>();
            theme.set_choices(ModelRc::new(VecModel::from(choices)));
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_choose_theme(move |index| {
            let ui = weak.unwrap();
            let theme = ui.global::<Theme>();
            if let Some(preset) = theme.get_presets().row_data(index as usize) {
                theme.set_selected(index);
                let mut state = state.borrow_mut();
                state.settings.theme = preset.id.to_string();
                save_settings(&ui, &state);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_random_theme(move || {
            let ui = weak.unwrap();
            let theme = ui.global::<Theme>();
            let selected = theme.get_selected();
            let choices = theme
                .get_choices()
                .iter()
                .filter(|preset| preset.index != selected)
                .collect::<Vec<_>>();
            if !choices.is_empty() {
                ui.invoke_choose_theme(choices[fastrand::usize(..choices.len())].index);
            }
        });
    }
    {
        let (state, controls) = (state.clone(), controls.clone());
        ui.on_change_volume(move |value| {
            let mut state = state.borrow_mut();
            state.settings.volume = value.round().clamp(0.0, 100.0) as u8;
            let _ = controls.send(Command::SetVolume(f32::from(state.settings.volume) / 100.0));
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_commit_volume(move || {
            if let Some(ui) = weak.upgrade() {
                save_settings(&ui, &state.borrow());
            }
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_change_speed(move |value| {
            if !matches!(value, 75 | 100 | 125 | 150 | 200) {
                return;
            }
            let ui = weak.unwrap();
            let mut state = state.borrow_mut();
            state.settings.speed = value as u16;
            ui.set_speed(value);
            let _ = controls.send(Command::SetSpeed(f32::from(state.settings.speed) / 100.0));
            save_settings(&ui, &state);
        });
    }
    {
        let (state, weak, controls, events) = (
            state.clone(),
            ui.as_weak(),
            controls.clone(),
            events.clone(),
        );
        ui.on_toggle_offline(move || {
            let ui = weak.unwrap();
            let mut state = state.borrow_mut();
            state.settings.offline = !state.settings.offline;
            ui.set_offline(state.settings.offline);
            state.lyrics_attempt = None;
            ui.set_lyrics_status("".into());
            ui.set_lyrics_retry(false);
            if state.settings.offline {
                state.search_radio_generation = None;
                state.google_generation += 1;
                state.google_flow = None;
                ui.set_google_confirming(false);
                ui.set_account_busy(false);
            } else {
                refresh_account(&ui, &mut state, &events);
            }
            if state.settings.offline && state.streaming && state.loaded {
                state.playback_generation += 1;
                state.loaded = false;
                state.opening = false;
                state.streaming = false;
                let _ = controls.send(Command::Stop(state.playback_generation));
                ui.set_playing(false);
                ui.set_elapsed(0.0);
                ui.set_duration(0.0);
            }
            ui.set_status(
                if state.settings.offline {
                    "Đã bật Offline"
                } else {
                    "Đã tắt Offline"
                }
                .into(),
            );
            save_settings(&ui, &state);
            if matches!(ui.get_settings_return_page(), 7 | 8) {
                fetch_library(&ui, &mut state, &events);
            }
            drop(state);
            ui.invoke_search(ui.get_query());
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_clear_covers(move || {
            let ui = weak.unwrap();
            let mut state = state.borrow_mut();
            state.covers.clear();
            state.cover_order.clear();
            state.cover_requests.clear();
            state.cover_generation += 1;
            ui.set_has_art(false);
            ui.set_artwork(slint::Image::default());
            ui.set_cover_count(0);
            render_downloads(&ui, &mut state);
            refresh_catalog(&ui, &mut state);
            ui.set_status("Đã xóa cache ảnh bìa".into());
        });
    }

    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_toggle_endless(move || {
            let mut state = state.borrow_mut();
            let enabled = !state.queue.endless_playback();
            state.queue.set_endless_playback(enabled);
            save_queue(&weak.unwrap(), &state);
        });
    }
    {
        let (state, ui, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.unwrap().on_connect(move |address| {
            let address = address.trim().to_owned();
            let events = events.clone();
            let generation = {
                let mut state = state.borrow_mut();
                state.catalog_generation += 1;
                state.catalog_generation
            };
            if address.is_empty() {
                let _ = events.send(Event::Catalog(
                    generation,
                    address,
                    Ok(catalog::builtin().to_vec()),
                ));
                return;
            }
            ui.unwrap().set_status("Đang tải danh mục…".into());
            std::thread::spawn(move || {
                let result = catalog::get(&address).map_err(|error| error.to_string());
                let _ = events.send(Event::Catalog(generation, address, result));
            });
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_show_listening_period(move |period| {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_listening_period(period);
            if !state.borrow_mut().recorder.as_mut().is_some_and(|recorder| recorder.summary(period)) {
                ui.set_listening_notice("Không đọc được thống kê nghe nhạc".into());
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_clear_listening(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let playing = state.loaded.then(|| state.queue.current().cloned()).flatten();
            if !state.recorder.as_mut().is_some_and(|recorder| recorder.clear(ui.get_listening_period(), playing)) {
                ui.set_status("Không xóa được thống kê nghe nhạc".into());
            }
        });
    }
    {
        let (state, weak, controls, downloads) = (
            state.clone(), ui.as_weak(), controls.clone(), downloads.clone(),
        );
        ui.on_play_listening(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(track) = state.listening_tracks.get(index as usize).cloned() else { return };
            let can_stream = !state.settings.offline
                && track.source == "sora-pc"
                && state.desktop.is_some();
            if state.can_replay(&track) || can_stream {
                state.queue.replace(vec![track], 0);
                play(&ui, &mut state, &downloads, &controls);
            } else {
                ui.set_status("Nguồn phát của bài hát chưa sẵn sàng".into());
            }
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_sleep_after(move |value| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(deadline) = value.trim().parse::<u32>().ok()
                .and_then(|minutes| SleepDeadline::from_minutes(minutes, Instant::now()))
            else {
                ui.set_sleep_error("Nhập số phút từ 1 đến 360".into());
                return;
            };
            let mut state = state.borrow_mut();
            state.sleep_request += 1;
            state.sleep_at_end = false;
            state.sleep_deadline = Some(deadline);
            let _ = controls.send(Command::SetSleep(Some((state.sleep_request, deadline))));
            render_sleep_timer(&ui, &state);
            ui.set_sleep_error("".into());
            ui.set_sleep_minutes("".into());
            ui.set_page(5);
            ui.set_status("Đã đặt hẹn giờ tắt nhạc".into());
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_sleep_after_track(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.sleep_request += 1;
            state.sleep_deadline = None;
            state.sleep_at_end = true;
            let _ = controls.send(Command::SetSleep(None));
            render_sleep_timer(&ui, &state);
            ui.set_sleep_error("".into());
            ui.set_page(5);
            ui.set_status("Sora sẽ dừng khi hết bài".into());
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_cancel_sleep(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.sleep_request += 1;
            state.sleep_deadline = None;
            state.sleep_at_end = false;
            let _ = controls.send(Command::SetSleep(None));
            render_sleep_timer(&ui, &state);
            ui.set_sleep_error("".into());
            ui.set_page(5);
            ui.set_status("Đã hủy hẹn giờ tắt nhạc".into());
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_connect_desktop(move |address| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let address = address.trim();
            let mut state = state.borrow_mut();
            state.desktop_generation += 1;
            ui.set_playlist_busy(false);
            state.playlist_track = None;
            let generation = state.desktop_generation;
            let events = events.clone();
            if address.is_empty() {
                let _ = events.send(Event::DesktopConnection(generation, Ok(None)));
                return;
            }
            let source = match DesktopSource::parse(address) {
                Ok(source) => source,
                Err(error) => {
                    ui.set_desktop_status(error.to_string().into());
                    return;
                }
            };
            if state.settings.offline {
                ui.set_desktop_status("Tắt Offline để kết nối nguồn Sora PC".into());
                return;
            }
            ui.set_desktop_status("Đang kết nối nguồn Sora PC…".into());
            std::thread::spawn(move || {
                let result = source
                    .check()
                    .map(|()| Some(source.clone()))
                    .map_err(|error| error.to_string());
                let connected = result.is_ok();
                if events
                    .send(Event::DesktopConnection(generation, result))
                    .is_ok()
                    && connected
                {
                    let _ = events.send(Event::PlaylistAccess(generation, source.playlist_editing()));
                    let result = source.home().map_err(|error| error.to_string());
                    let _ = events.send(Event::DesktopCatalog(generation, result));
                }
            });
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        let debounce = Timer::default();
        ui.on_search(move |query| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            let query = query.trim().to_owned();
            let search_generation = state.search_generation.clone();
            let generation = search_generation.fetch_add(1, Ordering::Relaxed) + 1;
            debounce.stop();
            ui.set_search_status("".into());
            state.search_collections.clear();
            let scope = SearchScope::from_ui(ui.get_search_scope());
            if state.settings.offline || scope == SearchScope::Local {
                filter_catalog(&mut state, &query);
                return;
            }
            state.visible.clear();
            state.search_rows.set_vec(Vec::new());
            if query.is_empty() {
                return;
            }
            if scope == SearchScope::Music && youtube::is_watch_link(&query) {
                ui.set_search_filter(0);
            }
            let kind = if scope == SearchScope::Music {
                LibraryKind::for_search(ui.get_search_filter())
            } else {
                None
            };
            let source = state.desktop.clone();
            if kind.is_some() && source.is_none() {
                ui.set_search_status("Kết nối Sora PC để tìm album, nghệ sĩ và playlist.".into());
                return;
            }
            ui.set_search_status(format!("Đang tìm trên {}…", scope.label()).into());
            let events = events.clone();
            debounce.start(
                TimerMode::SingleShot,
                Duration::from_millis(250),
                move || {
                    let (events, source, query) = (events.clone(), source.clone(), query.clone());
                    let search_generation = search_generation.clone();
                    std::thread::spawn(move || {
                        let cancelled = || search_generation.load(Ordering::Relaxed) != generation;
                        if cancelled() {
                            return;
                        }
                        let result = if let (Some(source), Some(kind)) = (&source, kind) {
                            source
                                .search_collections(&query, kind)
                                .map(SearchResults::Collections)
                                .map_err(|error| error.to_string())
                        } else {
                            search_catalog(source.as_ref(), &query, scope, &cancelled, |songs| {
                                let _ = events.send(Event::Search(
                                    generation,
                                    Ok(SearchResults::Songs(songs)),
                                ));
                            })
                            .map(SearchResults::Songs)
                        };
                        if !cancelled() {
                            let _ = events.send(Event::Search(generation, result));
                        }
                    });
                },
            );
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_refresh_account(move || {
            if let Some(ui) = weak.upgrade() {
                refresh_account(&ui, &mut state.borrow_mut(), &events);
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_google_sign_in(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            let Some(source) = state.desktop.clone() else {
                return;
            };
            if state.settings.offline || ui.get_account_busy() || !ui.get_google_available() {
                return;
            }
            state.google_generation += 1;
            let (generation, sender) = (state.google_generation, events.clone());
            ui.set_account_busy(true);
            ui.set_account_notice("".into());
            std::thread::spawn(move || {
                let result = GoogleClient::new(source).start();
                let _ = sender.send(Event::Google(generation, AccountUpdate::Start(result)));
            });
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_google_confirm(move |code| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            let (Some(source), Some(flow)) = (state.desktop.clone(), state.google_flow.clone())
            else {
                return;
            };
            if state.settings.offline || ui.get_account_busy() {
                return;
            }
            let code = code.trim().to_owned();
            if code.len() != 12 || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
                ui.set_account_notice("Nhập đủ 12 ký tự trong mã Google.".into());
                return;
            }
            state.google_generation += 1;
            let (generation, sender) = (state.google_generation, events.clone());
            ui.set_account_busy(true);
            ui.set_account_notice("".into());
            std::thread::spawn(move || {
                let client = GoogleClient::new(source);
                let result = client.claim(flow, code);
                let _ = sender.send(Event::Google(generation, AccountUpdate::Claim(result)));
            });
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_google_cancel(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            state.google_generation += 1;
            state.google_flow = None;
            ui.set_google_confirming(false);
            ui.set_google_code("".into());
            ui.set_account_notice("".into());
            ui.set_account_busy(false);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_google_logout(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            let (Some(source), Some(account)) =
                (state.desktop.clone(), state.google_account().cloned())
            else {
                return;
            };
            if state.settings.offline || ui.get_account_busy() {
                return;
            }
            state.google_generation += 1;
            let (generation, sender) = (state.google_generation, events.clone());
            ui.set_account_busy(true);
            ui.set_account_notice("".into());
            std::thread::spawn(move || {
                let result = GoogleClient::new(source).logout(&account);
                let _ = sender.send(Event::Google(generation, AccountUpdate::Logout(result)));
            });
        });
    }
    {
        let (state, ui, downloads, controls, events) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
            events.clone(),
        );
        ui.unwrap().on_play_catalog(move |index| {
            let mut state = state.borrow_mut();
            let ui = ui.unwrap();
            let songs = state.tracks_on_page(ui.get_page());
            let Some(song) = songs.get(index as usize) else {
                return;
            };
            if !state.can_play(&song.track, &downloads) {
                ui.set_status("Bật Offline · bài này chưa tải".into());
                return;
            }
            let selected_id = song.track.id.clone();
            if youtube::is_external(&song.track)
                && downloads.audio_path(&selected_id).is_none()
                && state.desktop.is_none()
            {
                ui.set_source_needed_title(song.track.title.as_str().into());
                state.pending_external = Some(song.track.clone());
                return;
            }
            if ui.get_page() == 1
                && SearchScope::from_ui(ui.get_search_scope()) != SearchScope::Local
                && !state.settings.offline
                && song.track.source == "sora-pc"
            {
                let seed = song.track.clone();
                state.pending_external = None;
                ui.set_source_needed_title("".into());
                state.queue.replace(vec![seed], 0);
                play(&ui, &mut state, &downloads, &controls);
                request_search_radio(&mut state, &events);
                return;
            }
            let tracks = songs
                .iter()
                .filter_map(|entry| {
                    if !youtube::is_external(&entry.track)
                        || downloads.audio_path(&entry.track.id).is_some()
                    {
                        Some(entry.track.clone())
                    } else {
                        state
                            .desktop
                            .as_ref()?
                            .song(entry.track.clone())
                            .map(|song| song.track)
                    }
                })
                .collect::<Vec<_>>();
            let Some(selected) = tracks.iter().position(|entry| entry.id == selected_id) else {
                return;
            };
            state.pending_external = None;
            ui.set_source_needed_title("".into());
            state.queue.replace(tracks, selected);
            play(&ui, &mut state, &downloads, &controls);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_open_library(move |index| {
            let (Some(ui), Some(kind)) = (weak.upgrade(), LibraryKind::from_ui(index)) else {
                return;
            };
            let mut state = state.borrow_mut();
            state.library_kind = Some(kind);
            state.library_id = None;
            ui.set_library_title(kind.title().into());
            fetch_library(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_open_search_collection(move |id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            let Some(kind) = LibraryKind::for_search(ui.get_search_filter()) else {
                return;
            };
            let Some(item) = state
                .search_collections
                .iter()
                .find(|entry| entry.id == id.as_str())
            else {
                return;
            };
            ui.set_library_title(item.title.as_str().into());
            state.library_kind = Some(kind);
            state.library_id = Some(id.to_string());
            ui.set_collection_return_page(1);
            ui.set_page(8);
            fetch_library(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_open_collection(move |id| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            let Some(collection) = state
                .library_collections
                .iter()
                .find(|entry| entry.id == id.as_str())
            else {
                return;
            };
            let id = collection.id.clone();
            ui.set_library_title(collection.title.as_str().into());
            state.library_id = Some(id);
            fetch_library(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_back_from_collection(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            state.library_generation += 1;
            state.library_id = None;
            ui.set_playlist_local(false);
            if let Some(kind) = state.library_kind {
                ui.set_library_title(kind.title().into());
            }
            if state.library_collections.is_empty() {
                fetch_library(&ui, &mut state, &events);
                return;
            }
            ui.set_library_loading(false);
            ui.set_library_subtitle("".into());
            ui.set_library_status("".into());
            state.library_songs.clear();
            ui.set_library_download_count(0);
            state.library_rows.set_vec(Vec::new());
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_refresh_library(move || {
            if let Some(ui) = weak.upgrade() {
                fetch_library(&ui, &mut state.borrow_mut(), &events);
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_load_playlist_choices(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let (Some(source), Some(track)) = (state.desktop.clone(), state.queue.current().cloned()) else {
                return;
            };
            if !ui.get_playlist_editable() || ui.get_playlist_busy() || state.settings.offline {
                return;
            }
            ui.set_playlist_track_title(track.title.as_str().into());
            state.playlist_track = Some(track);
            ui.set_playlist_choices(ModelRc::default());
            ui.set_playlist_busy(true);
            let (generation, events) = (state.desktop_generation, events.clone());
            std::thread::spawn(move || {
                let result = source.local_playlists().map_err(|error| error.to_string());
                let _ = events.send(Event::PlaylistChoices(generation, result));
            });
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_submit_playlist(move |action, value| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(source) = state.desktop.clone() else { return };
            if !ui.get_playlist_editable() || ui.get_playlist_busy() || state.settings.offline {
                return;
            }
            let value = value.trim().to_owned();
            if matches!(action, 1 | 2) && value.chars().count() > 120 {
                ui.set_playlist_notice("Tên playlist tối đa 120 ký tự.".into());
                return;
            }
            let local_id = state.library_id.clone().filter(|id| id.starts_with("localpl_"));
            let change = match (action, local_id) {
                (1, _) if !value.is_empty() => {
                    let request_id = match &state.playlist_create {
                        Some((name, request_id)) if name == &value => request_id.clone(),
                        _ => format!("{:032x}", fastrand::u128(..)),
                    };
                    state.playlist_create = Some((value.clone(), request_id.clone()));
                    PlaylistChange::Create(value, request_id)
                }
                (2, Some(id)) if !value.is_empty() => PlaylistChange::Rename(id, value),
                (3, Some(id)) => PlaylistChange::Delete(id),
                (4, _) if value.starts_with("localpl_") => {
                    let Some(track) = state.playlist_track.clone() else { return };
                    PlaylistChange::Add(value, track)
                }
                (5, Some(id)) => PlaylistChange::Remove(id, value),
                _ => return,
            };
            ui.set_playlist_notice("".into());
            ui.set_playlist_busy(true);
            let (generation, events) = (state.desktop_generation, events.clone());
            let library_generation = state.library_generation;
            std::thread::spawn(move || {
                let _ = events.send(Event::PlaylistChanged(
                    generation, library_generation, action, source.change_playlist(change),
                ));
            });
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_toggle_rating(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let (Some(source), Some(track)) = (state.desktop.clone(), state.queue.current()) else {
                ui.set_status("Kết nối Sora PC để thích bài".into());
                return;
            };
            if state.rating_change.is_some() || !DesktopSource::can_add_to_playlist(track) {
                return;
            }
            if state.settings.offline || state.google_account().is_some() || !state.rating_editable
                || state.rating_probe != Some((state.desktop_generation, state.playback_generation))
            {
                let status = if state.settings.offline {
                    "Tắt Offline để thích bài trên Sora PC"
                } else if state.google_account().is_some() {
                    "Tài khoản Google trên điện thoại hiện chỉ đọc thư viện"
                } else {
                    "Bật quyền thích bài trong mục Phát trên điện thoại của Sora PC"
                };
                ui.set_status(status.into());
                return;
            }
            let (generation, id, liked, events) =
                (state.desktop_generation, track.id.clone(), !ui.get_playing_liked(), events.clone());
            state.rating_change = Some((generation, id.clone()));
            ui.set_rating_busy(true);
            std::thread::spawn(move || {
                let result = source.change_rating(&id, liked);
                let _ = events.send(Event::RatingChanged(generation, id, result));
            });
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_play_download(move |index| {
            let mut state = state.borrow_mut();
            let ui = ui.unwrap();
            let tracks = state
                .saved_tracks(ui.get_page() == 10)
                .map(|song| song.track.clone())
                .collect::<Vec<_>>();
            if (index as usize) < tracks.len() {
                state.queue.replace(tracks, index as usize);
                play(&ui, &mut state, &downloads, &controls);
            }
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_play_recent(move |index| {
            let mut state = state.borrow_mut();
            let ui = ui.unwrap();
            let recent = state.queue.recent();
            let selected = if index < 0 {
                recent.iter().find(|track| state.can_replay(track))
            } else {
                recent.get(index as usize)
            };
            let Some(selected) = selected.filter(|track| state.can_replay(track)) else {
                let status = if state.settings.offline {
                    "Bật Offline · bài này chưa tải"
                } else {
                    "Nguồn phát của bài hát chưa sẵn sàng"
                };
                ui.set_status(status.into());
                return;
            };
            let tracks = recent
                .iter()
                .filter(|track| state.can_replay(track))
                .cloned()
                .collect::<Vec<_>>();
            if let Some(index) = tracks.iter().position(|track| track.id == selected.id) {
                state.queue.replace(tracks, index);
                play(&ui, &mut state, &downloads, &controls);
            }
        });
    }
    {
        let (state, ui) = (state.clone(), ui.as_weak());
        ui.unwrap().on_clear_recent(move || {
            let ui = ui.unwrap();
            let mut state = state.borrow_mut();
            state.queue.clear_recent();
            update_recent_rows(&state);
            persist_queue(&ui, &state);
            ui.set_status("Đã xóa lịch sử nghe gần đây".into());
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_next(move || {
            let mut state = state.borrow_mut();
            if let Some(index) = state.next_track(&downloads, true) {
                state.queue.select(index);
                play(&ui.unwrap(), &mut state, &downloads, &controls);
            }
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_previous(move || {
            let ui = ui.unwrap();
            let mut state = state.borrow_mut();
            match state
                .queue
                .previous_available(ui.get_elapsed() as u64, |track| {
                    state.can_play(track, &downloads)
                }) {
                Previous::Play(index) => {
                    state.queue.select(index);
                    play(&ui, &mut state, &downloads, &controls);
                }
                Previous::Restart => {
                    let _ = controls.send(Command::Seek(0));
                }
                Previous::Stop => {}
            }
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_play_queue(move |index| {
            let mut state = state.borrow_mut();
            let Some(track) = state.queue.tracks().get(index as usize) else {
                return;
            };
            if !state.can_play(track, &downloads) {
                ui.unwrap()
                    .set_status("Bật Offline · bài này chưa tải".into());
                return;
            }
            if state.queue.select(index as usize) {
                play(&ui.unwrap(), &mut state, &downloads, &controls);
            }
        });
    }
    {
        let (state, ui) = (state.clone(), ui.as_weak());
        ui.unwrap().on_queue_edit(move |index, direction| {
            let mut state = state.borrow_mut();
            let index = index as usize;
            let changed = match direction {
                0 => state.queue.remove_upcoming(index).is_some(),
                direction => index
                    .checked_add_signed(direction as isize)
                    .is_some_and(|to| state.queue.move_upcoming(index, to)),
            };
            if changed {
                state.search_radio_generation = None;
                save_queue(&ui.unwrap(), &state);
            }
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_enqueue(move |index, local| {
            let ui = ui.unwrap();
            let mut state = state.borrow_mut();
            let track = if ui.get_page() == 11 {
                state
                    .queue
                    .recent()
                    .get(index as usize)
                    .filter(|track| state.can_replay(track))
                    .cloned()
            } else if local {
                state
                    .saved_tracks(ui.get_page() == 10)
                    .nth(index as usize)
                    .map(|entry| entry.track.clone())
            } else {
                let songs = state.tracks_on_page(ui.get_page());
                songs
                    .get(index as usize)
                    .filter(|entry| !youtube::is_external(&entry.track))
                    .map(|entry| entry.track.clone())
            };
            if let Some(track) = track {
                let start = state.queue.current().is_none() && state.can_play(&track, &downloads);
                state.queue.enqueue(track, true);
                if start {
                    play(&ui, &mut state, &downloads, &controls);
                } else {
                    save_queue(&ui, &state);
                    if !state.loaded {
                        render_track(&ui, &state);
                    }
                }
            } else if ui.get_page() == 11 {
                let status = if state.settings.offline {
                    "Bật Offline · bài này chưa tải"
                } else {
                    "Nguồn phát của bài hát chưa sẵn sàng"
                };
                ui.set_status(status.into());
            }
        });
    }
    {
        let (state, ui) = (state.clone(), ui.as_weak());
        ui.unwrap().on_queue_mode(move |shuffle| {
            let mut state = state.borrow_mut();
            if shuffle {
                let enabled = !state.queue.shuffle();
                state.queue.set_shuffle(enabled);
            } else {
                let repeat = match state.queue.repeat() {
                    Repeat::Off => Repeat::All,
                    Repeat::All => Repeat::One,
                    Repeat::One => Repeat::Off,
                };
                state.queue.set_repeat(repeat);
            }
            save_queue(&ui.unwrap(), &state);
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_toggle_play(move || {
            let mut state = state.borrow_mut();
            if state.loaded {
                let _ = controls.send(Command::Toggle);
            } else {
                play(&ui.unwrap(), &mut state, &downloads, &controls);
            }
        });
    }
    {
        let (state, controls) = (state.clone(), controls.clone());
        ui.on_seek_lyric(move |index| {
            let mut state = state.borrow_mut();
            if state.loaded
                && let Some(seconds) = state
                    .queue
                    .current()
                    .and_then(|track| track.lyrics.as_ref())
                    .and_then(|lyrics| lyrics.seek_position(index as usize))
            {
                if let Some(recorder) = &mut state.recorder {
                    recorder.reset_sample();
                }
                let _ = controls.send(Command::Seek((seconds * 1000.0) as u32));
            }
        });
    }
    {
        let (state, events, weak) = (state.clone(), events.clone(), ui.as_weak());
        ui.on_retry_lyrics(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            state.lyrics_attempt = None;
            request_lyrics(&ui, &mut state, &events);
        });
    }
    {
        let (state, controls) = (state.clone(), controls.clone());
        ui.on_seek(move |elapsed| {
            if let Some(recorder) = &mut state.borrow_mut().recorder {
                recorder.reset_sample();
            }
            let _ = controls.send(Command::Seek(elapsed as u32));
        });
    }
    let progress = Timer::default();
    {
        let (controls, state, weak) = (controls.clone(), state.clone(), ui.as_weak());
        progress.start(TimerMode::Repeated, Duration::from_millis(300), move || {
            let state = state.borrow();
            if state.loaded && !state.opening {
                let _ = controls.send(Command::Inspect);
            }
            if state.sleep_deadline.is_some()
                && let Some(ui) = weak.upgrade()
            {
                render_sleep_timer(&ui, &state);
            }
        });
    }
    {
        let (state, ui, jobs) = (state.clone(), ui.as_weak(), download_jobs.clone());
        ui.unwrap().on_download(move |id| {
            let mut state = state.borrow_mut();
            let Some(song) = state.song(id.as_str()) else {
                return;
            };
            let title = song.track.title.clone();
            if state.queue_download(song, &jobs) {
                let ui = ui.unwrap();
                ui.set_status(format!("Đang tải {title}…").into());
                refresh_catalog(&ui, &state);
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_download_library(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let mut queued = 0;
            for song in state.library_songs.clone() {
                if state.queue_download(song, &download_jobs) {
                    queued += 1;
                }
            }
            if queued > 0 {
                ui.set_status(format!("Đã xếp {queued} bài để tải xuống").into());
                refresh_catalog(&ui, &state);
            }
        });
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        let (weak, events, downloads) = (ui.as_weak(), events.clone(), downloads.clone());
        ui.on_import_audio(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_importing() {
                return;
            }
            let (sender, selected) = mpsc::channel();
            if let Err(error) = import_audio::open(sender) {
                ui.set_status(format!("Không mở được bộ chọn tệp: {error}").into());
                return;
            }
            ui.set_importing(true);
            let (events, downloads) = (events.clone(), downloads.clone());
            std::thread::spawn(move || {
                let (mut saved, mut existing, mut unreadable) = (0, 0, 0);
                for selection in selected {
                    match selection {
                        import_audio::Selection::File(audio) => match audio.save(&downloads) {
                            Ok(true) => saved += 1,
                            Ok(false) => existing += 1,
                            Err(_) => unreadable += 1,
                        },
                        import_audio::Selection::Unreadable => unreadable += 1,
                    }
                }
                let _ = events.send(Event::ImportFinished { saved, existing, unreadable });
            });
        });
    }

    let timer = Timer::default();
    let weak = ui.as_weak();
    let event_state = state.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        if ui.get_google_confirming() && !ui.get_account_busy()
            && let Some(result) = google_account::take_browser_return()
        {
            match result {
                #[cfg(any(target_os = "android", target_os = "ios"))]
                BrowserReturn::Code(code) => {
                    ui.set_google_code(code.as_str().into());
                    ui.invoke_google_confirm(code.into());
                }
                #[cfg(target_os = "ios")]
                BrowserReturn::Cancelled => ui.invoke_google_cancel(),
            }
        }
        let mut state = event_state.borrow_mut();
        let mut catalog_changed = false;
        let mut covers_changed = false;
        let cover = state.queue.current().map_or("", |track| &track.thumbnail);
        if cover != state.cover_for {
            let cover = cover.to_owned();
            state.cover_for = cover.clone();
            ui.set_has_art(false);
            if let Some(artwork) = state.covers.get(&cover) {
                ui.set_artwork(artwork.clone());
                ui.set_has_art(true);
            } else {
                request_covers(&mut state, &cover_events, Some(cover));
            }
        }
        for event in updates.try_iter() {
            match event {
                Event::Catalog(generation, address, result)
                    if generation == state.catalog_generation =>
                {
                    match result {
                        Ok(songs) => {
                            let _ = std::fs::write(&configuration, address);
                            let urls = songs
                                .iter()
                                .take(20)
                                .map(|song| &song.track.thumbnail)
                                .cloned();
                            request_covers(&mut state, &cover_events, urls);
                            state.catalog = songs;
                            if state.settings.offline
                                || SearchScope::from_ui(ui.get_search_scope()) == SearchScope::Local
                            {
                                filter_catalog(&mut state, ui.get_query().as_str());
                            }
                            catalog_changed = true;
                            ui.set_status(
                                if ui.get_page() == 3 {
                                    "Đã cập nhật nguồn nhạc"
                                } else {
                                    ""
                                }
                                .into(),
                            );
                        }
                        Err(error) => {
                            ui.set_status(format!("Không kết nối được nguồn nhạc: {error}").into())
                        }
                    }
                }
                Event::Catalog(..) => {}
                Event::DesktopConnection(generation, result)
                    if generation == state.desktop_generation =>
                {
                    match result {
                        Ok(source) => {
                            state.desktop = source;
                            state.rating_change = None;
                            state.rating_probe = None;
                            state.rating_editable = false;
                            ui.set_rating_busy(false);
                            ui.set_playing_liked(false);
                            ui.set_playlist_editable(false);
                            state.search_radio_generation = None;
                            state.google_generation += 1;
                            state.google_flow = None;
                            ui.set_google_confirming(false);
                            ui.set_google_code("".into());
                            ui.set_google_available(false);
                            ui.set_pc_authenticated(false);
                            ui.set_account_busy(false);
                            ui.set_account_notice("".into());
                            ui.set_google_name(state.google_account().map_or("", |account| &account.name).into());
                            refresh_account(&ui, &mut state, &cover_events);
                            state.library_generation += 1;
                            state.library_songs.clear();
                            state.library_collections.clear();
                            render_collections(
                                &state,
                                &state.library_collections,
                                &state.collection_rows,
                            );
                            if matches!(ui.get_page(), 7 | 8)
                                || (ui.get_page() == 3
                                    && matches!(ui.get_settings_return_page(), 7 | 8))
                            {
                                fetch_library(&ui, &mut state, &cover_events);
                            }
                            state.desktop_home.clear();
                            state.settings.desktop_url = state
                                .desktop
                                .as_ref()
                                .map_or("", DesktopSource::address)
                                .to_owned();
                            ui.set_desktop_url(state.settings.desktop_url.as_str().into());
                            ui.set_desktop_connected(state.desktop.is_some());
                            save_settings(&ui, &state);
                            if let Some(source) = state.desktop.as_ref()
                                && let Some(track) = state.pending_external.as_ref()
                                && ui.get_source_needed_title().as_str() == track.title
                                && let Some(song) = source.song(track.clone())
                            {
                                state.pending_external = None;
                                state.queue.replace(vec![song.track], 0);
                                ui.set_source_needed_title("".into());
                                play(&ui, &mut state, &downloads, &controls);
                                request_search_radio(&mut state, &cover_events);
                            }
                            catalog_changed = true;
                            let weak = ui.as_weak();
                            slint::invoke_from_event_loop(move || {
                                if let Some(ui) = weak.upgrade() {
                                    ui.invoke_search(ui.get_query());
                                }
                            })
                            .ok();
                            ui.set_desktop_status("".into());
                        }
                        Err(error) => ui.set_desktop_status(
                            format!("Không kết nối được nguồn Sora PC: {error}").into(),
                        ),
                    }
                }
                Event::DesktopConnection(..) => {}
                Event::PlaylistAccess(generation, editable) if generation == state.desktop_generation => {
                    ui.set_playlist_editable(editable);
                }
                Event::PlaylistChoices(generation, result) if generation == state.desktop_generation => {
                    ui.set_playlist_busy(false);
                    match result {
                        Ok(choices) => {
                            let model = Rc::new(VecModel::default());
                            render_collections(&state, &choices, &model);
                            ui.set_playlist_choices(ModelRc::from(model));
                        }
                        Err(_) => ui.set_playlist_notice("Không tải được playlist cục bộ từ Sora PC".into()),
                    }
                }
                Event::PlaylistChanged(generation, library_generation, action, result)
                    if generation == state.desktop_generation =>
                {
                    ui.set_playlist_busy(false);
                    if result.is_ok() {
                        if action == 1 {
                            state.playlist_create = None;
                        }
                        if ui.get_page() == 9 {
                            ui.set_page(if action == 3 { 7 } else { ui.get_playlist_return_page() });
                        }
                        let library_visible = matches!(ui.get_page(), 7 | 8);
                        let returning_to_library = action == 4
                            && ui.get_page() == 5
                            && matches!(ui.get_return_page(), 7 | 8);
                        if library_generation == state.library_generation && (library_visible || returning_to_library) {
                            if action == 3 {
                                state.library_id = None;
                                ui.set_library_title("Playlists".into());
                                ui.set_page(7);
                            }
                            fetch_library(&ui, &mut state, &cover_events);
                        }
                        ui.set_status(match action {
                            1 => "Đã tạo playlist trên PC",
                            2 => "Đã đổi tên playlist",
                            3 => "Đã xóa playlist",
                            4 => "Đã thêm bài vào playlist",
                            _ => "Đã bỏ bài khỏi playlist",
                        }.into());
                    } else {
                        let error = "Chưa lưu được. Kiểm tra kết nối và quyền sửa playlist trên Sora PC.";
                        if ui.get_page() == 9 {
                            ui.set_playlist_notice(error.into());
                        } else {
                            ui.set_status(error.into());
                        }
                    }
                }
                Event::PlaylistAccess(..) | Event::PlaylistChoices(..) | Event::PlaylistChanged(..) => {}
                Event::Rating(desktop, playback, result)
                    if state.rating_probe == Some((desktop, playback))
                        && desktop == state.desktop_generation
                        && playback == state.playback_generation
                        && !state.settings.offline
                        && state.google_account().is_none() =>
                {
                    state.rating_editable = result.as_ref().is_some_and(|rating| rating.editable);
                    ui.set_playing_liked(result.is_some_and(|rating| rating.liked));
                    ui.set_rating_busy(false);
                }
                Event::RatingChanged(generation, id, result)
                    if state.rating_change.as_ref().is_some_and(|(pending, track)| {
                        *pending == generation && *track == id
                    }) =>
                {
                    state.rating_change = None;
                    state.rating_probe = None;
                    ui.set_rating_busy(false);
                    if generation == state.desktop_generation
                        && state.queue.current().is_some_and(|track| track.id == id)
                    {
                        match result {
                            Ok(rating) => {
                                state.rating_probe = Some((generation, state.playback_generation));
                                ui.set_playing_liked(rating.liked);
                                ui.set_status(if rating.remote_synced {
                                    if rating.liked { "Đã thích bài trên YouTube Music" }
                                    else { "Đã bỏ thích bài trên YouTube Music" }
                                } else if rating.liked {
                                    "Đã thích bài trên Sora PC"
                                } else {
                                    "Đã bỏ thích bài trên Sora PC"
                                }.into());
                            }
                            Err(_) => ui.set_status("Chưa xác nhận được thay đổi trên Sora PC".into()),
                        }
                    }
                }
                Event::Rating(..) | Event::RatingChanged(..) => {}
                Event::DesktopCatalog(generation, Ok(songs)) if generation == state.desktop_generation => {
                    let urls = songs.iter().take(12).map(|song| song.track.thumbnail.clone());
                    request_covers(&mut state, &cover_events, urls);
                    state.desktop_home = songs;
                    catalog_changed = true;
                }
                Event::DesktopCatalog(..) => {}
                Event::Google(generation, update) if generation == state.google_generation => {
                    ui.set_account_busy(false);
                    let mut library_changed = false;
                    match update {
                        AccountUpdate::Status(status) => {
                            ui.set_google_available(status.available);
                            ui.set_pc_authenticated(status.pc_authenticated);
                            match status.account {
                                Some(Ok(name)) => ui.set_google_name(name.into()),
                                Some(Err(ureq::Error::StatusCode(401))) => {
                                    store_google_account(&ui, &mut state, None);
                                    ui.set_account_notice("Phiên Google đã hết hạn. Đăng nhập lại để mở thư viện.".into());
                                    library_changed = true;
                                }
                                _ => {}
                            }
                        }
                        AccountUpdate::Start(Ok(flow)) if google_account::valid_login_url(&flow.authorization_url) => {
                            if google_account::open_browser(&flow.authorization_url).is_ok() {
                                state.google_flow = Some(flow.flow);
                                ui.set_google_confirming(true);
                                ui.set_google_code("".into());
                            } else {
                                ui.set_account_notice("Không mở được trình duyệt để đăng nhập Google.".into());
                            }
                        }
                        AccountUpdate::Start(_) => {
                            ui.set_account_notice("Không bắt đầu được đăng nhập Google. Kiểm tra cấu hình máy chủ Sora.".into());
                        }
                        AccountUpdate::Claim(Ok(account)) => {
                            state.google_flow = None;
                            ui.set_google_confirming(false);
                            ui.set_google_code("".into());
                            let old = state.google_account().cloned();
                            store_google_account(&ui, &mut state, Some(account));
                            if let (Some(old), Some(source)) = (old, state.desktop.clone()) {
                                std::thread::spawn(move || {
                                    let _ = GoogleClient::new(source).logout(&old);
                                });
                            }
                            library_changed = true;
                        }
                        AccountUpdate::Claim(Err(ureq::Error::StatusCode(400))) => {
                            ui.set_account_notice("Mã xác nhận chưa đúng hoặc đã hết hạn.".into());
                        }
                        AccountUpdate::Claim(Err(_)) => {
                            ui.set_account_notice("Không xác nhận được với máy chủ Sora. Thử lại khi có mạng.".into());
                        }
                        AccountUpdate::Logout(Ok(())) => {
                            store_google_account(&ui, &mut state, None);
                            library_changed = true;
                        }
                        AccountUpdate::Logout(Err(_)) => {
                            ui.set_account_notice("Không kết nối được để đăng xuất. Thử lại khi có mạng.".into());
                        }
                    }
                    if library_changed
                        && (matches!(ui.get_page(), 7 | 8)
                            || (ui.get_page() == 3 && matches!(ui.get_settings_return_page(), 7 | 8)))
                        && ui.get_collection_return_page() != 1
                    {
                        if state.library_id.take().is_some() {
                            ui.set_page(7);
                            if let Some(kind) = state.library_kind {
                                ui.set_library_title(kind.title().into());
                            }
                        }
                        fetch_library(&ui, &mut state, &cover_events);
                    }
                }
                Event::Google(..) => {}
                Event::Lyrics(generation, id, lyrics)
                    if generation == state.desktop_generation && !state.settings.offline
                        && state.queue.current().is_some_and(|track| track.id == id) =>
                {
                    match lyrics {
                        Ok(lyrics) if !lyrics.is_empty() => {
                            ui.set_lyrics_status("".into());
                            ui.set_lyrics_retry(false);
                            if state.queue.save_current_lyrics(&id, lyrics) {
                                render_lyrics(&ui, state.queue.current().and_then(|track| track.lyrics.as_ref()));
                                persist_queue(&ui, &state);
                            }
                        }
                        Ok(_) => {
                            ui.set_lyrics_status("Chưa có lời cho bài này".into());
                            ui.set_lyrics_retry(false);
                        }
                        Err(_) => {
                            ui.set_lyrics_status("Không tải được lời bài hát".into());
                            ui.set_lyrics_retry(true);
                        }
                    }
                }
                Event::Lyrics(..) => {}
                Event::Search(generation, result)
                    if generation == state.search_generation.load(Ordering::Relaxed)
                        && !state.settings.offline =>
                {
                    match result {
                        Ok(SearchResults::Songs(songs)) => {
                            let urls = songs
                                .iter()
                                .take(8)
                                .map(|song| song.track.thumbnail.clone());
                            request_covers(&mut state, &cover_events, urls);
                            state.visible = songs;
                            update_catalog_rows(&state, &state.visible, &state.search_rows);
                            ui.set_search_status("".into());
                        }
                        Ok(SearchResults::Collections(items)) => {
                            let urls = items.iter().take(10).map(|item| item.thumbnail.clone());
                            request_covers(&mut state, &cover_events, urls);
                            state.search_collections = items;
                            render_collections(&state, &state.search_collections, &state.search_rows);
                            ui.set_search_status("".into());
                        }
                        Err(error) => ui.set_search_status(
                            format!(
                                "Không tìm được trên {}: {error}",
                                SearchScope::from_ui(ui.get_search_scope()).label()
                            )
                            .into(),
                        ),
                    }
                }
                Event::Search(..) => {}
                Event::SearchRadio(generation, tracks) => {
                    if state.search_radio_generation == Some(generation) {
                        state.search_radio_generation = None;
                        if state.queue.append_recommendations(tracks) {
                            save_queue(&ui, &state);
                        }
                    }
                }
                Event::Library(generation, result)
                    if generation == state.library_generation && !state.settings.offline =>
                {
                    ui.set_library_loading(false);
                    let status = match result {
                        Ok(LibraryContent::Collections(items, authenticated)) => {
                            let urls = items.iter().take(10).map(|item| item.thumbnail.clone());
                            request_covers(&mut state, &cover_events, urls);
                            state.library_collections = items;
                            render_collections(
                                &state,
                                &state.library_collections,
                                &state.collection_rows,
                            );
                            if state.library_collections.is_empty() && !authenticated {
                                "Chưa đăng nhập YouTube Music trên Sora PC".to_owned()
                            } else {
                                String::new()
                            }
                        }
                        Ok(LibraryContent::Tracks {
                            title,
                            subtitle,
                            songs,
                        }) => {
                            let urls = songs
                                .iter()
                                .take(10)
                                .map(|song| song.track.thumbnail.clone());
                            request_covers(&mut state, &cover_events, urls);
                            state.library_songs = songs;
                            ui.set_library_title(title.into());
                            ui.set_library_subtitle(
                                (if subtitle == "Not signed in" {
                                    "Chưa đăng nhập YouTube Music trên Sora PC"
                                } else {
                                    &subtitle
                                })
                                .into(),
                            );
                            catalog_changed = true;
                            String::new()
                        }
                        Err(error) => format!("Không tải được thư viện: {error}"),
                    };
                    ui.set_library_status(status.into());
                }
                Event::Library(..) => {}
                Event::Cover(generation, address, Some(artwork))
                    if generation == state.cover_generation =>
                {
                    state.cover_requests.remove(&address);
                    let pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        artwork.as_raw(),
                        artwork.width(),
                        artwork.height(),
                    );
                    let artwork = slint::Image::from_rgba8(pixels);
                    if address == state.cover_for {
                        ui.set_artwork(artwork.clone());
                        ui.set_has_art(true);
                    }
                    if state.cover_order.len() == 64 {
                        let oldest = state
                            .cover_order
                            .pop_front()
                            .expect("cover order is nonempty");
                        state.covers.remove(&oldest);
                    }
                    state.cover_order.push_back(address.clone());
                    state.covers.insert(address, artwork);
                    covers_changed = true;
                }
                Event::Cover(generation, address, None) if generation == state.cover_generation => {
                    state.cover_requests.remove(&address);
                }
                Event::Cover(..) => {}
                Event::DownloadFinished(id, result) => {
                    state.downloading.remove(&id);
                    catalog_changed = true;
                    match result {
                        Ok(()) => ui.set_status("Đã lưu vào mục Đã tải".into()),
                        Err(error) => ui.set_status(format!("Tải chưa xong: {error}").into()),
                    }
                }
                Event::QueueWriteFailed(error) => {
                    ui.set_status(format!("Không lưu được hàng đợi: {error}").into());
                }
                Event::Listening(stats::Update::Summary(period, summary)) => {
                    if period == ui.get_listening_period() {
                        render_listening(&ui, &mut state, summary);
                    }
                }
                Event::Listening(stats::Update::Cleared(period, summary)) => {
                    if period == ui.get_listening_period() {
                        render_listening(&ui, &mut state, summary);
                    }
                    ui.set_status("Đã xóa thống kê nghe nhạc".into());
                }
                Event::Listening(stats::Update::Error(error)) => {
                    ui.set_listening_notice(format!("Không lưu được thống kê nghe nhạc: {error}").into());
                }
                #[cfg(any(target_os = "android", target_os = "ios"))]
                Event::ImportFinished { saved, existing, unreadable } => {
                    ui.set_importing(false);
                    let status = if saved > 0 && unreadable > 0 {
                        format!("Đã nhập {saved} bài. Không đọc được {unreadable} tệp.")
                    } else if saved > 0 {
                        format!("Đã nhập {saved} bài vào Nhạc trên máy")
                    } else if unreadable > 0 {
                        "Không đọc được tệp nhạc đã chọn".into()
                    } else if existing > 0 {
                        "Tệp đã có trong Nhạc trên máy".into()
                    } else {
                        String::new()
                    };
                    if !status.is_empty() {
                        ui.set_status(status.into());
                    }
                }
            }
        }
        let count = state.downloaded.len();
        for entry in new_downloads.try_iter() {
            if state.saved_ids.insert(entry.track.id.clone()) {
                state.downloaded.push(entry);
            }
        }
        if state.downloaded.len() != count {
            render_downloads(&ui, &mut state);
            if state.settings.offline
                || SearchScope::from_ui(ui.get_search_scope()) == SearchScope::Local
            {
                filter_catalog(&mut state, ui.get_query().as_str());
            }
            catalog_changed = true;
        }
        if covers_changed {
            ui.set_cover_count(state.covers.len() as i32);
            update_download_rows(&state);
            update_recent_rows(&state);
            render_collections(&state, &state.library_collections, &state.collection_rows);
        }
        if catalog_changed || covers_changed {
            refresh_catalog(&ui, &state);
        }
        request_lyrics(&ui, &mut state, &cover_events);
        request_rating(&ui, &mut state, &cover_events);
        for (generation, status) in playback.borrow_mut().drain() {
            if generation != state.playback_generation && !matches!(status, Ok(Update::SleepElapsed { .. })) {
                continue;
            }
            match status {
                Ok(Update::Playing(playing)) => {
                    let just_opened = state.opening && playing;
                    state.opening = false;
                    ui.set_playing(playing);
                    ui.set_status("".into());
                    if just_opened && state.queue.record_current_playback() {
                        update_recent_rows(&state);
                        persist_queue(&ui, &state);
                    }
                    if just_opened
                        && let Some(track) = state.queue.current().cloned()
                        && let Some(recorder) = &mut state.recorder
                    {
                        recorder.start_track(track);
                    } else if !playing && let Some(recorder) = &mut state.recorder {
                        recorder.reset_sample();
                        recorder.flush();
                    }
                }
                Ok(Update::Position {
                    elapsed,
                    duration,
                    playing,
                }) => {
                    let speed = state.settings.speed;
                    if let Some(recorder) = &mut state.recorder
                        && recorder.sample(elapsed.min(duration), playing, speed)
                        && ui.get_page() == 13
                    {
                        recorder.summary(ui.get_listening_period());
                    }
                    ui.set_elapsed(elapsed.min(duration) as f32);
                    ui.set_duration(duration as f32);
                    ui.set_active_lyric(
                        state
                            .queue
                            .current()
                            .and_then(|track| track.lyrics.as_ref())
                            .and_then(|lyrics| lyrics.active_line(f64::from(elapsed) / 1000.0))
                            .map_or(-1, |index| index as i32),
                    );
                    if !playing
                        && ui.get_playing()
                        && duration > 0
                        && elapsed >= duration.saturating_sub(300)
                    {
                        ui.set_playing(false);
                        if let Some(recorder) = &mut state.recorder {
                            recorder.finish_track();
                        }
                        if state.sleep_at_end {
                            state.sleep_at_end = false;
                            state.loaded = false;
                            render_sleep_timer(&ui, &state);
                            ui.set_status("Hẹn giờ tắt nhạc · Đã dừng sau khi hết bài".into());
                        } else if state.sleep_deadline.is_none_or(|deadline| !deadline.remaining(Instant::now()).is_zero())
                            && let Some(index) = state.next_track(&downloads, false)
                        {
                            state.queue.select(index);
                            play(&ui, &mut state, &downloads, &controls);
                        }
                    }
                }
                Ok(Update::SleepElapsed { request, reopen }) if request == state.sleep_request && state.sleep_deadline.is_some() => {
                    state.sleep_deadline = None;
                    if generation == state.playback_generation {
                        state.loaded &= !reopen;
                    } else {
                        let _ = controls.send(Command::Pause);
                    }
                    ui.set_playing(false);
                    if let Some(recorder) = &mut state.recorder {
                        recorder.reset_sample();
                        recorder.flush();
                    }
                    render_sleep_timer(&ui, &state);
                    ui.set_status("Hẹn giờ tắt nhạc · Đã tạm dừng".into());
                }
                Ok(Update::SleepElapsed { .. }) => {}
                Ok(Update::Paused) => ui.set_playing(false),
                Ok(Update::Unchanged) => {}
                Err(error) => {
                    if let Some(recorder) = &mut state.recorder {
                        recorder.finish_track();
                    }
                    state.loaded = false;
                    state.opening = false;
                    ui.set_playing(false);
                    ui.set_status(format!("Không phát được: {error}").into());
                }
            }
        }
    });

    if let Ok(address) = std::fs::read_to_string(data_directory.join("catalog.txt"))
        && !address.trim().is_empty()
    {
        ui.set_catalog_url(address.trim().into());
        ui.invoke_connect(address.trim().into());
    }
    if !ui.get_offline() && !ui.get_desktop_url().trim().is_empty() {
        ui.invoke_connect_desktop(ui.get_desktop_url());
    }
    let result = ui.run();
    if let Some(writer) = state.borrow_mut().queue_writer.take() {
        writer.close().map_err(|_| std::io::Error::other("Không lưu được hàng đợi"))?;
    }
    if let Some(recorder) = state.borrow_mut().recorder.take() {
        recorder.close();
    }
    result?;
    Ok(())
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    let data_directory = app.internal_data_path().expect("app sandbox directory");
    slint::android::init(app).expect("initialize Slint Android backend");
    run(data_directory).expect("run Sora Mobile");
}
