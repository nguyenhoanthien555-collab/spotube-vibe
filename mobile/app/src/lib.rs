mod app_updater;
mod back_bridge;
mod catalog;
mod cover_cache;
mod desktop;
mod google_account;
mod google_oauth;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod import_audio;
mod jam_client;
mod jam_radio;
mod lyrics;
mod pick_avatar;
mod player;
mod sora_cloud;
mod stats;
mod stream_proxy;
mod stream_resolver;
mod voice;
mod youtube;
mod ytm_auth;

use app_updater::UpdateCheckResult;
use catalog::Song;
use cover_cache::{CoverPool, CoverResult};
use desktop::{Collection, DesktopSource, LibraryContent, LibraryKind, PlaylistChange, Rating, RatingChange};
#[cfg(any(target_os = "android", target_os = "ios"))]
use google_account::BrowserReturn;
use google_account::{AccountStatus, GoogleClient, GoogleFlow, GoogleSession};
use player::{Command, DspConfig, Media, RemoteCommand, Update};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use sora_mobile_core::{
    downloads::{AudioFormat, DownloadedTrack, Downloads, PlaybackSource},
    jam,
    library::{OnDeviceLibrary, SavedCollection},
    listening::{History, Summary as ListeningSummary},
    lyrics::{Lyrics, TRANSLATION_LINE_LIMIT, TranslationMode},
    mood_flow,
    queue::{Next, Previous, Queue, QueueWriter, Repeat, Track},
    settings::{Settings, preset_bands},
    sleep::SleepDeadline,
};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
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

thread_local! {
    static UI_PLAYBACK_WAKE: RefCell<Option<Rc<dyn Fn()>>> = RefCell::new(None);
}

struct AnimeSpec {
    id: &'static str,
    name: &'static str,
    collection: &'static str,
    accent: &'static str,
    accent2: &'static str,
    bg_tint: &'static str,
}

const ANIME_PRESETS: &[AnimeSpec] = &[
    AnimeSpec { id: "1b1EyjUuzWj2UeFUV2bWddKNByolfvGxe", name: "Melu-chan", collection: "Halloween 49th", accent: "#ed82bd", accent2: "#eb8888", bg_tint: "#1a1317" },
    AnimeSpec { id: "1Fdv6BVbBUiOQKFIiKwIIwQpYFIrIM5Uv", name: "Kourihase", collection: "Halloween 49th", accent: "#ed79b6", accent2: "#8d7feb", bg_tint: "#1a1316" },
    AnimeSpec { id: "1f1lv28WWHZZA_wBNVgCvjWR1oCYq7i9R", name: "Dreamxiety", collection: "Halloween 49th", accent: "#ed9482", accent2: "#88ebb9", bg_tint: "#1a1413" },
    AnimeSpec { id: "1mkhW-lK8bsYMqNKSbtbCA4L-JsI6Bw9s", name: "Partyu", collection: "Halloween 49th", accent: "#82eddc", accent2: "#c2eb88", bg_tint: "#131a19" },
    AnimeSpec { id: "1h-5RDtTB1YMhu1OWQKoXJuX7nSP5j6ND", name: "Porukana", collection: "Halloween 49th", accent: "#8294ed", accent2: "#88cdeb", bg_tint: "#13141a" },
    AnimeSpec { id: "1CocdpLtrtGHKfSBhLBpZyLdyMkj-GonI", name: "Senkoru", collection: "Halloween 49th", accent: "#edb67b", accent2: "#e2eb88", bg_tint: "#1a1613" },
    AnimeSpec { id: "1Od-yLkoqLxZcjulgEDbnFuFE3AQjS5wb", name: "Triantafyllia", collection: "Halloween 49th", accent: "#8299ed", accent2: "#b688eb", bg_tint: "#13151a" },
    AnimeSpec { id: "1XDa5D93OabCec5BtBV7F5p6wb3ZK-eWI", name: "XETTE", collection: "Halloween 49th", accent: "#e177ed", accent2: "#eb5fa5", bg_tint: "#19131a" },
    AnimeSpec { id: "1hzKFEnCzB7wDALUiuzIJaREOXWInVIYo", name: "Outer Worlds", collection: "Outer Worlds 48th", accent: "#6db5ed", accent2: "#9988eb", bg_tint: "#12161a" },
    AnimeSpec { id: "1V9leMTdWy_r_bBchgPBlwOHDLVY_0WQ2", name: "hurbruh", collection: "Outer Worlds 48th", accent: "#75aced", accent2: "#88ebba", bg_tint: "#12161a" },
    AnimeSpec { id: "1VFTTwRJAJxm1czYzPfr5h9R10ZSctM8k", name: "Pyo Winter", collection: "Winter 46th", accent: "#5ceda9", accent2: "#eb6a80", bg_tint: "#111a15" },
    AnimeSpec { id: "1MErC4ePhuORlhGavdvK4ewL6nAlL2AHf", name: "YumiJi Spring", collection: "Spring 47th", accent: "#829eed", accent2: "#ebbc88", bg_tint: "#13151a" },
];

fn anime_thumb_url(id: &str, sz: u32) -> String {
    format!("https://drive.google.com/thumbnail?id={id}&sz=w{sz}")
}

fn parse_hex_color(hex: &str) -> slint::Color {
    let clean = hex.trim().trim_start_matches('#');
    if clean.is_ascii()
        && clean.len() >= 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        )
    {
        return slint::Color::from_rgb_u8(r, g, b);
    }
    slint::Color::from_rgb_u8(38, 56, 72)
}

#[derive(Default)]
struct State {
    data_dir: PathBuf,
    catalog: Vec<Song>,
    ytm_home: Vec<Song>,
    ytm_featured: Vec<Collection>,
    personalized_home: Vec<Song>,
    featured_collections: Vec<Collection>,
    combined_home: Vec<Song>,
    desktop: Option<DesktopSource>,
    google: Option<GoogleSession>,
    google_path: PathBuf,
    google_flow: Option<String>,
    google_generation: u64,
    ytm_session: Option<ytm_auth::YtmSession>,
    ytm_session_path: PathBuf,
    sora_config: sora_cloud::SoraCloudConfig,
    sora_session: Option<sora_cloud::SoraAccountSession>,
    sora_session_path: PathBuf,
    sora_last_synced: i64,
    sora_local_dirty_at: Option<Instant>,
    sora_local_updated_at: i64,
    sora_sync_inflight: bool,
    sora_generation: u64,
    sora_suppress_dirty: bool,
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
    library_meta: Option<SavedCollection>,
    library_generation: u64,
    home_rows: Rc<VecModel<SongRow>>,
    featured_rows: Rc<VecModel<SongRow>>,
    search_rows: Rc<VecModel<SongRow>>,
    download_rows: Rc<VecModel<SongRow>>,
    local_rows: Rc<VecModel<SongRow>>,
    recent_rows: Rc<VecModel<SongRow>>,
    queue_rows: Rc<VecModel<SongRow>>,
    library_rows: Rc<VecModel<SongRow>>,
    collection_rows: Rc<VecModel<SongRow>>,
    anime_rows: Rc<VecModel<AnimeThemeItem>>,
    downloaded: Vec<DownloadedTrack>,
    saved_ids: HashSet<String>,
    downloading: HashSet<String>,
    queue: Queue,
    queue_writer: Option<QueueWriter>,
    recorder: Option<stats::Recorder>,
    listening_tracks: Vec<Track>,
    settings: Settings,
    settings_path: PathBuf,
    library: OnDeviceLibrary,
    library_path: PathBuf,
    loaded: bool,
    opening: bool,
    streaming: bool,
    playing_active: bool,
    playback_retried: bool,
    last_elapsed_ms: u32,
    pending_seek_ms: u32,
    mid_song_retries: u8,
    opening_since: Option<Instant>,
    stream_freshness: player::Player,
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
    cover_backdrops: HashMap<String, slint::Image>,
    cover_ambients: HashMap<String, (u8, u8, u8)>,
    cover_order: VecDeque<String>,
    cover_generation: u64,
    cover_pool: Option<CoverPool>,
    cover_tx: Option<mpsc::Sender<CoverResult>>,
    cover_rx: Option<mpsc::Receiver<CoverResult>>,
    catalog_generation: u64,
    desktop_generation: u64,
    search_generation: Arc<AtomicU64>,
    lyrics_attempt: Option<(u64, String)>,
    lyrics_sync_upgraded: HashSet<String>,
    lyrics_overrides: lyrics::LyricsOverrides,
    lyrics_overrides_path: PathBuf,
    lyric_search_results: Vec<lyrics::LyricCandidate>,
    lyric_search_rows: Rc<VecModel<SongRow>>,
    lyric_search_gen: u64,
    home_cache_path: PathBuf,
    last_service_progress_ms: u32,
    covers_dirty: bool,
    translation_attempt: Option<(u64, u64, TranslationMode)>,
    last_synced_page: i32,
    last_synced_playback: u64,
    last_synced_desktop: u64,
    update_info: Option<UpdateCheckResult>,
    downloaded_apk: Option<PathBuf>,
    anime_previews_loaded: bool,
    // Sora Jam runtime state
    jam_tx: Option<mpsc::Sender<JamCmd>>,
    jam_room: Option<jam::JamRoom>,
    jam_self_uid: String,
    jam_identity_label: String,
    jam_clock_offset_ms: i64,
    jam_rtt_ms: u64,
    jam_applied_track_id: String,
    jam_applied_is_playing: bool,
    jam_last_drift_seek_at: Option<Instant>,
    jam_last_speed_factor: f32,
    jam_lyric_offset_ms: i32,
    jam_prebuffered_id: String,
    jam_prebuffered_lyrics: HashMap<String, Lyrics>,
    jam_reported_epoch: String,
    jam_reported_status: String,
    jam_hold_paused_epoch: String,
    jam_scheduled_epoch: String,
    jam_scheduled_start_at: Option<Instant>,
    jam_failed_track_id: String,
    jam_prewarm_sig: String,
    jam_locked_ticks: u32,
    jam_suppress_broadcast_until: Option<Instant>,
    jam_last_pll_at: Option<Instant>,
    jam_audio_offset_ms: i32,
    jam_reactions_model: Rc<VecModel<FloatingReactionItem>>,
    jam_active_reactions: Vec<ActiveFloatingReaction>,
    jam_messages: Vec<jam::JamChatMessage>,
    jam_voice_peers: Vec<jam::JamVoicePeer>,
    jam_seen_chat_ids: HashSet<String>,
    jam_chat_unread: i32,
    jam_chat_tab_hidden: bool,
    jam_in_voice: bool,
    jam_voice_connecting: bool,
    jam_voice_muted: bool,
    jam_voice_deafened: bool,
    jam_voice_duck_off: bool,
    jam_voice_ducked: bool,
    jam_voice_speaking: bool,
    jam_voice_session_id: String,
    jam_voice_status: String,
    jam_radio_busy: bool,
    jam_notice_set_at: Option<Instant>,
    nav_history: Vec<i32>,
    cached_avatar_uri: String,
    cached_avatar_img: Option<slint::Image>,
    // Mood Flow & Taste Picker draft state
    mood_loading_id: String,
    taste_draft_genres: [bool; 9],
    taste_draft_explore: u8,
    last_seen_status: String,
    status_expires_at: Option<Instant>,
}

#[derive(Clone)]
struct ActiveFloatingReaction {
    emoji: String,
    sender_name: String,
    role_color: slint::Color,
    x_frac: f32,
    started: Instant,
    duration_ms: f32,
}

enum JamCmd {
    CreateRoom {
        identity: Option<jam_client::JamIdentity>,
        refresh_sora: Option<(sora_cloud::SoraCloudConfig, sora_cloud::SoraAccountSession)>,
        room_name: String,
        nickname: String,
    },
    JoinRoom {
        identity: Option<jam_client::JamIdentity>,
        refresh_sora: Option<(sora_cloud::SoraCloudConfig, sora_cloud::SoraAccountSession)>,
        room_code: String,
        nickname: String,
    },
    LeaveRoom,
    SendReaction(String),
    AdjustLyricOffset(i32),
    AddCurrentTrack(Track),
    AddRadio {
        seed: Option<Track>,
        taste: mood_flow::TasteProfile,
        history: History,
        liked: Vec<Track>,
        recent: Vec<Track>,
    },
    ClearQueue,
    SyncProfile {
        display_name: String,
        avatar: String,
    },
    PlayQueueItem(String),
    RemoveQueueItem(String),
    CycleMemberRole(String),
    KickMember(String),
    SaveRole {
        role_id: String,
        name: String,
        color: String,
        perms: jam::JamPermissions,
    },
    DeleteRole(String),
    UpdatePlayback {
        track: Option<Track>,
        is_playing: bool,
        position_ms: u64,
        captured_local_ms: i64,
    },
    SendChat {
        text: String,
        role_name: String,
        role_color: String,
    },
    DeleteChat(String),
    JoinVoice {
        session_id: String,
        muted: bool,
        deafened: bool,
        role_name: String,
        role_color: String,
    },
    LeaveVoice,
    UpdateVoiceState {
        muted: bool,
        deafened: bool,
        speaking: bool,
        role_name: String,
        role_color: String,
    },
    SendVoiceSignal {
        to_uid: String,
        session_id: String,
        kind: String,
        sdp: String,
    },
    ReportSyncReady {
        epoch: String,
        status: String,
        resolved_track_id: String,
    },
}

impl State {
    fn dsp_config(&self) -> DspConfig {
        DspConfig {
            eq_bands: self.settings.eq_bands,
            bass_boost: self.settings.bass_boost,
            reverb: self.settings.reverb,
            normalize: self.settings.normalize,
            crossfade_sec: self.settings.crossfade_sec,
        }
    }

    fn saved_tracks(&self, local: bool) -> impl Iterator<Item = &DownloadedTrack> {
        self.downloaded.iter().filter(move |entry| (entry.track.source == "local") == local)
    }

    fn google_account(&self) -> Option<&GoogleSession> {
        let source = self.desktop.as_ref()?;
        self.google
            .as_ref()
            .filter(|account| account.for_source(source))
    }

    fn rebuild_combined_home(&mut self) {
        let mut seen = HashSet::new();
        let mut out = Vec::new();

        if ytm_auth::is_authenticated() && !self.ytm_home.is_empty() {
            for song in self.ytm_home.iter().cloned() {
                if seen.insert(song.track.id.clone()) {
                    out.push(song);
                }
            }
        } else if !self.library.home_picks.is_empty() || !self.personalized_home.is_empty() {
            // Interleave/prepend fresh account-seeded picks with PC's exact synced YouTube Music Home.
            for song in self.personalized_home.iter().cloned() {
                if seen.insert(song.track.id.clone()) {
                    out.push(song);
                }
            }
            for track in &self.library.home_picks {
                if let Some(song) = home_song_from_track(track)
                    && seen.insert(song.track.id.clone())
                {
                    out.push(song);
                }
            }
            if out.len() < 14 {
                for track in self.library.liked.iter().take(10) {
                    if let Some(song) = home_song_from_track(track)
                        && seen.insert(song.track.id.clone())
                    {
                        out.push(song);
                    }
                }
            }
        } else if self.sora_session.is_some()
            && (!self.library.liked.is_empty() || !self.queue.recent().is_empty())
        {
            for track in self.library.liked.iter().chain(self.queue.recent().iter()) {
                if let Some(song) = home_song_from_track(track)
                    && seen.insert(song.track.id.clone())
                {
                    out.push(song);
                }
            }
        } else {
            let source_iter: Box<dyn Iterator<Item = &Song>> = if !self.ytm_home.is_empty() {
                Box::new(self.ytm_home.iter())
            } else {
                Box::new(self.catalog.iter())
            };
            for song in source_iter.cloned() {
                if seen.insert(song.track.id.clone()) {
                    out.push(song);
                }
            }
        }
        self.combined_home = out;

        let mut seen_cols = HashSet::new();
        let mut cols = Vec::new();
        let mut push_col = |col: Collection| {
            if !col.id.is_empty() && seen_cols.insert(col.id.clone()) {
                cols.push(col);
            }
        };
        if ytm_auth::is_authenticated() && !self.ytm_featured.is_empty() {
            for col in self.ytm_featured.iter().cloned() {
                push_col(col);
            }
        } else if !self.library.home_featured.is_empty() || !self.library.saved_albums.is_empty() {
            for item in self
                .library
                .home_featured
                .iter()
                .chain(self.library.saved_albums.iter())
            {
                push_col(Collection {
                    id: item.id.clone(),
                    title: item.title.clone(),
                    subtitle: item.subtitle.clone(),
                    thumbnail: item.thumbnail.clone(),
                });
            }
        } else if self.sora_session.is_some() && !self.library.playlists.is_empty() {
            for pl in &self.library.playlists {
                let thumb = pl
                    .tracks
                    .first()
                    .map(|t| t.thumbnail.clone())
                    .unwrap_or_default();
                push_col(Collection {
                    id: pl.id.clone(),
                    title: pl.title.clone(),
                    subtitle: format!("{} bài hát", pl.tracks.len()),
                    thumbnail: thumb,
                });
            }
        } else {
            for col in self.ytm_featured.iter().cloned() {
                push_col(col);
            }
        }
        // Deduplicate featured shelf against top 6 quick-pick titles so Home doesn't repeat cards.
        let top_titles: HashSet<String> = self
            .combined_home
            .iter()
            .take(6)
            .map(|s| s.track.title.trim().to_lowercase())
            .collect();
        let filtered: Vec<Collection> = cols
            .iter()
            .filter(|c| !top_titles.contains(&c.title.trim().to_lowercase()))
            .cloned()
            .collect();
        self.featured_collections = if filtered.len() >= 2 { filtered } else { cols };
    }

    fn home(&self) -> &[Song] {
        &self.combined_home
    }

    fn song(&self, id: &str) -> Option<Song> {
        self.desktop_home
            .iter()
            .chain(&self.visible)
            .chain(&self.library_songs)
            .chain(&self.combined_home)
            .chain(&self.personalized_home)
            .chain(&self.ytm_home)
            .chain(&self.catalog)
            .chain(catalog::builtin())
            .find(|song| song.track.id == id && song.stream_url.scheme() != "file")
            .cloned()
            .or_else(|| {
                let track = self
                    .queue
                    .tracks()
                    .iter()
                    .chain(self.queue.recent())
                    .chain(&self.library.liked)
                    .chain(self.library.playlists.iter().flat_map(|p| p.tracks.iter()))
                    .find(|track| track.id == id)?
                    .clone();
                if track.source == "sora-pc"
                    && let Some(desktop) = self.desktop.as_ref()
                    && let Some(song) = desktop.song(track.clone())
                {
                    return Some(song);
                }
                if stream_resolver::valid_video_id(&track.id) {
                    let url = url::Url::parse(&format!("https://music.youtube.com/watch?v={}", track.id)).ok()?;
                    let mut yt_track = track;
                    if yt_track.source.is_empty() {
                        yt_track.source = "ytm-direct".into();
                    }
                    return Some(Song {
                        track: yt_track,
                        download_url: Some(url.clone()),
                        stream_url: url,
                        format: None,
                    });
                }
                None
            })
    }

    fn can_replay(&self, track: &Track) -> bool {
        self.saved_ids.contains(&track.id)
            || (!self.settings.offline
                && (stream_resolver::valid_video_id(&track.id) || self.song(&track.id).is_some()))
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
        } else if (has_url || stream_resolver::valid_video_id(id)) && !self.settings.offline {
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
                // For online YouTube tracks, avoid dumping unrelated Home feed songs into the queue;
                // real filtered radio tracks are prefetched via `request_search_radio`.
                if !self.settings.offline && stream_resolver::valid_video_id(&current.id) {
                    return None;
                }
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
    YtmHome(u64, bool, Result<youtube::HomeFeed, String>),
    #[allow(dead_code)]
    StreamResolved(u64, String, bool, Result<stream_resolver::ResolvedStream, String>),
    DesktopConnection(u64, Result<Option<DesktopSource>, String>),
    DesktopCatalog(u64, Result<Vec<Song>, String>),
    #[allow(dead_code)]
    PlaylistAccess(u64, bool),
    PlaylistChoices(u64, Result<Vec<Collection>, String>),
    PlaylistChanged(u64, u64, i32, Result<(), ureq::Error>),
    Rating(u64, u64, Option<Rating>),
    #[allow(dead_code)]
    RatingChanged(u64, String, Result<RatingChange, ureq::Error>),
    Search(u64, Result<SearchResults, String>),
    SearchRadio(u64, Vec<Track>),
    Library(u64, Result<LibraryContent, String>),
    #[allow(dead_code)]
    Google(u64, AccountUpdate),
    YtmAccount(u64, Result<(String, String), String>),
    YtmRated(String, bool, Result<(), String>),
    SoraAuthDone(u64, Result<sora_cloud::SoraAccountSession, String>, &'static str),
    SoraResetSent(Result<(), String>),
    SoraRenamed(u64, Result<sora_cloud::SoraAccountSession, String>),
    SoraDeleted(u64, Result<(), String>),
    SoraSynced(u64, Result<(sora_cloud::SoraAccountSession, sora_cloud::SyncResult), String>),
    Lyrics(u64, String, Result<Lyrics, String>),
    LyricSearchDone(u64, Result<Vec<lyrics::LyricCandidate>, String>),
    NextStreamReady(String, String, Option<String>),
    Translation(u64, u64, TranslationMode, Result<Vec<String>, String>),
    DownloadFinished(String, Result<(), String>),
    QueueWriteFailed(String),
    Listening(stats::Update),
    UpdateChecked(Result<UpdateCheckResult, String>),
    UpdateProgress(u8),
    UpdateDownloaded(Result<PathBuf, String>),
    JamBusy(bool),
    JamNotice(String),
    JamRoomUpdated {
        room: jam::JamRoom,
        self_uid: String,
        clock_offset_ms: i64,
        rtt_ms: u64,
        new_reactions: Vec<jam::JamReaction>,
        identity_label: String,
    },
    JamKicked(String),
    JamLeft,
    JamRadioDone {
        added: usize,
        notice: String,
    },
    AvatarPicked(String),
    JamNextLyricsReady(String, Lyrics),
    JamSoraRefreshed(sora_cloud::SoraAccountSession),
    JamChatUpdated(Vec<jam::JamChatMessage>),
    JamVoiceUpdated {
        peers: Vec<jam::JamVoicePeer>,
        signals: Vec<jam::JamVoiceSignal>,
    },
    JamVoiceJoined(String),
    JamVoiceLeft,
    MoodFlowReady {
        mood_id: String,
        mood_label: String,
        tracks: Vec<Track>,
        auto_sleep_minutes: Option<u32>,
    },
    #[cfg(any(target_os = "android", target_os = "ios"))]
    ImportFinished { saved: usize, existing: usize, unreadable: usize },
}

enum SearchResults {
    Songs(Vec<Song>),
    Collections(Vec<Collection>),
}

#[allow(dead_code)]
enum AccountUpdate {
    Status(AccountStatus),
    Start(Result<GoogleFlow, ureq::Error>),
    Claim(Result<GoogleSession, ureq::Error>),
    Logout(Result<(), ureq::Error>),
}

fn sync_hub_counts(ui: &SoraWindow, state: &State) {
    ui.set_hub_playlists_count(state.library.playlists.len() as i32);
    ui.set_hub_liked_count(state.library.liked.len() as i32);
    ui.set_hub_albums_count(state.library.saved_albums.len() as i32);
    ui.set_hub_artists_count(state.library.saved_artists.len() as i32);
}

fn sync_dsp_ui(ui: &SoraWindow, settings: &Settings) {
    ui.set_eq_preset(settings.eq_preset.as_str().into());
    let bands: Vec<i32> = settings.eq_bands.iter().map(|&v| i32::from(v)).collect();
    ui.set_eq_bands(ModelRc::new(VecModel::from(bands)));
    ui.set_bass_boost(i32::from(settings.bass_boost));
    ui.set_reverb(i32::from(settings.reverb));
    ui.set_crossfade_sec(i32::from(settings.crossfade_sec));
    ui.set_normalize(settings.normalize);
    ui.set_visualizer_mode(settings.visualizer_mode.as_str().into());
}

fn sync_search_history_ui(ui: &SoraWindow, settings: &Settings) {
    let items: Vec<slint::SharedString> = settings
        .search_history
        .iter()
        .map(|s| slint::SharedString::from(s.as_str()))
        .collect();
    ui.set_search_history(ModelRc::new(VecModel::from(items)));
}

fn now_unix_i64() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn mark_sora_dirty(state: &mut State) {
    if state.sora_suppress_dirty {
        return;
    }
    state.sora_local_updated_at = now_unix_i64();
    if state.sora_session.is_some() && !state.settings.offline {
        state.sora_local_dirty_at = Some(Instant::now());
    }
}

fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u32> {
        match b {
            b'A'..=b'Z' => Some((b - b'A') as u32),
            b'a'..=b'z' => Some((b - b'a' + 26) as u32),
            b'0'..=b'9' => Some((b - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in bytes.chunks_exact(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let c = if chunk[2] == b'=' { None } else { Some(val(chunk[2])?) };
        let d = if chunk[3] == b'=' { None } else { Some(val(chunk[3])?) };
        let triple = (a << 18) | (b << 12) | (c.unwrap_or(0) << 6) | d.unwrap_or(0);
        out.push(((triple >> 16) & 0xff) as u8);
        if c.is_some() {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if d.is_some() {
            out.push((triple & 0xff) as u8);
        }
    }
    Some(out)
}

fn decode_avatar_image(data_uri: &str) -> Option<slint::Image> {
    let trimmed = data_uri.trim();
    let b64 = trimmed
        .strip_prefix("data:image/jpeg;base64,")
        .or_else(|| trimmed.strip_prefix("data:image/png;base64,"))
        .or_else(|| trimmed.strip_prefix("data:image/webp;base64,"))?;
    let bytes = decode_base64_bytes(b64)?;
    let img = image::load_from_memory(&bytes).ok()?.into_rgba8();
    let (w, h) = (img.width(), img.height());
    let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    buf.make_mut_bytes().copy_from_slice(img.as_raw());
    Some(slint::Image::from_rgba8(buf))
}

fn sync_avatar_ui(ui: &SoraWindow, state: &mut State) {
    let raw = state.settings.profile_avatar.clone();
    if raw != state.cached_avatar_uri {
        state.cached_avatar_uri = raw.clone();
        state.cached_avatar_img = if raw.is_empty() {
            None
        } else {
            decode_avatar_image(&raw)
        };
    }
    if let Some(img) = state.cached_avatar_img.clone() {
        ui.set_sora_avatar_image(img);
        ui.set_sora_has_avatar(true);
    } else {
        ui.set_sora_avatar_image(slint::Image::default());
        ui.set_sora_has_avatar(false);
    }
}

fn sync_sora_account_ui(ui: &SoraWindow, state: &State) {
    if let Some(session) = &state.sora_session {
        ui.set_sora_signed_in(true);
        ui.set_sora_display_name(session.display_name.as_str().into());
        ui.set_sora_email(session.email.as_str().into());
        ui.set_sora_provider(session.provider.as_str().into());
        ui.set_sora_initial(session.initial().into());
        let status = if state.sora_sync_inflight {
            "Đang đồng bộ Sora Cloud…".to_owned()
        } else if state.sora_last_synced > 0 {
            format!(
                "Đã đồng bộ · {} bài thích · {} playlist",
                state.library.liked.len(),
                state.library.playlists.len()
            )
        } else {
            format!(
                "Sẵn sàng đồng bộ · {} bài thích · {} playlist",
                state.library.liked.len(),
                state.library.playlists.len()
            )
        };
        ui.set_sora_sync_status(status.into());
    } else {
        ui.set_sora_signed_in(false);
        ui.set_sora_display_name("".into());
        ui.set_sora_email("".into());
        ui.set_sora_provider("".into());
        ui.set_sora_initial("S".into());
        ui.set_sora_sync_status("".into());
    }
}

fn store_sora_session(
    ui: &SoraWindow,
    state: &mut State,
    session: Option<sora_cloud::SoraAccountSession>,
) {
    if let Err(err) = sora_cloud::SoraAccountSession::save(&state.sora_session_path, session.as_ref()) {
        ui.set_sora_notice(format!("Không lưu được phiên tài khoản Sora: {err}").into());
    }
    state.sora_session = session;
    sync_sora_account_ui(ui, state);
}

fn trigger_sora_sync(
    ui: &SoraWindow,
    state: &mut State,
    events: &mpsc::Sender<Event>,
) {
    if state.sora_sync_inflight || state.settings.offline {
        return;
    }
    let Some(mut session) = state.sora_session.clone() else {
        return;
    };
    state.sora_sync_inflight = true;
    state.sora_local_dirty_at = None;
    sync_sora_account_ui(ui, state);

    let cfg = state.sora_config.clone();
    let generation = state.sora_generation;
    let mut local_library = state.library.clone();
    let mut local_recent = state.queue.recent().to_vec();
    let sessions = state
        .recorder
        .as_ref()
        .map(|r| r.snapshot_sessions())
        .unwrap_or_default();
    let mut local_history = History::default();
    local_history.replace_sessions(sessions);
    let mut local_settings = state.settings.clone();
    let mut local_endless = state.queue.endless_playback();
    let local_updated_at = state.sora_local_updated_at;
    let events = events.clone();

    std::thread::Builder::new()
        .name("sora-cloud-sync".into())
        .spawn(move || {
            let res = sora_cloud::sync_account_data(
                &cfg,
                &mut session,
                &mut local_library,
                &mut local_recent,
                &mut local_history,
                &mut local_settings,
                &mut local_endless,
                local_updated_at,
            )
            .map(|sync_res| (session, sync_res));
            let _ = events.send(Event::SoraSynced(generation, res));
        })
        .ok();
}

fn process_google_oauth_event(
    ui: &SoraWindow,
    state: &mut State,
    events: &mpsc::Sender<Event>,
) {
    let Some(event) = google_oauth::take_oauth_event() else {
        return;
    };
    match event {
        Ok(payload) => {
            state.sora_generation += 1;
            let generation = state.sora_generation;
            let cfg = state.sora_config.clone();
            let events = events.clone();
            ui.set_sora_google_busy(true);
            ui.set_sora_notice("Đang xác thực tài khoản Google với Sora Cloud…".into());
            std::thread::Builder::new()
                .name("sora-google-idp".into())
                .spawn(move || {
                    let res = google_oauth::exchange_code_for_google_tokens(
                        &payload.client_id,
                        &payload.code,
                        &payload.code_verifier,
                        &payload.redirect_uri,
                    )
                    .and_then(|tokens| {
                        let id_tok = (!tokens.id_token.is_empty()).then_some(tokens.id_token.as_str());
                        let acc_tok = (!tokens.access_token.is_empty()).then_some(tokens.access_token.as_str());
                        sora_cloud::sign_in_google_tokens(&cfg, id_tok, acc_tok)
                    });
                    let _ = events.send(Event::SoraAuthDone(generation, res, "google"));
                })
                .ok();
        }
        Err(err) => {
            ui.set_sora_google_busy(false);
            ui.set_sora_notice(err.into());
        }
    }
}

fn apply_remote_sync(
    ui: &SoraWindow,
    state: &mut State,
    result: sora_cloud::SyncResult,
    controls: &mpsc::Sender<Command>,
    events: &mpsc::Sender<Event>,
) {
    state.library.liked = result.library.liked;
    state.library.playlists = result.library.playlists;
    state.library.saved_albums = result.library.saved_albums;
    state.library.saved_artists = result.library.saved_artists;
    state.library.home_picks = result.library.home_picks;
    state.library.home_featured = result.library.home_featured;
    state.library.home_updated_at = result.library.home_updated_at;
    if let Err(error) = state.library.save(&state.library_path) {
        ui.set_status(format!("Không lưu được thư viện: {error}").into());
    }
    sync_hub_counts(ui, state);
    state.rebuild_combined_home();
    let home_urls: Vec<_> = state
        .combined_home
        .iter()
        .take(16)
        .map(|s| s.track.thumbnail.clone())
        .chain(state.featured_collections.iter().take(12).map(|c| c.thumbnail.clone()))
        .collect();
    if !home_urls.is_empty() {
        save_home_cache(&state.home_cache_path, &state.combined_home, &state.featured_collections);
        request_covers(state, home_urls);
    }
    refresh_catalog(ui, state);
    if !state.settings.offline
        && !ytm_auth::is_authenticated()
        && state.library.home_picks.is_empty()
        && state.personalized_home.is_empty()
    {
        let seeds = account_seed_ids(state, false);
        if !seeds.is_empty() {
            let generation = state.catalog_generation;
            let ev = events.clone();
            std::thread::spawn(move || {
                let picks = youtube::personalized_home_feed(&seeds, 18);
                if !picks.is_empty() {
                    let feed = youtube::HomeFeed { quick_picks: picks, featured: Vec::new() };
                    let _ = ev.send(Event::YtmHome(generation, true, Ok(feed)));
                }
            });
        }
    }

    let endless_changed = state.queue.endless_playback() != result.settings.endless;
    state.queue.replace_recent(result.history.recent);
    state.queue.set_endless_playback(result.settings.endless);
    update_recent_rows(state);
    if endless_changed {
        render_queue(ui, state);
    }
    persist_queue(ui, state);

    if let Some(recorder) = &mut state.recorder {
        recorder.merge_remote(ui.get_listening_period(), result.history.sessions);
    }

    state.sora_suppress_dirty = true;
    state.settings.theme = result.settings.theme.clone();
    let theme = ui.global::<Theme>();
    if let Some(preset) = theme
        .get_presets()
        .iter()
        .find(|preset| preset.id.as_str() == state.settings.theme)
    {
        theme.set_selected(preset.index);
    }
    state.settings.eq_preset = result.settings.eq_preset;
    state.settings.eq_bands = result.settings.eq_bands;
    state.settings.bass_boost = result.settings.bass_boost;
    state.settings.reverb = result.settings.reverb;
    state.settings.crossfade_sec = result.settings.crossfade_sec;
    state.settings.normalize = result.settings.normalize;
    state.settings.visualizer_mode = result.settings.visualizer_mode;
    sync_dsp_ui(ui, &state.settings);
    let _ = controls.send(Command::SetDsp(state.dsp_config()));

    if state.settings.anime_wallpaper != result.settings.anime_wallpaper {
        apply_anime_wallpaper(ui, state, &result.settings.anime_wallpaper);
    }

    state.settings.speed = result.settings.speed;
    ui.set_speed(i32::from(state.settings.speed));
    let _ = controls.send(Command::SetSpeed(f32::from(state.settings.speed) / 100.0));

    if state.settings.lyrics_translation != result.settings.lyrics_translation {
        state.settings.lyrics_translation = result.settings.lyrics_translation;
        state.translation_attempt = None;
        ui.set_lyric_language(state.settings.lyrics_translation.index());
        render_translation(ui, state);
    }

    state.settings.search_history = result.settings.search_history;
    sync_search_history_ui(ui, &state.settings);
    state.settings.taste_genres = mood_flow::sanitize_genre_ids(&result.settings.taste_genres);
    state.settings.taste_explore = result.settings.taste_explore.min(100);
    sync_taste_ui(ui, state);
    save_settings(ui, state);
    state.sora_suppress_dirty = false;

    state.sora_last_synced = result.synced_at_unix;
    ui.set_playing_liked(state.queue.current().is_some_and(|t| state.library.is_liked(&t.id)));
    if matches!(ui.get_page(), 7 | 8) {
        fetch_library(ui, state, events);
    }
    sync_sora_account_ui(ui, state);
}

fn compute_active_lyric_idx(state: &State, elapsed_ms: u32) -> i32 {
    let room_offset_secs = if state.jam_room.is_some() {
        f64::from(state.jam_lyric_offset_ms) / 1000.0
    } else {
        0.0
    };
    state
        .queue
        .current()
        .and_then(|track| track.lyrics.as_ref())
        .filter(|l| !l.synced.is_empty())
        .map_or(-1, |lyrics| {
            lyrics
                .active_line(f64::from(elapsed_ms) / 1000.0 + room_offset_secs)
                .unwrap_or(0) as i32
        })
}

fn fmt_mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

fn refresh_storage_ui(ui: &SoraWindow, state: &State) {
    let stats = cover_cache::storage_breakdown(&state.data_dir);
    let total = stats
        .covers_bytes
        .saturating_add(stats.audio_cache_bytes)
        .saturating_add(stats.downloads_bytes)
        .max(1) as f32;
    ui.set_storage_covers_label(fmt_mb(stats.covers_bytes).into());
    ui.set_storage_audio_label(fmt_mb(stats.audio_cache_bytes).into());
    ui.set_storage_downloads_label(fmt_mb(stats.downloads_bytes).into());
    ui.set_storage_ceiling_label(format!("{} MB", stats.ceiling_bytes / (1024 * 1024)).into());
    ui.set_storage_covers_ratio(stats.covers_bytes as f32 / total);
    ui.set_storage_audio_ratio(stats.audio_cache_bytes as f32 / total);
    ui.set_storage_downloads_ratio(stats.downloads_bytes as f32 / total);
    ui.set_storage_has_trim(stats.covers_bytes > 0 || stats.audio_cache_bytes > 0);
}

fn taste_summary_text(settings: &Settings) -> String {
    let cleaned = mood_flow::sanitize_genre_ids(&settings.taste_genres);
    let explore = settings.taste_explore.min(100);
    if cleaned.is_empty() {
        format!("Chưa chọn thể loại · Khám phá {explore}%")
    } else {
        let names: Vec<&'static str> = cleaned
            .iter()
            .filter_map(|id| mood_flow::GenreId::parse(id).map(mood_flow::GenreId::label))
            .collect();
        let preview = if names.len() > 3 {
            format!("{} +{}", names[..3].join(", "), names.len() - 3)
        } else {
            names.join(", ")
        };
        format!("{preview} · Khám phá {explore}%")
    }
}

fn sync_taste_ui(ui: &SoraWindow, state: &mut State) {
    let cleaned = mood_flow::sanitize_genre_ids(&state.settings.taste_genres);
    let mut flags = [false; 9];
    for (idx, genre) in mood_flow::ALL_GENRES.iter().enumerate() {
        if idx < 9 {
            flags[idx] = cleaned.iter().any(|g| g == genre.as_str());
        }
    }
    state.taste_draft_genres = flags;
    state.taste_draft_explore = state.settings.taste_explore.min(100);
    ui.set_taste_genres(ModelRc::new(VecModel::from(flags.to_vec())));
    ui.set_taste_explore(f32::from(state.taste_draft_explore));
    ui.set_taste_summary(taste_summary_text(&state.settings).into());
}

fn format_signed_offset_ms(ms: i32) -> String {
    let secs = f64::from(ms) / 1000.0;
    if secs >= 0.0 {
        format!("+{secs:.1}s")
    } else {
        format!("{secs:.1}s")
    }
}

fn jam_identity_inputs(
    state: &State,
) -> (
    Option<jam_client::JamIdentity>,
    Option<(sora_cloud::SoraCloudConfig, sora_cloud::SoraAccountSession)>,
) {
    if let Some(session) = state.sora_session.clone() {
        let name = if session.display_name.trim().is_empty() {
            "Sora User".to_owned()
        } else {
            session.display_name.clone()
        };
        let ident = jam_client::JamIdentity {
            uid: session.uid.clone(),
            id_token: session.id_token.clone(),
            display_name: name,
            avatar: state.settings.profile_avatar.clone(),
        };
        let refresh = session
            .is_expired()
            .then(|| (state.sora_config.clone(), session));
        (Some(ident), refresh)
    } else {
        (None, None)
    }
}

fn preview_jam_identity_label(state: &State) -> String {
    if let Some(session) = &state.sora_session {
        if !session.display_name.trim().is_empty() {
            return session.display_name.clone();
        }
        return "Tài khoản Sora".to_owned();
    }
    if let Ok(Some(guest)) = jam::GuestSession::read(&state.data_dir.join("jam_guest.json"))
        && !guest.guest_name.trim().is_empty()
    {
        return guest.guest_name;
    }
    "Khách (tự cấp User-0000X)".to_owned()
}

fn ensure_jam_worker(state: &mut State, events: &mpsc::Sender<Event>) -> mpsc::Sender<JamCmd> {
    if let Some(tx) = &state.jam_tx {
        return tx.clone();
    }
    let tx = spawn_jam_worker(state.data_dir.clone(), events.clone());
    state.jam_tx = Some(tx.clone());
    tx
}

fn current_jam_permissions(state: &State) -> jam::JamPermissions {
    let Some(room) = &state.jam_room else {
        return jam::JamPermissions::default();
    };
    if room.host_uid == state.jam_self_uid {
        return jam::JamPermissions::host();
    }
    room.members
        .iter()
        .find(|m| m.uid == state.jam_self_uid)
        .map_or_else(jam::JamPermissions::member, |m| {
            room.state.permissions_for_member(m)
        })
}

fn format_signed_audio_offset_ms(ms: i32) -> String {
    if ms >= 0 {
        format!("+{ms}ms")
    } else {
        format!("{ms}ms")
    }
}

fn load_jam_audio_offset(data_dir: &Path) -> i32 {
    std::fs::read_to_string(data_dir.join("jam_audio_offset.txt"))
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
        .map_or(0, |v| v.clamp(-500, 500))
}

fn save_jam_audio_offset(data_dir: &Path, offset_ms: i32) {
    let _ = std::fs::write(data_dir.join("jam_audio_offset.txt"), offset_ms.to_string());
}

fn suppress_jam_broadcast(state: &mut State, ms: u64) {
    let until = Instant::now() + Duration::from_millis(ms);
    state.jam_suppress_broadcast_until = Some(
        state
            .jam_suppress_broadcast_until
            .map_or(until, |existing| existing.max(until)),
    );
}

fn maybe_broadcast_jam_playback(state: &mut State, is_playing: bool, position_ms: u64) {
    if state.jam_room.is_none()
        || state.opening
        || state
            .jam_suppress_broadcast_until
            .is_some_and(|until| Instant::now() < until)
    {
        return;
    }
    if !current_jam_permissions(state).can_control_playback {
        return;
    }
    if let Some(cur) = state.queue.current() {
        state.jam_applied_track_id = cur.id.clone();
    }
    state.jam_applied_is_playing = is_playing;
    if let Some(tx) = &state.jam_tx {
        let _ = tx.send(JamCmd::UpdatePlayback {
            track: state.queue.current().cloned(),
            is_playing,
            position_ms,
            captured_local_ms: jam_client::local_now_ms(),
        });
    }
}

fn render_jam_ui(ui: &SoraWindow, state: &State) {
    ui.set_jam_identity_label(if !state.jam_identity_label.is_empty() {
        state.jam_identity_label.as_str().into()
    } else {
        preview_jam_identity_label(state).into()
    });
    let Some(room) = &state.jam_room else {
        ui.set_jam_in_room(false);
        ui.set_jam_room_code("".into());
        ui.set_jam_room_name("".into());
        ui.set_jam_member_count(0);
        ui.set_jam_latency_ms(0);
        ui.set_jam_sync_label("".into());
        ui.set_jam_lyric_offset_label("+0.0s".into());
        ui.set_jam_can_control_playback(false);
        ui.set_jam_can_add_queue(false);
        ui.set_jam_can_edit_queue(false);
        ui.set_jam_can_manage_members(false);
        ui.set_jam_queue(ModelRc::new(VecModel::default()));
        ui.set_jam_members(ModelRc::new(VecModel::default()));
        ui.set_jam_roles(ModelRc::new(VecModel::default()));
        render_jam_chat_and_voice_ui(ui, state);
        return;
    };

    ui.set_jam_in_room(true);
    ui.set_jam_room_code(room.room_code.as_str().into());
    ui.set_jam_room_name(room.name.as_str().into());
    ui.set_jam_member_count(room.members.len() as i32);
    let rtt_i32 = state.jam_rtt_ms.min(9999) as i32;
    ui.set_jam_latency_ms(rtt_i32);
    let sync_lbl = if state.jam_rtt_ms == 0 {
        "Đang đồng bộ".to_owned()
    } else if state.jam_rtt_ms < 300 {
        format!("{}ms", state.jam_rtt_ms)
    } else {
        format!("{}ms", state.jam_rtt_ms)
    };
    ui.set_jam_sync_label(sync_lbl.into());
    ui.set_jam_lyric_offset_label(format_signed_offset_ms(room.state.playback.lyric_offset_ms).into());
    ui.set_jam_audio_offset_label(format_signed_audio_offset_ms(state.jam_audio_offset_ms).into());

    let self_role = room
        .members
        .iter()
        .find(|m| m.uid == state.jam_self_uid)
        .map(|m| room.state.role_for_member(m))
        .unwrap_or_else(|| jam::default_roles().into_iter().nth(1).expect("member role"));
    let perms = if room.host_uid == state.jam_self_uid {
        jam::JamPermissions::host()
    } else {
        self_role.permissions
    };
    ui.set_jam_self_role_name(self_role.name.as_str().into());
    ui.set_jam_self_role_color(parse_hex_color(&self_role.color));
    ui.set_jam_can_control_playback(perms.can_control_playback);
    ui.set_jam_can_add_queue(perms.can_add_queue);
    ui.set_jam_can_edit_queue(perms.can_edit_queue);
    ui.set_jam_can_manage_members(perms.can_manage_members);

    let playing_id = room
        .state
        .playback
        .track
        .as_ref()
        .map_or("", |t| t.id.as_str());
    let q_rows: Vec<JamQueueRow> = room
        .state
        .queue
        .iter()
        .map(|item| JamQueueRow {
            queue_id: item.queue_id.as_str().into(),
            track_id: item.track.id.as_str().into(),
            title: item.track.title.as_str().into(),
            artist: item.track.artist.as_str().into(),
            added_by_name: item.added_by_name.as_str().into(),
            role_name: item.added_by_role_name.as_str().into(),
            role_color: parse_hex_color(&item.added_by_role_color),
            is_current: !playing_id.is_empty() && item.track.id == playing_id,
            can_remove: !state.jam_self_uid.is_empty() && item.added_by_uid == state.jam_self_uid,
        })
        .collect();
    ui.set_jam_queue(ModelRc::new(VecModel::from(q_rows)));

    let m_rows: Vec<JamMemberRow> = room
        .members
        .iter()
        .map(|m| {
            let role = room.state.role_for_member(m);
            let initial = m
                .display_name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "U".to_owned());
            let (ready_label, ready_kind) = if room.state.playback.sync_phase == "preparing" {
                match room.state.playback.ready_map.get(&m.uid).map(String::as_str) {
                    Some("r") => ("Sẵn sàng", 1),
                    Some("f") => ("Lỗi tải", 3),
                    _ => ("Đang tải…", 2),
                }
            } else {
                ("", 0)
            };
            JamMemberRow {
                uid: m.uid.as_str().into(),
                initial: initial.into(),
                display_name: m.display_name.as_str().into(),
                role_id: m.role_id.as_str().into(),
                role_name: role.name.as_str().into(),
                role_color: parse_hex_color(&role.color),
                platform: m.platform.as_str().into(),
                is_host: m.uid == room.host_uid,
                is_self: m.uid == state.jam_self_uid,
                ready_label: ready_label.into(),
                ready_kind,
            }
        })
        .collect();
    ui.set_jam_members(ModelRc::new(VecModel::from(m_rows)));

    let r_rows: Vec<JamRoleRow> = room
        .state
        .roles
        .iter()
        .map(|r| JamRoleRow {
            id: r.id.as_str().into(),
            name: r.name.as_str().into(),
            role_color: parse_hex_color(&r.color),
            color_hex: r.color.as_str().into(),
            is_system: r.is_system,
            can_control_playback: r.permissions.can_control_playback,
            can_add_queue: r.permissions.can_add_queue,
            can_edit_queue: r.permissions.can_edit_queue,
            can_manage_members: r.permissions.can_manage_members,
        })
        .collect();
    ui.set_jam_roles(ModelRc::new(VecModel::from(r_rows)));
    render_jam_chat_and_voice_ui(ui, state);
}

fn current_jam_role_info(state: &State) -> (String, String) {
    let Some(room) = &state.jam_room else {
        return ("Thành viên".to_owned(), "#94A3B8".to_owned());
    };
    if room.host_uid == state.jam_self_uid {
        if let Some(host_role) = room.state.roles.iter().find(|r| r.id == "host") {
            return (host_role.name.clone(), host_role.color.clone());
        }
        return ("Chủ phòng".to_owned(), "#F59E0B".to_owned());
    }
    if let Some(me) = room.members.iter().find(|m| m.uid == state.jam_self_uid) {
        let role = room.state.role_for_member(me);
        return (role.name, role.color);
    }
    ("Thành viên".to_owned(), "#94A3B8".to_owned())
}

fn render_jam_chat_and_voice_ui(ui: &SoraWindow, state: &State) {
    let is_host = state
        .jam_room
        .as_ref()
        .is_some_and(|r| r.host_uid == state.jam_self_uid);
    let chat_rows: Vec<JamChatRow> = state
        .jam_messages
        .iter()
        .enumerate()
        .map(|(idx, m)| {
            let prev = idx.checked_sub(1).and_then(|pi| state.jam_messages.get(pi));
            let grouped = prev.is_some_and(|p| {
                p.uid == m.uid && (m.sent_at_ms - p.sent_at_ms).unsigned_abs() <= 300_000
            });
            let is_self = !state.jam_self_uid.is_empty() && m.uid == state.jam_self_uid;
            let initial: String = m
                .display_name
                .chars()
                .find(|c| !c.is_whitespace())
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "K".into());
            JamChatRow {
                id: m.id.as_str().into(),
                uid: m.uid.as_str().into(),
                initial: initial.into(),
                display_name: m.display_name.as_str().into(),
                role_name: m.role_name.as_str().into(),
                role_color: parse_hex_color(&m.role_color),
                platform: m.platform.as_str().into(),
                text: m.text.as_str().into(),
                time_label: jam::format_chat_hhmm(m.sent_at_ms).into(),
                is_self,
                can_delete: is_self || is_host,
                grouped,
            }
        })
        .collect();
    ui.set_jam_messages(ModelRc::new(VecModel::from(chat_rows)));
    ui.set_jam_chat_unread(state.jam_chat_unread.max(0));

    let voice_rows: Vec<JamVoicePeerRow> = state
        .jam_voice_peers
        .iter()
        .map(|p| {
            let is_self = !state.jam_self_uid.is_empty() && p.uid == state.jam_self_uid;
            let initial: String = p
                .display_name
                .chars()
                .find(|c| !c.is_whitespace())
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_else(|| "K".into());
            JamVoicePeerRow {
                uid: p.uid.as_str().into(),
                initial: initial.into(),
                display_name: p.display_name.as_str().into(),
                role_color: parse_hex_color(&p.role_color),
                platform: p.platform.as_str().into(),
                muted: if is_self { state.jam_voice_muted } else { p.muted },
                deafened: if is_self { state.jam_voice_deafened } else { p.deafened },
                speaking: if is_self {
                    state.jam_voice_speaking && !state.jam_voice_muted
                } else {
                    p.speaking && !p.muted
                },
                is_self,
            }
        })
        .collect();
    ui.set_jam_voice_peers(ModelRc::new(VecModel::from(voice_rows)));
    ui.set_jam_in_voice(state.jam_in_voice);
    ui.set_jam_voice_connecting(state.jam_voice_connecting);
    ui.set_jam_voice_muted(state.jam_voice_muted);
    ui.set_jam_voice_deafened(state.jam_voice_deafened);
    ui.set_jam_voice_auto_duck(!state.jam_voice_duck_off);
    ui.set_jam_voice_status(state.jam_voice_status.as_str().into());
}

fn apply_jam_voice_ducking(state: &State, controls: &mpsc::Sender<Command>) {
    let base = (f32::from(state.settings.volume) / 100.0).clamp(0.0, 1.0);
    let target = if state.jam_in_voice && !state.jam_voice_duck_off && state.jam_voice_ducked {
        (base * 0.45).clamp(0.0, 1.0)
    } else {
        base
    };
    let _ = controls.send(Command::SetVolume(target));
}

fn reset_jam_voice_local(
    ui: &SoraWindow,
    state: &mut State,
    controls: &mpsc::Sender<Command>,
) {
    state.jam_in_voice = false;
    state.jam_voice_connecting = false;
    state.jam_voice_speaking = false;
    state.jam_voice_ducked = false;
    state.jam_voice_session_id.clear();
    state.jam_voice_status.clear();
    apply_jam_voice_ducking(state, controls);
    render_jam_chat_and_voice_ui(ui, state);
}

fn drain_voice_engine(
    ui: &SoraWindow,
    state: &mut State,
    controls: &mpsc::Sender<Command>,
) {
    let signals = voice::take_outbound_signals();
    if !signals.is_empty()
        && (state.jam_in_voice || state.jam_voice_connecting)
        && state.jam_room.is_some()
        && let Some(tx) = &state.jam_tx
    {
        for sig in signals {
            let _ = tx.send(JamCmd::SendVoiceSignal {
                to_uid: sig.to_uid,
                session_id: sig.session_id,
                kind: sig.kind,
                sdp: sig.sdp,
            });
        }
    }

    let events = voice::take_engine_events();
    if events.is_empty() {
        return;
    }
    let mut dirty = false;
    for ev in events {
        if ev.status == "permission_requested" {
            state.jam_in_voice = false;
            state.jam_voice_connecting = true;
            state.jam_voice_speaking = false;
            state.jam_voice_ducked = false;
            state.jam_voice_status = "Cần cấp quyền Micro để nói chuyện".into();
            apply_jam_voice_ducking(state, controls);
            ui.set_status("Hãy cấp quyền Micro để vào kênh thoại".into());
            dirty = true;
            continue;
        }
        if ev.status == "permission_granted_rejoin" {
            if let Some(tx) = &state.jam_tx {
                let (role_name, role_color) = current_jam_role_info(state);
                let sid = if state.jam_voice_session_id.is_empty() {
                    let s = jam::generate_session_id();
                    state.jam_voice_session_id = s.clone();
                    s
                } else {
                    state.jam_voice_session_id.clone()
                };
                let _ = tx.send(JamCmd::JoinVoice {
                    session_id: sid,
                    muted: state.jam_voice_muted,
                    deafened: state.jam_voice_deafened,
                    role_name,
                    role_color,
                });
            }
            dirty = true;
            continue;
        }
        if ev.status == "denied"
            || ev.status == "permission_denied"
            || ev.status == "permission_permanently_denied"
        {
            state.jam_in_voice = false;
            state.jam_voice_connecting = false;
            state.jam_voice_speaking = false;
            state.jam_voice_ducked = false;
            state.jam_voice_status = if ev.status == "permission_permanently_denied" {
                "Quyền Micro bị chặn — bấm Mở Cài đặt Micro để bật".into()
            } else {
                "Chưa có quyền Micro — bấm Mở Cài đặt hoặc Thử lại".into()
            };
            apply_jam_voice_ducking(state, controls);
            if let Some(tx) = &state.jam_tx {
                let _ = tx.send(JamCmd::LeaveVoice);
            }
            dirty = true;
            continue;
        }
        if ev.active {
            if !state.jam_in_voice || state.jam_voice_connecting {
                state.jam_in_voice = true;
                state.jam_voice_connecting = false;
                state.jam_voice_status = if ev.status == "listen_only" {
                    "Chế độ chỉ nghe (thiết bị chưa có mic)".into()
                } else {
                    String::new()
                };
                dirty = true;
            }
            if state.jam_voice_speaking != ev.speaking {
                state.jam_voice_speaking = ev.speaking;
                if let Some(tx) = &state.jam_tx {
                    let (role_name, role_color) = current_jam_role_info(state);
                    let _ = tx.send(JamCmd::UpdateVoiceState {
                        muted: state.jam_voice_muted,
                        deafened: state.jam_voice_deafened,
                        speaking: state.jam_voice_speaking,
                        role_name,
                        role_color,
                    });
                }
                dirty = true;
            }
            let should_duck = ev.remote_speaking && !state.jam_voice_deafened && !state.jam_voice_duck_off;
            if state.jam_voice_ducked != should_duck {
                state.jam_voice_ducked = should_duck;
                apply_jam_voice_ducking(state, controls);
            }
        }
    }
    if dirty {
        render_jam_chat_and_voice_ui(ui, state);
    }
}

fn push_floating_reactions(
    state: &mut State,
    reactions: Vec<jam::JamReaction>,
    rx_timer: &Rc<Timer>,
    timer_state: Rc<RefCell<State>>,
) {
    if reactions.is_empty() {
        return;
    }
    let now = Instant::now();
    for r in reactions {
        while state.jam_active_reactions.len() >= 8 {
            state.jam_active_reactions.remove(0);
        }
        let x_frac = 0.08 + fastrand::f32() * 0.78;
        state.jam_active_reactions.push(ActiveFloatingReaction {
            emoji: r.emoji,
            sender_name: r.sender_name,
            role_color: parse_hex_color(&r.role_color),
            x_frac,
            started: now,
            duration_ms: 2600.0,
        });
    }
    let items: Vec<FloatingReactionItem> = state
        .jam_active_reactions
        .iter()
        .map(|r| FloatingReactionItem {
            emoji: r.emoji.as_str().into(),
            sender_name: r.sender_name.as_str().into(),
            role_color: r.role_color,
            x_frac: r.x_frac,
            progress: (r.started.elapsed().as_secs_f32() * 1000.0 / r.duration_ms).clamp(0.0, 1.0),
        })
        .collect();
    state.jam_reactions_model.set_vec(items);
    if !rx_timer.running() {
        let model = state.jam_reactions_model.clone();
        let state_ref = timer_state;
        let timer_self = Rc::downgrade(rx_timer);
        rx_timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
            let Ok(mut st) = state_ref.try_borrow_mut() else {
                return;
            };
            st.jam_active_reactions
                .retain(|r| r.started.elapsed().as_secs_f32() * 1000.0 < r.duration_ms);
            if st.jam_active_reactions.is_empty() {
                model.set_vec(Vec::new());
                if let Some(t) = timer_self.upgrade() {
                    t.stop();
                }
                return;
            }
            let next: Vec<FloatingReactionItem> = st
                .jam_active_reactions
                .iter()
                .map(|r| FloatingReactionItem {
                    emoji: r.emoji.as_str().into(),
                    sender_name: r.sender_name.as_str().into(),
                    role_color: r.role_color,
                    x_frac: r.x_frac,
                    progress: (r.started.elapsed().as_secs_f32() * 1000.0 / r.duration_ms)
                        .clamp(0.0, 1.0),
                })
                .collect();
            model.set_vec(next);
        });
    }
}

fn jam_resolve_identity(
    cfg: &jam_client::JamConfig,
    data_dir: &Path,
    opt_identity: Option<jam_client::JamIdentity>,
    refresh_sora: Option<(sora_cloud::SoraCloudConfig, sora_cloud::SoraAccountSession)>,
    nickname: &str,
    events: &mpsc::Sender<Event>,
) -> Result<jam_client::JamIdentity, String> {
    let mut ident = if let Some((cloud_cfg, sora_sess)) = refresh_sora {
        match sora_cloud::refresh_session(&cloud_cfg, &sora_sess) {
            Ok(refreshed) => {
                let name = if refreshed.display_name.trim().is_empty() {
                    "Sora User".to_owned()
                } else {
                    refreshed.display_name.clone()
                };
                let _ = events.send(Event::JamSoraRefreshed(refreshed.clone()));
                jam_client::JamIdentity {
                    uid: refreshed.uid,
                    id_token: refreshed.id_token,
                    display_name: name,
                    avatar: opt_identity
                        .as_ref()
                        .map(|i| i.avatar.clone())
                        .unwrap_or_default(),
                }
            }
            Err(_) => {
                let guest = jam_client::ensure_guest_session(cfg, data_dir)?;
                jam_client::JamIdentity {
                    uid: guest.uid,
                    id_token: guest.id_token,
                    display_name: guest.guest_name,
                    avatar: String::new(),
                }
            }
        }
    } else if let Some(existing) = opt_identity {
        existing
    } else {
        let guest = jam_client::ensure_guest_session(cfg, data_dir)?;
        jam_client::JamIdentity {
            uid: guest.uid,
            id_token: guest.id_token,
            display_name: guest.guest_name,
            avatar: String::new(),
        }
    };
    let nick = nickname.trim();
    if !nick.is_empty() {
        ident.display_name = jam::clamp_display_name(nick, &ident.display_name);
    }
    Ok(ident)
}

fn spawn_jam_worker(data_dir: PathBuf, events: mpsc::Sender<Event>) -> mpsc::Sender<JamCmd> {
    let (tx, rx) = mpsc::channel::<JamCmd>();
    let _ = std::thread::Builder::new()
        .name("sora-jam-worker".into())
        .spawn(move || {
            let cfg = jam_client::JamConfig::default();
            let client_session_id = jam::generate_session_id();
            let mut clock = jam::ClockSync::default();
            let mut identity: Option<jam_client::JamIdentity> = None;
            let mut room_code: Option<String> = None;
            let mut is_playing = false;
            let mut sync_preparing = false;
            let mut sync_future_go = false;
            let mut last_heartbeat = Instant::now();
            let mut seen_reactions: HashSet<String> = HashSet::new();
            let mut first_room_snapshot = true;
            let mut cached_members: Vec<jam::JamMember> = Vec::new();
            let mut cached_members_at: Option<Instant> = None;
            let mut worker_in_voice = false;
            let mut worker_voice_sid = String::new();
            let mut worker_voice_joined_ms: i64 = 0;
            let mut worker_voice_muted = false;
            let mut worker_voice_deafened = false;
            let mut worker_voice_speaking = false;
            let mut worker_voice_role_name = "Thành viên".to_owned();
            let mut worker_voice_role_color = "#94A3B8".to_owned();
            let mut last_room_poll_at: Option<Instant> = None;
            let mut last_chat_poll_at: Option<Instant> = None;
            let mut last_voice_poll_at: Option<Instant> = None;
            let mut last_voice_hb_at = Instant::now();

            let emit_room = |room: &jam::JamRoom,
                             ident: &jam_client::JamIdentity,
                             clock: &jam::ClockSync,
                             seen: &mut HashSet<String>,
                             first_snap: &mut bool,
                             events: &mpsc::Sender<Event>| {
                let now_srv = clock.server_now_ms(jam_client::local_now_ms());
                let mut fresh = Vec::new();
                for r in &room.state.reactions {
                    if seen.insert(r.id.clone()) && !*first_snap {
                        if now_srv.saturating_sub(r.sent_at_ms) <= 12_000 {
                            fresh.push(r.clone());
                        }
                    }
                }
                if seen.len() > 128 {
                    seen.clear();
                    for r in &room.state.reactions {
                        seen.insert(r.id.clone());
                    }
                }
                *first_snap = false;
                let _ = events.send(Event::JamRoomUpdated {
                    room: room.clone(),
                    self_uid: ident.uid.clone(),
                    clock_offset_ms: clock.offset_ms,
                    rtt_ms: clock.rtt_ms,
                    new_reactions: fresh,
                    identity_label: ident.display_name.clone(),
                });
            };

            let leave_local = |room_code: &mut Option<String>,
                               is_playing: &mut bool,
                               seen: &mut HashSet<String>,
                               first_snap: &mut bool,
                               cached_m: &mut Vec<jam::JamMember>,
                               cached_m_at: &mut Option<Instant>,
                               in_voice: &mut bool,
                               voice_sid: &mut String,
                               voice_joined_ms: &mut i64,
                               room_poll: &mut Option<Instant>,
                               chat_poll: &mut Option<Instant>,
                               voice_poll: &mut Option<Instant>| {
                *room_code = None;
                *is_playing = false;
                seen.clear();
                *first_snap = true;
                cached_m.clear();
                *cached_m_at = None;
                *in_voice = false;
                voice_sid.clear();
                *voice_joined_ms = 0;
                *room_poll = None;
                *chat_poll = None;
                *voice_poll = None;
            };

            let update_sync_flags = |room: &jam::JamRoom,
                                     clock: &jam::ClockSync,
                                     sync_preparing: &mut bool,
                                     sync_future_go: &mut bool,
                                     is_playing: &mut bool| {
                *is_playing = room.state.playback.is_playing;
                *sync_preparing = room.state.playback.sync_phase == "preparing";
                let srv_now = clock.server_now_ms(jam_client::local_now_ms());
                *sync_future_go = room.state.playback.is_playing
                    && room.state.playback.anchor_server_ms.saturating_sub(srv_now) > 60;
            };

            loop {
                let room_wait = if sync_preparing || sync_future_go {
                    Duration::from_millis(350)
                } else if is_playing {
                    Duration::from_millis(1000)
                } else {
                    Duration::from_millis(2200)
                };
                let next_cmd = if room_code.is_some() {
                    let wait = if worker_in_voice {
                        Duration::from_millis(650)
                    } else {
                        room_wait
                    };
                    match rx.recv_timeout(wait) {
                        Ok(cmd) => Some(cmd),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    match rx.recv() {
                        Ok(cmd) => Some(cmd),
                        Err(_) => break,
                    }
                };

                let had_cmd = next_cmd.is_some();
                if let Some(cmd) = next_cmd {
                    match cmd {
                        JamCmd::CreateRoom {
                            identity: opt_id,
                            refresh_sora,
                            room_name,
                            nickname,
                        } => {
                            let _ = events.send(Event::JamBusy(true));
                            match jam_resolve_identity(
                                &cfg,
                                &data_dir,
                                opt_id,
                                refresh_sora,
                                &nickname,
                                &events,
                            ) {
                                Ok(ident) => {
                                    let _ = jam_client::calibrate_clock(&cfg, &ident.id_token, &mut clock);
                                    match jam_client::create_room(&cfg, &ident, &room_name, &client_session_id, &mut clock) {
                                        Ok(room) => {
                                            room_code = Some(room.room_code.clone());
                                            is_playing = room.state.playback.is_playing;
                                            last_heartbeat = Instant::now();
                                            seen_reactions.clear();
                                            first_room_snapshot = true;
                                            cached_members = room.members.clone();
                                            cached_members_at = Some(Instant::now());
                                            emit_room(
                                                &room,
                                                &ident,
                                                &clock,
                                                &mut seen_reactions,
                                                &mut first_room_snapshot,
                                                &events,
                                            );
                                            identity = Some(ident);
                                        }
                                        Err(e) => {
                                            let _ = events.send(Event::JamNotice(e));
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = events.send(Event::JamNotice(e));
                                }
                            }
                            let _ = events.send(Event::JamBusy(false));
                        }
                        JamCmd::JoinRoom {
                            identity: opt_id,
                            refresh_sora,
                            room_code: code,
                            nickname,
                        } => {
                            let _ = events.send(Event::JamBusy(true));
                            match jam_resolve_identity(
                                &cfg,
                                &data_dir,
                                opt_id,
                                refresh_sora,
                                &nickname,
                                &events,
                            ) {
                                Ok(ident) => {
                                    let _ = jam_client::calibrate_clock(&cfg, &ident.id_token, &mut clock);
                                    match jam_client::join_room(&cfg, &ident, &code, &client_session_id, &mut clock) {
                                        Ok(room) => {
                                            room_code = Some(room.room_code.clone());
                                            is_playing = room.state.playback.is_playing;
                                            last_heartbeat = Instant::now();
                                            seen_reactions.clear();
                                            first_room_snapshot = true;
                                            cached_members = room.members.clone();
                                            cached_members_at = Some(Instant::now());
                                            emit_room(
                                                &room,
                                                &ident,
                                                &clock,
                                                &mut seen_reactions,
                                                &mut first_room_snapshot,
                                                &events,
                                            );
                                            identity = Some(ident);
                                        }
                                        Err(e) => {
                                            let _ = events.send(Event::JamNotice(e));
                                        }
                                    }
                                }
                                Err(e) => {
                                    let _ = events.send(Event::JamNotice(e));
                                }
                            }
                            let _ = events.send(Event::JamBusy(false));
                        }
                        JamCmd::LeaveRoom => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                if worker_in_voice {
                                    let _ = jam_client::delete_voice_peer(&cfg, &ident.id_token, code, &ident.uid);
                                    jam_client::delete_outgoing_voice_signals(&cfg, &ident.id_token, code, &ident.uid);
                                }
                                let _ = jam_client::leave_room_safe(&cfg, ident, code, &client_session_id, &mut clock);
                            }
                            leave_local(
                                &mut room_code,
                                &mut is_playing,
                                &mut seen_reactions,
                                &mut first_room_snapshot,
                                &mut cached_members,
                                &mut cached_members_at,
                                &mut worker_in_voice,
                                &mut worker_voice_sid,
                                &mut worker_voice_joined_ms,
                                &mut last_room_poll_at,
                                &mut last_chat_poll_at,
                                &mut last_voice_poll_at,
                            );
                            let _ = events.send(Event::JamLeft);
                        }
                        JamCmd::SendReaction(emoji) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                match jam_client::send_reaction(&cfg, ident, code, &emoji, &mut clock) {
                                    Ok(room) => emit_room(
                                        &room,
                                        ident,
                                        &clock,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &events,
                                    ),
                                    Err(e) => {
                                        let _ = events.send(Event::JamNotice(e));
                                    }
                                }
                            }
                        }
                        JamCmd::AdjustLyricOffset(delta_ms) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref())
                                && let Ok(mut room) =
                                    jam_client::fetch_room_state(&cfg, &ident.id_token, code, &mut clock)
                            {
                                let allowed = room.host_uid == ident.uid
                                    || room
                                        .members
                                        .iter()
                                        .find(|m| m.uid == ident.uid)
                                        .is_some_and(|m| {
                                            room.state.permissions_for_member(m).can_control_playback
                                        });
                                if allowed {
                                    room.state.playback.lyric_offset_ms = room
                                        .state
                                        .playback
                                        .lyric_offset_ms
                                        .saturating_add(delta_ms)
                                        .clamp(-2000, 2000);
                                    let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                    if let Ok(rev) = jam_client::update_room_state(
                                        &cfg,
                                        &ident.id_token,
                                        code,
                                        room.revision,
                                        now_srv,
                                        &room.state,
                                    ) {
                                        room.revision = rev;
                                        emit_room(
                                            &room,
                                            ident,
                                            &clock,
                                            &mut seen_reactions,
                                            &mut first_room_snapshot,
                                            &events,
                                        );
                                    }
                                }
                            }
                        }
                        JamCmd::AddCurrentTrack(track) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = events.send(Event::JamBusy(true));
                                match jam_client::fetch_room_state(&cfg, &ident.id_token, code, &mut clock) {
                                    Ok(mut room) => {
                                        let Some(member) = room.members.iter().find(|m| m.uid == ident.uid) else {
                                            let _ = events.send(Event::JamNotice("Bạn chưa tham gia phòng.".into()));
                                            let _ = events.send(Event::JamBusy(false));
                                            continue;
                                        };
                                        let role = room.state.role_for_member(member);
                                        if room.host_uid != ident.uid && !role.permissions.can_add_queue {
                                            let _ = events.send(Event::JamNotice("Bạn không có quyền thêm bài vào hàng đợi.".into()));
                                        } else {
                                            let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                            let item = jam::JamQueueItem {
                                                queue_id: jam::make_queue_id(&track.id),
                                                track: jam::JamTrack::from(&track),
                                                added_by_uid: ident.uid.clone(),
                                                added_by_name: ident.display_name.clone(),
                                                added_by_role_name: role.name,
                                                added_by_role_color: role.color,
                                                added_at_ms: now_srv,
                                            };
                                            match room.state.push_queue_item(item).and_then(|()| {
                                                jam_client::update_room_state(
                                                    &cfg,
                                                    &ident.id_token,
                                                    code,
                                                    room.revision,
                                                    now_srv,
                                                    &room.state,
                                                )
                                            }) {
                                                Ok(rev) => {
                                                    room.revision = rev;
                                                    emit_room(
                                                        &room,
                                                        ident,
                                                        &clock,
                                                        &mut seen_reactions,
                                                        &mut first_room_snapshot,
                                                        &events,
                                                    );
                                                }
                                                Err(e) => {
                                                    let _ = events.send(Event::JamNotice(e));
                                                }
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        let _ = events.send(Event::JamNotice(e));
                                    }
                                }
                                let _ = events.send(Event::JamBusy(false));
                            }
                        }
                        JamCmd::PlayQueueItem(queue_id) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = events.send(Event::JamBusy(true));
                                if let Ok(mut room) =
                                    jam_client::fetch_room_state(&cfg, &ident.id_token, code, &mut clock)
                                {
                                    let allowed = room.host_uid == ident.uid
                                        || room
                                            .members
                                            .iter()
                                            .find(|m| m.uid == ident.uid)
                                            .is_some_and(|m| {
                                                room.state.permissions_for_member(m).can_control_playback
                                            });
                                    if !allowed {
                                        let _ = events.send(Event::JamNotice("Bạn không có quyền điều khiển phát nhạc.".into()));
                                    } else if let Some(pos) =
                                        room.state.queue.iter().position(|q| q.queue_id == queue_id)
                                    {
                                        let item = room.state.queue.remove(pos);
                                        let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                        jam_client::begin_track_prepare(
                                            &mut room,
                                            now_srv,
                                            &ident.uid,
                                            item.track,
                                            true,
                                        );
                                        if let Ok(rev) = jam_client::update_room_state(
                                            &cfg,
                                            &ident.id_token,
                                            code,
                                            room.revision,
                                            now_srv,
                                            &room.state,
                                        ) {
                                            room.revision = rev;
                                            update_sync_flags(
                                                &room,
                                                &clock,
                                                &mut sync_preparing,
                                                &mut sync_future_go,
                                                &mut is_playing,
                                            );
                                            emit_room(
                                                &room,
                                                ident,
                                                &clock,
                                                &mut seen_reactions,
                                                &mut first_room_snapshot,
                                                &events,
                                            );
                                        }
                                    }
                                }
                                let _ = events.send(Event::JamBusy(false));
                            }
                        }
                        JamCmd::AddRadio {
                            seed,
                            taste,
                            history,
                            liked,
                            recent,
                        } => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = events.send(Event::JamBusy(true));
                                match jam_client::fetch_room_state(&cfg, &ident.id_token, code, &mut clock) {
                                    Ok(mut room) => {
                                        let my_member = room.members.iter().find(|m| m.uid == ident.uid);
                                        let role = my_member
                                            .map(|m| room.state.role_for_member(m))
                                            .unwrap_or_else(|| room.state.roles.iter().find(|r| r.id == "member").cloned().unwrap_or_default());
                                        let allowed = room.host_uid == ident.uid
                                            || my_member.is_some_and(|m| room.state.permissions_for_member(m).can_add_queue);
                                        if !allowed {
                                            let _ = events.send(Event::JamRadioDone {
                                                added: 0,
                                                notice: "Role của bạn chưa có quyền thêm bài vào hàng đợi chung.".into(),
                                            });
                                        } else {
                                            let mut excluded = HashSet::new();
                                            if let Some(cur) = &room.state.playback.track {
                                                excluded.insert(cur.id.clone());
                                            }
                                            for qi in &room.state.queue {
                                                excluded.insert(qi.track.id.clone());
                                            }
                                            let picked = jam_radio::build_caller_radio_tracks(
                                                seed.as_ref(),
                                                &taste,
                                                &history,
                                                &liked,
                                                &recent,
                                                &excluded,
                                                8,
                                            );
                                            let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                            let items: Vec<jam::JamQueueItem> = picked
                                                .into_iter()
                                                .enumerate()
                                                .map(|(idx, tr)| jam::JamQueueItem {
                                                    queue_id: format!("qr_{now_srv}_{idx}"),
                                                    track: jam::JamTrack::from(&tr),
                                                    added_by_uid: ident.uid.clone(),
                                                    added_by_name: ident.display_name.clone(),
                                                    added_by_role_name: role.name.clone(),
                                                    added_by_role_color: role.color.clone(),
                                                    added_at_ms: now_srv,
                                                })
                                                .collect();
                                            let added = room.state.push_queue_batch(items);
                                            if added > 0
                                                && let Ok(rev) = jam_client::update_room_state(
                                                    &cfg,
                                                    &ident.id_token,
                                                    code,
                                                    room.revision,
                                                    now_srv,
                                                    &room.state,
                                                )
                                            {
                                                room.revision = rev;
                                                emit_room(&room, ident, &clock, &mut seen_reactions, &mut first_room_snapshot, &events);
                                                let _ = events.send(Event::JamRadioDone {
                                                    added,
                                                    notice: format!("Đã thêm {added} bài theo gu của bạn vào hàng đợi chung."),
                                                });
                                            } else {
                                                let _ = events.send(Event::JamRadioDone {
                                                    added: 0,
                                                    notice: "Không tìm thấy thêm bài mới phù hợp.".into(),
                                                });
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        let _ = events.send(Event::JamRadioDone { added: 0, notice: e });
                                    }
                                }
                                let _ = events.send(Event::JamBusy(false));
                            } else {
                                let _ = events.send(Event::JamRadioDone {
                                    added: 0,
                                    notice: "Bạn chưa vào phòng Sora Jam.".into(),
                                });
                            }
                        }
                        JamCmd::ClearQueue => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = events.send(Event::JamBusy(true));
                                if let Ok(mut room) =
                                    jam_client::fetch_room_state(&cfg, &ident.id_token, code, &mut clock)
                                {
                                    let allowed = room.host_uid == ident.uid
                                        || room
                                            .members
                                            .iter()
                                            .find(|m| m.uid == ident.uid)
                                            .is_some_and(|m| room.state.permissions_for_member(m).can_edit_queue);
                                    if !allowed {
                                        let _ = events.send(Event::JamNotice("Role của bạn chưa có quyền xóa hàng đợi chung.".into()));
                                    } else {
                                        room.state.clear_queue();
                                        let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                        if let Ok(rev) = jam_client::update_room_state(
                                            &cfg,
                                            &ident.id_token,
                                            code,
                                            room.revision,
                                            now_srv,
                                            &room.state,
                                        ) {
                                            room.revision = rev;
                                            emit_room(&room, ident, &clock, &mut seen_reactions, &mut first_room_snapshot, &events);
                                            let _ = events.send(Event::JamNotice("Đã xóa sạch hàng đợi chung.".into()));
                                        }
                                    }
                                }
                                let _ = events.send(Event::JamBusy(false));
                            }
                        }
                        JamCmd::SyncProfile { display_name, avatar } => {
                            if let Some(ident) = identity.as_mut() {
                                if !display_name.trim().is_empty() {
                                    ident.display_name = jam::clamp_display_name(&display_name, &ident.display_name);
                                }
                                ident.avatar = avatar;
                                if let Some(code) = room_code.as_deref()
                                    && let Ok(room) = jam_client::sync_my_profile(&cfg, ident, code, &mut clock)
                                {
                                    emit_room(&room, ident, &clock, &mut seen_reactions, &mut first_room_snapshot, &events);
                                }
                            }
                        }
                        JamCmd::RemoveQueueItem(queue_id) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref())
                                && let Ok(mut room) =
                                    jam_client::fetch_room_state(&cfg, &ident.id_token, code, &mut clock)
                            {
                                let is_owner = room
                                    .state
                                    .queue
                                    .iter()
                                    .find(|q| q.queue_id == queue_id)
                                    .is_some_and(|q| q.added_by_uid == ident.uid);
                                let allowed = room.host_uid == ident.uid
                                    || is_owner
                                    || room
                                        .members
                                        .iter()
                                        .find(|m| m.uid == ident.uid)
                                        .is_some_and(|m| {
                                            room.state.permissions_for_member(m).can_edit_queue
                                        });
                                if allowed && room.state.remove_queue_item(&queue_id) {
                                    let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                    if let Ok(rev) = jam_client::update_room_state(
                                        &cfg,
                                        &ident.id_token,
                                        code,
                                        room.revision,
                                        now_srv,
                                        &room.state,
                                    ) {
                                        room.revision = rev;
                                        emit_room(
                                            &room,
                                            ident,
                                            &clock,
                                            &mut seen_reactions,
                                            &mut first_room_snapshot,
                                            &events,
                                        );
                                    }
                                }
                            }
                        }
                        JamCmd::CycleMemberRole(target_uid) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = events.send(Event::JamBusy(true));
                                match jam_client::fetch_room_state(&cfg, &ident.id_token, code, &mut clock) {
                                    Ok(room) => {
                                        let assignable: Vec<String> = room
                                            .state
                                            .roles
                                            .iter()
                                            .filter(|r| r.id != "host")
                                            .map(|r| r.id.clone())
                                            .collect();
                                        if assignable.len() < 2 {
                                            let _ = events.send(Event::JamNotice(
                                                "Hãy tạo thêm role trong tab Role trước khi gán!".into(),
                                            ));
                                        } else if let Some(mem) =
                                            room.members.iter().find(|m| m.uid == target_uid)
                                        {
                                            let cur_idx = assignable
                                                .iter()
                                                .position(|id| id == &mem.role_id)
                                                .unwrap_or(0);
                                            let next_role_id = &assignable[(cur_idx + 1) % assignable.len()];
                                            match jam_client::assign_member_role(
                                                &cfg,
                                                ident,
                                                code,
                                                &target_uid,
                                                next_role_id,
                                                &mut clock,
                                            ) {
                                                Ok(updated) => emit_room(
                                                    &updated,
                                                    ident,
                                                    &clock,
                                                    &mut seen_reactions,
                                                    &mut first_room_snapshot,
                                                    &events,
                                                ),
                                                Err(e) => {
                                                    let _ = events.send(Event::JamNotice(e));
                                                }
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        let _ = events.send(Event::JamNotice(e));
                                    }
                                }
                                let _ = events.send(Event::JamBusy(false));
                            }
                        }
                        JamCmd::KickMember(target_uid) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = events.send(Event::JamBusy(true));
                                match jam_client::kick_member(
                                    &cfg,
                                    ident,
                                    code,
                                    &target_uid,
                                    &mut clock,
                                ) {
                                    Ok(room) => emit_room(
                                        &room,
                                        ident,
                                        &clock,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &events,
                                    ),
                                    Err(e) => {
                                        let _ = events.send(Event::JamNotice(e));
                                    }
                                }
                                let _ = events.send(Event::JamBusy(false));
                            }
                        }
                        JamCmd::SaveRole {
                            role_id,
                            name,
                            color,
                            perms,
                        } => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = events.send(Event::JamBusy(true));
                                let res = if role_id.trim().is_empty() {
                                    jam_client::create_role(
                                        &cfg,
                                        ident,
                                        code,
                                        &name,
                                        &color,
                                        perms,
                                        &mut clock,
                                    )
                                } else {
                                    jam_client::update_role(
                                        &cfg,
                                        ident,
                                        code,
                                        &role_id,
                                        Some(&name),
                                        Some(&color),
                                        Some(perms),
                                        &mut clock,
                                    )
                                };
                                match res {
                                    Ok((room, _)) => emit_room(
                                        &room,
                                        ident,
                                        &clock,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &events,
                                    ),
                                    Err(e) => {
                                        let _ = events.send(Event::JamNotice(e));
                                    }
                                }
                                let _ = events.send(Event::JamBusy(false));
                            }
                        }
                        JamCmd::DeleteRole(role_id) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = events.send(Event::JamBusy(true));
                                match jam_client::delete_role(&cfg, ident, code, &role_id, &mut clock) {
                                    Ok(room) => emit_room(
                                        &room,
                                        ident,
                                        &clock,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &events,
                                    ),
                                    Err(e) => {
                                        let _ = events.send(Event::JamNotice(e));
                                    }
                                }
                                let _ = events.send(Event::JamBusy(false));
                            }
                        }
                        JamCmd::UpdatePlayback {
                            track,
                            is_playing: next_playing,
                            position_ms,
                            captured_local_ms,
                        } => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref())
                                && let Ok(mut room) = jam_client::fetch_room_state_fast(
                                    &cfg,
                                    &ident.id_token,
                                    code,
                                    &mut clock,
                                    (!cached_members.is_empty()).then_some(cached_members.as_slice()),
                                )
                            {
                                let allowed = room.host_uid == ident.uid
                                    || room
                                        .members
                                        .iter()
                                        .find(|m| m.uid == ident.uid)
                                        .is_some_and(|m| {
                                            room.state.permissions_for_member(m).can_control_playback
                                        });
                                if allowed {
                                    let now_local = jam_client::local_now_ms();
                                    let now_srv = clock.server_now_ms(now_local).max(0);
                                    let write_lag_ms = now_local.saturating_sub(captured_local_ms).max(0) as u64;
                                    let prev_tid = room
                                        .state
                                        .playback
                                        .track
                                        .as_ref()
                                        .map(|t| t.id.clone())
                                        .unwrap_or_default();
                                    let next_tid = track
                                        .as_ref()
                                        .map(|t| t.id.clone())
                                        .unwrap_or_else(|| prev_tid.clone());
                                    let is_track_change = track.is_some() && next_tid != prev_tid;
                                    if is_track_change {
                                        if let Some(t) = track {
                                            jam_client::begin_track_prepare(
                                                &mut room,
                                                now_srv,
                                                &ident.uid,
                                                jam::JamTrack::from(&t),
                                                next_playing,
                                            );
                                        }
                                    } else {
                                        if let Some(t) = track {
                                            room.state.playback.track = Some(jam::JamTrack::from(&t));
                                        }
                                        room.state.playback.is_playing = next_playing;
                                        room.state.playback.sync_phase = if next_playing {
                                            "playing".into()
                                        } else {
                                            "idle".into()
                                        };
                                        room.state.playback.prepare_deadline_ms = 0;
                                        room.state.playback.anchor_position_ms = if next_playing {
                                            position_ms.saturating_add(write_lag_ms)
                                        } else {
                                            position_ms
                                        };
                                        room.state.playback.anchor_server_ms = now_srv;
                                        room.state.playback.playback_rate = 1.0;
                                    }
                                    if let Ok(rev) = jam_client::update_room_state(
                                        &cfg,
                                        &ident.id_token,
                                        code,
                                        room.revision,
                                        now_srv,
                                        &room.state,
                                    ) {
                                        room.revision = rev;
                                        update_sync_flags(
                                            &room,
                                            &clock,
                                            &mut sync_preparing,
                                            &mut sync_future_go,
                                            &mut is_playing,
                                        );
                                        emit_room(
                                            &room,
                                            ident,
                                            &clock,
                                            &mut seen_reactions,
                                            &mut first_room_snapshot,
                                            &events,
                                        );
                                    }
                                }
                            }
                        }
                        JamCmd::SendChat {
                            text,
                            role_name,
                            role_color,
                        } => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                match jam_client::send_chat_message(
                                    &cfg,
                                    ident,
                                    code,
                                    &role_name,
                                    &role_color,
                                    &text,
                                    now_srv,
                                ) {
                                    Ok(_) => {
                                        if let Ok(msgs) = jam_client::list_chat_messages(&cfg, &ident.id_token, code) {
                                            last_chat_poll_at = Some(Instant::now());
                                            let _ = events.send(Event::JamChatUpdated(msgs));
                                        }
                                    }
                                    Err(err) => {
                                        let _ = events.send(Event::JamNotice(err));
                                    }
                                }
                            }
                        }
                        JamCmd::DeleteChat(msg_id) => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                match jam_client::delete_chat_message(&cfg, &ident.id_token, code, &msg_id) {
                                    Ok(()) => {
                                        if let Ok(msgs) = jam_client::list_chat_messages(&cfg, &ident.id_token, code) {
                                            last_chat_poll_at = Some(Instant::now());
                                            let _ = events.send(Event::JamChatUpdated(msgs));
                                        }
                                    }
                                    Err(err) => {
                                        let _ = events.send(Event::JamNotice(err));
                                    }
                                }
                            }
                        }
                        JamCmd::JoinVoice {
                            session_id,
                            muted,
                            deafened,
                            role_name,
                            role_color,
                        } => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                let peer = jam::JamVoicePeer {
                                    uid: ident.uid.clone(),
                                    display_name: ident.display_name.clone(),
                                    role_name: role_name.clone(),
                                    role_color: role_color.clone(),
                                    platform: "mobile".into(),
                                    muted,
                                    deafened,
                                    speaking: false,
                                    session_id: session_id.clone(),
                                    joined_at_ms: now_srv,
                                    last_seen_ms: now_srv,
                                };
                                match jam_client::upsert_voice_peer(&cfg, ident, code, &peer) {
                                    Ok(()) => {
                                        worker_in_voice = true;
                                        worker_voice_sid = session_id.clone();
                                        worker_voice_joined_ms = now_srv;
                                        worker_voice_muted = muted;
                                        worker_voice_deafened = deafened;
                                        worker_voice_speaking = false;
                                        worker_voice_role_name = role_name;
                                        worker_voice_role_color = role_color;
                                        last_voice_hb_at = Instant::now();
                                        last_voice_poll_at = Some(Instant::now());
                                        let _ = events.send(Event::JamVoiceJoined(session_id));
                                        let peers = jam_client::list_voice_peers(&cfg, &ident.id_token, code, now_srv)
                                            .unwrap_or_else(|_| vec![peer]);
                                        let signals = jam_client::list_voice_signals_for_uid(
                                            &cfg,
                                            &ident.id_token,
                                            code,
                                            &ident.uid,
                                        )
                                        .unwrap_or_default();
                                        let _ = events.send(Event::JamVoiceUpdated { peers, signals });
                                    }
                                    Err(err) => {
                                        let _ = events.send(Event::JamVoiceLeft);
                                        let _ = events.send(Event::JamNotice(err));
                                    }
                                }
                            }
                        }
                        JamCmd::LeaveVoice => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let _ = jam_client::delete_voice_peer(&cfg, &ident.id_token, code, &ident.uid);
                                jam_client::delete_outgoing_voice_signals(&cfg, &ident.id_token, code, &ident.uid);
                                let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                if let Ok(peers) = jam_client::list_voice_peers(&cfg, &ident.id_token, code, now_srv) {
                                    let _ = events.send(Event::JamVoiceUpdated {
                                        peers,
                                        signals: Vec::new(),
                                    });
                                }
                            }
                            worker_in_voice = false;
                            worker_voice_sid.clear();
                            worker_voice_joined_ms = 0;
                            worker_voice_speaking = false;
                            let _ = events.send(Event::JamVoiceLeft);
                        }
                        JamCmd::UpdateVoiceState {
                            muted,
                            deafened,
                            speaking,
                            role_name,
                            role_color,
                        } => {
                            worker_voice_muted = muted;
                            worker_voice_deafened = deafened;
                            worker_voice_speaking = speaking;
                            worker_voice_role_name = role_name.clone();
                            worker_voice_role_color = role_color.clone();
                            if worker_in_voice
                                && let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref())
                            {
                                let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                let _ = jam_client::update_voice_peer_state(
                                    &cfg,
                                    ident,
                                    code,
                                    &role_name,
                                    &role_color,
                                    &worker_voice_sid,
                                    worker_voice_joined_ms,
                                    muted,
                                    deafened,
                                    speaking,
                                    now_srv,
                                );
                                last_voice_hb_at = Instant::now();
                            }
                        }
                        JamCmd::SendVoiceSignal {
                            to_uid,
                            session_id,
                            kind,
                            sdp,
                        } => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                let _ = jam_client::send_voice_signal(
                                    &cfg,
                                    ident,
                                    code,
                                    &to_uid,
                                    &session_id,
                                    &kind,
                                    &sdp,
                                    now_srv,
                                );
                            }
                        }
                        JamCmd::ReportSyncReady {
                            epoch,
                            status,
                            resolved_track_id,
                        } => {
                            if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.as_deref()) {
                                if let Ok(room) = jam_client::report_sync_ready(
                                    &cfg,
                                    ident,
                                    code,
                                    &epoch,
                                    &status,
                                    &resolved_track_id,
                                    &mut clock,
                                    None,
                                ) {
                                    update_sync_flags(
                                        &room,
                                        &clock,
                                        &mut sync_preparing,
                                        &mut sync_future_go,
                                        &mut is_playing,
                                    );
                                    emit_room(
                                        &room,
                                        ident,
                                        &clock,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &events,
                                    );
                                }
                            }
                        }
                    }
                    if room_code.is_none() {
                        sync_preparing = false;
                        sync_future_go = false;
                        continue;
                    }
                }

                let poll_room_due = !had_cmd
                    || last_room_poll_at.is_none_or(|t| t.elapsed() >= room_wait);

                // Periodic adaptive poll when inside an active room
                if let (Some(ident), Some(code)) = (identity.as_ref(), room_code.clone()) {
                    let mut active_in_room = true;
                    if poll_room_due {
                        if clock.needs_resync(jam_client::local_now_ms()) {
                            let _ = jam_client::calibrate_clock(&cfg, &ident.id_token, &mut clock);
                        }
                        let do_hb = last_heartbeat.elapsed() >= Duration::from_secs(12);
                        let refresh_members = do_hb
                            || cached_members.is_empty()
                            || cached_members_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(5));
                        let cached_slice = (!refresh_members).then_some(cached_members.as_slice());
                        last_room_poll_at = Some(Instant::now());
                        match jam_client::fetch_room_state_fast(&cfg, &ident.id_token, &code, &mut clock, cached_slice) {
                            Ok(room) => {
                                if refresh_members {
                                    cached_members = room.members.clone();
                                    cached_members_at = Some(Instant::now());
                                }
                                let superseded = room
                                    .state
                                    .member_sessions
                                    .get(&ident.uid)
                                    .is_some_and(|s| s.session_id != client_session_id);
                                let missing_member = refresh_members
                                    && !room.members.is_empty()
                                    && !room.members.iter().any(|m| m.uid == ident.uid);
                                if superseded {
                                    leave_local(
                                        &mut room_code,
                                        &mut is_playing,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &mut cached_members,
                                        &mut cached_members_at,
                                        &mut worker_in_voice,
                                        &mut worker_voice_sid,
                                        &mut worker_voice_joined_ms,
                                        &mut last_room_poll_at,
                                        &mut last_chat_poll_at,
                                        &mut last_voice_poll_at,
                                    );
                                    let _ = events.send(Event::JamKicked(
                                        "Tài khoản này vừa tham gia Sora Jam ở thiết bị khác — thiết bị này đã thoát phòng.".into(),
                                    ));
                                    active_in_room = false;
                                } else if room.state.is_kicked(&ident.uid) || missing_member {
                                    if worker_in_voice {
                                        let _ = jam_client::delete_voice_peer(&cfg, &ident.id_token, &code, &ident.uid);
                                        jam_client::delete_outgoing_voice_signals(&cfg, &ident.id_token, &code, &ident.uid);
                                    }
                                    leave_local(
                                        &mut room_code,
                                        &mut is_playing,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &mut cached_members,
                                        &mut cached_members_at,
                                        &mut worker_in_voice,
                                        &mut worker_voice_sid,
                                        &mut worker_voice_joined_ms,
                                        &mut last_room_poll_at,
                                        &mut last_chat_poll_at,
                                        &mut last_voice_poll_at,
                                    );
                                    let _ = events.send(Event::JamKicked(
                                        "Bạn đã bị mời khỏi phòng Sora Jam.".into(),
                                    ));
                                    active_in_room = false;
                                } else {
                                    if do_hb {
                                        let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                        let _ = jam_client::heartbeat_member(&cfg, ident, &code, now_srv);
                                        last_heartbeat = Instant::now();
                                    }
                                    let mut final_room = room;
                                    if final_room.state.playback.sync_phase == "preparing" {
                                        let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                                        let summary = jam::evaluate_sync_barrier(
                                            &final_room.state.playback,
                                            &final_room.members,
                                            now_srv,
                                            &final_room.host_uid,
                                        );
                                        if summary.should_commit_go {
                                            let cached_slice = (!cached_members.is_empty()).then_some(cached_members.as_slice());
                                            if let Ok(go_room) = jam_client::commit_sync_go(
                                                &cfg,
                                                ident,
                                                &code,
                                                &final_room.state.playback.track_epoch,
                                                &mut clock,
                                                cached_slice,
                                            ) {
                                                final_room = go_room;
                                            }
                                        }
                                    }
                                    update_sync_flags(
                                        &final_room,
                                        &clock,
                                        &mut sync_preparing,
                                        &mut sync_future_go,
                                        &mut is_playing,
                                    );
                                    emit_room(
                                        &final_room,
                                        ident,
                                        &clock,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &events,
                                    );
                                }
                            }
                            Err(err) => {
                                if err.contains("đã đóng") || err.contains("không tồn tại") {
                                    if worker_in_voice {
                                        let _ = jam_client::delete_voice_peer(&cfg, &ident.id_token, &code, &ident.uid);
                                        jam_client::delete_outgoing_voice_signals(&cfg, &ident.id_token, &code, &ident.uid);
                                    }
                                    leave_local(
                                        &mut room_code,
                                        &mut is_playing,
                                        &mut seen_reactions,
                                        &mut first_room_snapshot,
                                        &mut cached_members,
                                        &mut cached_members_at,
                                        &mut worker_in_voice,
                                        &mut worker_voice_sid,
                                        &mut worker_voice_joined_ms,
                                        &mut last_room_poll_at,
                                        &mut last_chat_poll_at,
                                        &mut last_voice_poll_at,
                                    );
                                    let _ = events.send(Event::JamKicked(err));
                                    active_in_room = false;
                                }
                            }
                        }
                    }

                    if active_in_room && last_chat_poll_at.is_none_or(|t| t.elapsed() >= Duration::from_millis(1500)) {
                        last_chat_poll_at = Some(Instant::now());
                        if let Ok(msgs) = jam_client::list_chat_messages(&cfg, &ident.id_token, &code) {
                            let _ = events.send(Event::JamChatUpdated(msgs));
                        }
                    }

                    let voice_interval = Duration::from_millis(if worker_in_voice { 950 } else { 2200 });
                    if active_in_room && last_voice_poll_at.is_none_or(|t| t.elapsed() >= voice_interval) {
                        last_voice_poll_at = Some(Instant::now());
                        let now_srv = clock.server_now_ms(jam_client::local_now_ms()).max(0);
                        if worker_in_voice
                            && last_voice_hb_at.elapsed() >= Duration::from_millis(jam::VOICE_HEARTBEAT_INTERVAL_MS as u64)
                        {
                            let _ = jam_client::update_voice_peer_state(
                                &cfg,
                                ident,
                                &code,
                                &worker_voice_role_name,
                                &worker_voice_role_color,
                                &worker_voice_sid,
                                worker_voice_joined_ms,
                                worker_voice_muted,
                                worker_voice_deafened,
                                worker_voice_speaking,
                                now_srv,
                            );
                            last_voice_hb_at = Instant::now();
                        }
                        if let Ok(peers) = jam_client::list_voice_peers(&cfg, &ident.id_token, &code, now_srv) {
                            let signals = if worker_in_voice {
                                jam_client::list_voice_signals_for_uid(&cfg, &ident.id_token, &code, &ident.uid)
                                    .unwrap_or_default()
                            } else {
                                Vec::new()
                            };
                            let _ = events.send(Event::JamVoiceUpdated { peers, signals });
                        }
                    }
                }
            }
        });
    tx
}

fn report_jam_ready(state: &mut State, epoch: &str, status: &str, resolved_track_id: &str) {
    if epoch.is_empty() {
        return;
    }
    if state.jam_reported_epoch == epoch && state.jam_reported_status == status {
        return;
    }
    state.jam_reported_epoch = epoch.to_owned();
    state.jam_reported_status = status.to_owned();
    if let Some(tx) = &state.jam_tx {
        let _ = tx.send(JamCmd::ReportSyncReady {
            epoch: epoch.to_owned(),
            status: status.to_owned(),
            resolved_track_id: resolved_track_id.to_owned(),
        });
    }
}

fn reset_jam_sync_transient(state: &mut State) {
    state.jam_reported_epoch.clear();
    state.jam_reported_status.clear();
    state.jam_hold_paused_epoch.clear();
    state.jam_scheduled_epoch.clear();
    state.jam_scheduled_start_at = None;
    state.jam_failed_track_id.clear();
    state.jam_prewarm_sig.clear();
    state.jam_locked_ticks = 0;
}

fn prewarm_jam_top_queue(
    state: &mut State,
    downloads: &Downloads,
    events: &mpsc::Sender<Event>,
) {
    let Some(room) = &state.jam_room else {
        return;
    };
    if state.settings.offline || room.state.queue.is_empty() {
        return;
    }
    let sig: String = room
        .state
        .queue
        .iter()
        .take(2)
        .map(|it| it.track.id.as_str())
        .collect::<Vec<_>>()
        .join(",");
    if sig.is_empty() || sig == state.jam_prewarm_sig {
        return;
    }
    state.jam_prewarm_sig = sig;
    for (idx, item) in room.state.queue.iter().take(2).enumerate() {
        let next_id = item.track.id.clone();
        if next_id.is_empty()
            || downloads.audio_path(&next_id).is_some()
            || !stream_resolver::valid_video_id(&next_id)
        {
            continue;
        }
        let next_track = Track::from(&item.track);
        if idx == 0 {
            state.jam_prebuffered_id = next_id.clone();
            let ev_stream = events.clone();
            let next_id_ev = next_id.clone();
            stream_proxy::prefetch_next_track(next_id.clone(), move |proxy_url| {
                let _ = ev_stream.send(Event::NextStreamReady(next_id_ev, proxy_url, None));
            });
        } else {
            let next_id_bg = next_id.clone();
            let title = next_track.title.clone();
            let artist = next_track.artist.clone();
            let duration = next_track.duration;
            let _ = std::thread::Builder::new()
                .name("sora-jam-prewarm-q1".into())
                .spawn(move || {
                    let _ = stream_resolver::resolve_with_fallback(
                        &next_id_bg,
                        &title,
                        &artist,
                        duration,
                        false,
                        None,
                    );
                });
        }
        if !state.jam_prebuffered_lyrics.contains_key(&next_id) {
            let ev_lyr = events.clone();
            let _ = std::thread::Builder::new()
                .name("sora-jam-next-lyrics".into())
                .spawn(move || {
                    if let Ok(lyr) = lyrics::lookup(None, &next_track)
                        && !lyr.is_empty()
                    {
                        let _ = ev_lyr.send(Event::JamNextLyricsReady(next_id, lyr));
                    }
                });
        }
    }
}

fn run_jam_drift_pll(ui: &SoraWindow, state: &mut State, controls: &mpsc::Sender<Command>) {
    let Some(pb) = state.jam_room.as_ref().map(|r| r.state.playback.clone()) else {
        return;
    };
    if pb.sync_phase == "preparing" || state.jam_scheduled_start_at.is_some() {
        return;
    }
    let srv_now = jam_client::local_now_ms().saturating_add(state.jam_clock_offset_ms);
    if pb.is_playing && pb.anchor_server_ms.saturating_sub(srv_now) > 60 {
        return;
    }
    let Some(jam_track) = &pb.track else {
        return;
    };
    let Some(cur) = state.queue.current() else {
        return;
    };
    if cur.id != jam_track.id {
        return;
    }

    if state.opening {
        let lbl = if pb.is_playing {
            "Đang tải nhạc…".to_owned()
        } else {
            format!("RTT {}ms", state.jam_rtt_ms)
        };
        ui.set_jam_latency_ms(state.jam_rtt_ms.min(9999) as i32);
        ui.set_jam_sync_label(lbl.into());
        return;
    }
    if !state.loaded {
        return;
    }

    let raw_target_ms =
        jam::compute_target_ms(&pb, jam_client::local_now_ms(), state.jam_clock_offset_ms);
    let target_ms = (raw_target_ms as i64 + i64::from(state.jam_audio_offset_ms)).max(0) as u64;
    let actual_ms = u64::from(state.last_elapsed_ms);
    let abs_drift = target_ms.abs_diff(actual_ms);
    let base_speed = f32::from(state.settings.speed) / 100.0;

    let sync_lbl = if !pb.is_playing {
        if abs_drift > 900
            && state
                .jam_last_drift_seek_at
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(2500))
        {
            let seek_u32 = target_ms.min(u32::MAX as u64) as u32;
            state.last_elapsed_ms = seek_u32;
            state.pending_seek_ms = seek_u32;
            state.jam_last_drift_seek_at = Some(Instant::now());
            suppress_jam_broadcast(state, 2000);
            let _ = controls.send(Command::Seek(seek_u32));
        }
        format!("RTT {}ms", state.jam_rtt_ms)
    } else if state.playing_active {
        let settle_ok = state
            .jam_last_drift_seek_at
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(2500));
        match jam::compute_drift_action(target_ms, actual_ms) {
            jam::DriftAction::None => {
                if (state.jam_last_speed_factor - 1.0).abs() > 0.008 {
                    state.jam_last_speed_factor = 1.0;
                    let _ = controls.send(Command::SetSpeed(base_speed));
                }
            }
            jam::DriftAction::NudgeSpeed(factor) => {
                let factor_f32 = factor as f32;
                if (state.jam_last_speed_factor - factor_f32).abs() > 0.008 {
                    state.jam_last_speed_factor = factor_f32;
                    let _ = controls.send(Command::SetSpeed((base_speed * factor_f32).clamp(0.5, 2.0)));
                }
            }
            jam::DriftAction::Seek(seek_ms) => {
                if settle_ok {
                    let seek_u32 = seek_ms.min(u32::MAX as u64) as u32;
                    state.last_elapsed_ms = seek_u32;
                    state.pending_seek_ms = seek_u32;
                    state.jam_last_drift_seek_at = Some(Instant::now());
                    state.jam_last_speed_factor = 1.0;
                    suppress_jam_broadcast(state, 2000);
                    let _ = controls.send(Command::SetSpeed(base_speed));
                    let _ = controls.send(Command::Seek(seek_u32));
                }
            }
        }
        if abs_drift <= 60 {
            format!("Khớp {abs_drift}ms")
        } else if abs_drift <= 900 {
            format!("Tinh chỉnh {abs_drift}ms")
        } else {
            format!("Đang tua {abs_drift}ms")
        }
    } else {
        format!("RTT {}ms", state.jam_rtt_ms)
    };

    state.jam_last_pll_at = Some(Instant::now());
    ui.set_jam_latency_ms(if pb.is_playing && state.playing_active {
        abs_drift.min(9999) as i32
    } else {
        state.jam_rtt_ms.min(9999) as i32
    });
    ui.set_jam_sync_label(sync_lbl.into());
}

fn apply_jam_room_sync(
    ui: &SoraWindow,
    state: &mut State,
    downloads: &Downloads,
    controls: &mpsc::Sender<Command>,
    events: &mpsc::Sender<Event>,
) {
    let Some(room) = state.jam_room.clone() else {
        return;
    };
    let pb = &room.state.playback;
    let prev_offset = state.jam_lyric_offset_ms;
    state.jam_lyric_offset_ms = pb.lyric_offset_ms;
    if prev_offset != pb.lyric_offset_ms {
        let idx = compute_active_lyric_idx(state, state.last_elapsed_ms);
        if ui.get_active_lyric() != idx {
            ui.set_active_lyric(idx);
        }
    }

    let Some(jam_track) = &pb.track else {
        return;
    };
    if jam_track.id.trim().is_empty() {
        return;
    }

    prewarm_jam_top_queue(state, downloads, events);

    let srv_now = jam_client::local_now_ms().saturating_add(state.jam_clock_offset_ms);
    let raw_target_ms =
        jam::compute_target_ms(&pb, jam_client::local_now_ms(), state.jam_clock_offset_ms);
    let target_ms = (raw_target_ms as i64 + i64::from(state.jam_audio_offset_ms)).max(0) as u64;
    let track_changed = state.jam_applied_track_id != jam_track.id;

    // Phase 1: Ready-Barrier (everyone preloads muted & paused, then reports "r" or "f").
    if pb.sync_phase == "preparing" {
        state.jam_scheduled_start_at = None;
        state.jam_scheduled_epoch.clear();
        let summary = jam::evaluate_sync_barrier(
            pb,
            &room.members,
            srv_now,
            &room.host_uid,
        );
        let secs = ((summary.deadline_remaining_ms as f64) / 1000.0).ceil().max(0.0) as u64;
        let lbl = format!("Chờ sẵn sàng {}/{} ({secs}s)", summary.ready_count, summary.active_count);
        ui.set_jam_sync_label(lbl.into());
        if track_changed {
            suppress_jam_broadcast(state, 5000);
            let mut track = Track::from(jam_track);
            if let Some(cached_lyrics) = state.jam_prebuffered_lyrics.remove(&track.id) {
                track.lyrics = Some(cached_lyrics);
            }
            state.jam_applied_track_id = track.id.clone();
            state.jam_applied_is_playing = false;
            state.jam_failed_track_id.clear();
            state.jam_hold_paused_epoch = pb.track_epoch.clone();
            state.jam_last_drift_seek_at = None;
            state.jam_last_speed_factor = 1.0;
            state.queue.replace(vec![track], 0);
            let _ = controls.send(Command::SetVolume(0.0));
            let ep = pb.track_epoch.clone();
            report_jam_ready(state, &ep, "b", "");
            play_from(ui, state, downloads, controls, events, 0, false, false);
            request_lyrics(ui, state, events);
        } else if state.jam_failed_track_id == jam_track.id {
            let ep = pb.track_epoch.clone();
            report_jam_ready(state, &ep, "f", "");
            ui.set_jam_sync_label("Lỗi tải bài • Bấm Thử lại".into());
        } else if state.loaded && !state.opening && state.jam_hold_paused_epoch.is_empty() {
            if state.playing_active {
                let _ = controls.send(Command::Pause);
            }
            let ep = pb.track_epoch.clone();
            report_jam_ready(state, &ep, "r", "");
        }
        return;
    }

    // Phase 2A: Future scheduled GO timestamp (all clients start together at t=0).
    let future_lead_ms = pb.anchor_server_ms.saturating_sub(srv_now);
    if pb.is_playing && future_lead_ms > 60 {
        let sched_changed = state.jam_scheduled_epoch != pb.track_epoch
            || state.jam_scheduled_start_at.is_none();
        if track_changed {
            suppress_jam_broadcast(state, 4000);
            let mut track = Track::from(jam_track);
            if let Some(cached_lyrics) = state.jam_prebuffered_lyrics.remove(&track.id) {
                track.lyrics = Some(cached_lyrics);
            }
            state.jam_applied_track_id = track.id.clone();
            state.jam_applied_is_playing = false;
            state.jam_hold_paused_epoch.clear();
            state.jam_last_speed_factor = 1.0;
            state.queue.replace(vec![track], 0);
            let _ = controls.send(Command::SetVolume(0.0));
            play_from(ui, state, downloads, controls, events, 0, false, false);
            request_lyrics(ui, state, events);
        }
        if sched_changed {
            state.jam_scheduled_epoch = pb.track_epoch.clone();
            state.jam_scheduled_start_at =
                Some(Instant::now() + Duration::from_millis(future_lead_ms as u64));
            if state.loaded && !state.opening && state.playing_active {
                let _ = controls.send(Command::Pause);
            }
        }
        let lbl = format!("Phát sau {:.1}s…", (future_lead_ms as f64) / 1000.0);
        ui.set_jam_sync_label(lbl.into());
        return;
    }

    // Clear any stale scheduled start or hold-pause once no longer preparing/future-scheduled.
    if !pb.is_playing {
        state.jam_scheduled_start_at = None;
        state.jam_scheduled_epoch.clear();
    }
    if !state.jam_hold_paused_epoch.is_empty() && pb.sync_phase != "preparing" {
        state.jam_hold_paused_epoch.clear();
        let vol = f32::from(state.settings.volume) / 100.0;
        let _ = controls.send(Command::SetVolume(vol));
    }

    if track_changed {
        suppress_jam_broadcast(state, 3500);
        let mut track = Track::from(jam_track);
        if let Some(cached_lyrics) = state.jam_prebuffered_lyrics.remove(&track.id) {
            track.lyrics = Some(cached_lyrics);
        }
        state.jam_applied_track_id = track.id.clone();
        state.jam_applied_is_playing = pb.is_playing;
        state.jam_last_drift_seek_at = Some(Instant::now());
        state.jam_last_speed_factor = 1.0;
        state.queue.replace(vec![track], 0);
        if pb.is_playing {
            play_from(
                ui,
                state,
                downloads,
                controls,
                events,
                target_ms.min(u32::MAX as u64) as u32,
                false,
                false,
            );
            ui.set_jam_sync_label("Đang tải nhạc…".into());
        } else {
            render_track(ui, state);
            ui.set_elapsed(target_ms as f32);
            let _ = controls.send(Command::Pause);
        }
        request_lyrics(ui, state, events);
        return;
    }

    if state.opening {
        ui.set_jam_sync_label(if pb.is_playing {
            "Đang tải nhạc…".into()
        } else {
            format!("RTT {}ms", state.jam_rtt_ms).into()
        });
        return;
    }

    if pb.is_playing && !state.loaded {
        suppress_jam_broadcast(state, 3500);
        state.jam_applied_is_playing = true;
        play_from(
            ui,
            state,
            downloads,
            controls,
            events,
            target_ms.min(u32::MAX as u64) as u32,
            false,
            false,
        );
        request_lyrics(ui, state, events);
        ui.set_jam_sync_label("Đang tải nhạc…".into());
        return;
    }

    if state.jam_applied_is_playing != pb.is_playing {
        suppress_jam_broadcast(state, 2500);
        state.jam_applied_is_playing = pb.is_playing;
        if pb.is_playing {
            if !state.playing_active {
                let _ = controls.send(Command::Toggle);
            }
        } else if state.loaded && state.playing_active {
            let _ = controls.send(Command::Pause);
        }
        return;
    }

    run_jam_drift_pll(ui, state, controls);
}

fn save_library(ui: &SoraWindow, state: &mut State) {
    if let Err(error) = state.library.save(&state.library_path) {
        ui.set_status(format!("Không lưu được thư viện: {error}").into());
    }
    sync_hub_counts(ui, state);
    mark_sora_dirty(state);
    sync_sora_account_ui(ui, state);
}

fn refresh_account(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    if state.settings.offline || !ytm_auth::is_authenticated() {
        return;
    }
    state.google_generation += 1;
    let generation = state.google_generation;
    let sender = sender.clone();
    ui.set_account_busy(true);
    std::thread::spawn(move || {
        let info = youtube::fetch_account_info();
        let _ = sender.send(Event::YtmAccount(generation, info));
    });
}

fn store_ytm_session(ui: &SoraWindow, state: &mut State, session: Option<ytm_auth::YtmSession>) {
    if ytm_auth::YtmSession::save(&state.ytm_session_path, session.as_ref()).is_err() {
        ui.set_account_notice("Không lưu được phiên YouTube Music trên thiết bị.".into());
    }
    ytm_auth::set_active(session.clone());
    state.ytm_session = ytm_auth::active();
    let display = state.ytm_session.as_ref().map_or("", |s| {
        if s.name.is_empty() {
            "YouTube Music"
        } else {
            s.name.as_str()
        }
    });
    ui.set_google_name(display.into());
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
        needs_source: false,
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

fn patch_cover_rows<'a>(
    model: &VecModel<SongRow>,
    thumbs: impl Iterator<Item = &'a str>,
    target_url: &str,
    artwork: &slint::Image,
) {
    for (index, thumb) in thumbs.enumerate() {
        if thumb == target_url
            && let Some(mut existing) = model.row_data(index)
        {
            existing.artwork = artwork.clone();
            existing.has_art = true;
            model.set_row_data(index, existing);
        }
    }
}

fn render_downloads(ui: &SoraWindow, state: &mut State) {
    state
        .downloaded
        .sort_by(|left, right| left.track.title.cmp(&right.track.title));
    let bytes: u64 = state.downloaded.iter().map(|entry| entry.bytes).sum();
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
            state
                .saved_tracks(local)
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

fn save_settings(ui: &SoraWindow, state: &mut State) {
    if let Err(error) = state.settings.save(&state.settings_path) {
        ui.set_status(format!("Không lưu được cài đặt: {error}").into());
    }
    mark_sora_dirty(state);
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
    for entry in state.downloaded.iter().filter(|entry| matches(&entry.track)) {
        if let Ok(url) = url::Url::from_file_path(&entry.audio_path)
            && seen.insert(entry.track.id.as_str())
        {
            songs.push(Song {
                track: entry.track.clone(),
                stream_url: url,
                download_url: None,
                format: None,
            });
        }
    }
    if !state.settings.offline {
        for song in state
            .catalog
            .iter()
            .chain(&state.ytm_home)
            .filter(|song| matches(&song.track))
        {
            if seen.insert(song.track.id.as_str()) {
                songs.push(song.clone());
            }
        }
    }
    state.visible = songs;
    update_catalog_rows(state, &state.visible, &state.search_rows);
}

fn request_covers(state: &State, urls: impl IntoIterator<Item = String>) {
    if state.settings.offline {
        return;
    }
    let (Some(pool), Some(tx)) = (state.cover_pool.as_ref(), state.cover_tx.as_ref()) else {
        return;
    };
    for url in urls {
        if !url.is_empty() && !state.covers.contains_key(&url) {
            pool.enqueue(state.cover_generation, url, tx.clone());
        }
    }
}

fn apply_ambient_for_current(ui: &SoraWindow, state: &State) {
    let theme = ui.global::<Theme>();
    if let Some((r, g, b)) = state.cover_ambients.get(&state.cover_for) {
        theme.set_ambient_color(slint::Color::from_rgb_u8(*r, *g, *b));
    } else if !theme.get_has_wallpaper() {
        theme.set_ambient_color(slint::Color::from_rgb_u8(38, 56, 72));
    }
}

fn apply_now_backdrop(ui: &SoraWindow, state: &State) {
    let theme = ui.global::<Theme>();
    if let Some(bg) = state.cover_backdrops.get(&state.cover_for) {
        theme.set_now_backdrop(bg.clone());
        theme.set_has_now_backdrop(true);
    } else {
        theme.set_now_backdrop(slint::Image::default());
        theme.set_has_now_backdrop(false);
    }
}

#[allow(dead_code)]
fn greeting_text() -> &'static str {
    let hour = (now_unix_i64() + 7 * 3600).rem_euclid(86400) / 3600;
    match hour {
        5..=10 => "Chào buổi sáng",
        11..=13 => "Chào buổi trưa",
        14..=17 => "Chào buổi chiều",
        _ => "Chào buổi tối",
    }
}

fn apply_anime_wallpaper(ui: &SoraWindow, state: &mut State, id: &str) {
    let theme = ui.global::<Theme>();
    if id.is_empty() {
        theme.set_has_wallpaper(false);
        theme.set_wallpaper(slint::Image::default());
        theme.set_active_anime_id("".into());
        theme.set_active_anime_name("".into());
        state.settings.anime_wallpaper.clear();
        apply_ambient_for_current(ui, state);
        save_settings(ui, state);
        return;
    }
    let Some(spec) = ANIME_PRESETS.iter().find(|s| s.id == id) else {
        return;
    };
    theme.set_active_anime_id(spec.id.into());
    theme.set_active_anime_name(spec.name.into());
    theme.set_anime_accent(parse_hex_color(spec.accent));
    theme.set_anime_tint(parse_hex_color(spec.bg_tint));
    theme.set_ambient_color(parse_hex_color(spec.accent));
    state.settings.anime_wallpaper = spec.id.to_owned();
    save_settings(ui, state);

    let wp_url = anime_thumb_url(spec.id, 1200);
    if let Some(img) = state.covers.get(&wp_url) {
        theme.set_wallpaper(img.clone());
        theme.set_has_wallpaper(true);
    } else {
        let thumb_url = anime_thumb_url(spec.id, 400);
        if let Some(preview) = state.covers.get(&thumb_url) {
            theme.set_wallpaper(preview.clone());
            theme.set_has_wallpaper(true);
        }
        request_covers(state, [wp_url]);
    }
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
        && let Ok(songs) = source.search(query)
        && !songs.is_empty()
    {
        return Ok(songs);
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
    let Some(seed) = state.queue.current().cloned() else {
        return;
    };
    if state.settings.offline || !stream_resolver::valid_video_id(&seed.id) {
        return;
    }
    let source = state.desktop.clone();
    let generation = state.playback_generation;
    state.search_radio_generation = Some(generation);
    let excluded_ids: HashSet<String> = state
        .queue
        .tracks()
        .iter()
        .map(|t| t.id.clone())
        .collect();
    let history = History::read(&state.data_dir.join("listening.json")).unwrap_or_default();
    let mut completed_ids: HashSet<String> = HashSet::new();
    let mut early_skipped_ids: HashSet<String> = HashSet::new();
    for sess in history.sessions() {
        let dur_ms = u64::from(sess.track.duration).saturating_mul(1000);
        if sess.milliseconds >= 60_000 || (dur_ms > 0 && sess.milliseconds >= dur_ms * 8 / 10) {
            completed_ids.insert(sess.track.id.clone());
        } else if sess.milliseconds > 0 && sess.milliseconds < 25_000 {
            early_skipped_ids.insert(sess.track.id.clone());
        }
    }
    for cid in &completed_ids {
        early_skipped_ids.remove(cid);
    }
    let bad_ids = stream_resolver::bad_video_ids();
    let sender = sender.clone();
    std::thread::spawn(move || {
        let raw_tracks = if let Some(source) = source {
            source
                .search_radio(&seed)
                .ok()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| youtube::radio_next(&seed.id, 30).unwrap_or_default())
        } else {
            youtube::radio_next(&seed.id, 30).unwrap_or_default()
        };
        let tracks = sora_mobile_core::mood_flow::filter_and_rank_radio(
            raw_tracks,
            &seed.id,
            &seed.title,
            &seed.artist,
            seed.duration,
            &excluded_ids,
            &early_skipped_ids,
            &bad_ids,
            2,
            18,
        );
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
    render_collections(state, &state.featured_collections, &state.featured_rows);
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

fn song_from_track(state: &State, track: Track) -> Song {
    if let Some(desktop) = state.desktop.as_ref()
        && track.source == "sora-pc"
        && let Some(song) = desktop.song(track.clone())
    {
        return song;
    }
    let watch = url::Url::parse(&format!("https://music.youtube.com/watch?v={}", track.id))
        .unwrap_or_else(|_| url::Url::parse("https://music.youtube.com/").expect("static"));
    let dl = if stream_resolver::valid_video_id(&track.id) {
        Some(watch.clone())
    } else {
        None
    };
    Song {
        track,
        stream_url: watch,
        download_url: dl,
        format: None,
    }
}

fn fetch_library(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    let id = state.library_id.clone();
    let kind = state.library_kind;
    ui.set_library_playlists(matches!(kind, Some(LibraryKind::Playlists)));
    let is_device_pl = id.as_ref().is_some_and(|id| id.starts_with("mobpl_"));
    let is_pc_pl = id.as_ref().is_some_and(|id| id.starts_with("localpl_"));
    ui.set_playlist_local(is_device_pl || is_pc_pl);
    ui.set_playlist_editable(!state.settings.offline);
    state.library_generation += 1;
    let generation = state.library_generation;
    state.library_songs.clear();
    ui.set_library_download_count(0);
    ui.set_library_subtitle("".into());
    ui.set_library_loading(false);
    ui.set_library_can_save(false);
    ui.set_library_saved(false);
    if id.is_none() {
        state.library_collections.clear();
        state.library_meta = None;
        render_collections(state, &state.library_collections, &state.collection_rows);
    }
    state.library_rows.set_vec(Vec::new());

    // Handle on-device playlist directly
    if let Some(pl_id) = id.as_deref().filter(|s| s.starts_with("mobpl_")) {
        if let Some(pl) = state.library.playlist(pl_id).cloned() {
            ui.set_library_title(pl.title.as_str().into());
            ui.set_library_subtitle(format!("{} bài hát · Trên thiết bị", pl.tracks.len()).into());
            ui.set_library_status("".into());
            let urls: Vec<_> = pl.tracks.iter().take(12).map(|t| t.thumbnail.clone()).collect();
            request_covers(state, urls);
            state.library_songs = pl.tracks.into_iter().map(|t| song_from_track(state, t)).collect();
            update_catalog_rows(state, &state.library_songs, &state.library_rows);
            let available = state
                .library_songs
                .iter()
                .filter(|song| state.download_action(&song.track.id, song.download_url.is_some()).1)
                .count();
            ui.set_library_download_count(available as i32);
        } else {
            ui.set_library_status("Không tìm thấy playlist trên thiết bị".into());
        }
        return;
    }

    // Handle Liked Songs (merge on-device + signed-in YouTube Music Liked Songs)
    if matches!(kind, Some(LibraryKind::Liked)) && id.is_none() && state.desktop.is_none() {
        let liked = state.library.liked.clone();
        if !liked.is_empty() {
            ui.set_library_subtitle(format!("{} bài hát đã thích", liked.len()).into());
            ui.set_library_status("".into());
            let urls: Vec<_> = liked.iter().take(12).map(|t| t.thumbnail.clone()).collect();
            request_covers(state, urls);
            state.library_songs = liked.iter().cloned().map(|t| song_from_track(state, t)).collect();
            update_catalog_rows(state, &state.library_songs, &state.library_rows);
            let available = state
                .library_songs
                .iter()
                .filter(|song| state.download_action(&song.track.id, song.download_url.is_some()).1)
                .count();
            ui.set_library_download_count(available as i32);
        }
        if !state.settings.offline && ytm_auth::is_authenticated() {
            if liked.is_empty() {
                ui.set_library_status("Đang tải bài hát đã thích từ YouTube Music…".into());
            }
            ui.set_library_loading(true);
            let sender = sender.clone();
            std::thread::spawn(move || {
                let result = youtube::fetch_liked_songs()
                    .map(|songs| LibraryContent::Tracks {
                        title: "Liked Songs".into(),
                        subtitle: if songs.is_empty() {
                            String::new()
                        } else {
                            format!("{} bài hát đã thích", songs.len())
                        },
                        songs,
                    })
                    .map_err(|error| error.to_string());
                let _ = sender.send(Event::Library(generation, result));
            });
            return;
        }
        if liked.is_empty() {
            ui.set_library_status(if state.settings.offline {
                "Đang bật Offline · Chưa có bài hát đã thích trên máy".into()
            } else {
                "Chưa có bài hát đã thích. Đăng nhập Google trong Cài đặt hoặc chạm ♥ để lưu bài.".into()
            });
        }
        return;
    }

    // Standalone album/artist/playlist detail browse (Search, Home, Saved, or personal YTM playlists)
    if let (Some(col_id), Some(kind)) = (id.clone(), kind)
        && state.desktop.is_none()
    {
        if matches!(kind, LibraryKind::Albums | LibraryKind::Artists) {
            ui.set_library_can_save(true);
            let is_saved = match kind {
                LibraryKind::Albums => state.library.is_album_saved(&col_id),
                LibraryKind::Artists => state.library.is_artist_saved(&col_id),
                _ => false,
            };
            ui.set_library_saved(is_saved);
        }
        if state.settings.offline {
            ui.set_library_status("Tắt Offline để mở nội dung trực tuyến".into());
            return;
        }
        ui.set_library_status("Đang tải…".into());
        ui.set_library_loading(true);
        let sender = sender.clone();
        std::thread::spawn(move || {
            let result = youtube::browse_collection(kind, &col_id)
                .map(|detail| LibraryContent::Tracks {
                    title: detail.title,
                    subtitle: detail.subtitle,
                    songs: detail.songs,
                })
                .map_err(|error| error.to_string());
            let _ = sender.send(Event::Library(generation, result));
        });
        return;
    }

    // Standalone library collections (on-device + signed-in YouTube Music library)
    if id.is_none()
        && let Some(kind) = kind
        && state.desktop.is_none()
    {
        let on_device: Vec<Collection> = match kind {
            LibraryKind::Playlists => state
                .library
                .playlists
                .iter()
                .map(|pl| Collection {
                    id: pl.id.clone(),
                    title: pl.title.clone(),
                    subtitle: format!("{} bài hát · Trên thiết bị", pl.tracks.len()),
                    thumbnail: pl.tracks.first().map_or_else(String::new, |t| t.thumbnail.clone()),
                })
                .collect(),
            LibraryKind::Albums => state
                .library
                .saved_albums
                .iter()
                .map(|a| Collection {
                    id: a.id.clone(),
                    title: a.title.clone(),
                    subtitle: a.subtitle.clone(),
                    thumbnail: a.thumbnail.clone(),
                })
                .collect(),
            LibraryKind::Artists => state
                .library
                .saved_artists
                .iter()
                .map(|a| Collection {
                    id: a.id.clone(),
                    title: a.title.clone(),
                    subtitle: a.subtitle.clone(),
                    thumbnail: a.thumbnail.clone(),
                })
                .collect(),
            LibraryKind::Liked => Vec::new(),
        };
        if !on_device.is_empty() {
            let urls: Vec<_> = on_device.iter().take(12).map(|c| c.thumbnail.clone()).collect();
            request_covers(state, urls);
            state.library_collections = on_device.clone();
            render_collections(state, &state.library_collections, &state.collection_rows);
            ui.set_library_status("".into());
        }
        if !state.settings.offline && ytm_auth::is_authenticated() {
            if on_device.is_empty() {
                ui.set_library_status("Đang đồng bộ từ YouTube Music…".into());
            }
            ui.set_library_loading(true);
            let sender = sender.clone();
            std::thread::spawn(move || {
                let result = youtube::fetch_library_collections(kind)
                    .map(|mut remote| {
                        let mut seen: HashSet<String> = on_device.iter().map(|c| c.id.clone()).collect();
                        let mut merged = on_device;
                        for col in remote.drain(..) {
                            if seen.insert(col.id.clone()) {
                                merged.push(col);
                            }
                        }
                        LibraryContent::Collections(merged, true)
                    })
                    .map_err(|error| error.to_string());
                let _ = sender.send(Event::Library(generation, result));
            });
            return;
        }
        if on_device.is_empty() {
            let msg = if state.settings.offline {
                "Đang bật Offline · Chỉ hiển thị mục đã lưu trên máy"
            } else {
                match kind {
                    LibraryKind::Playlists => "Chưa có playlist. Bấm + Tạo playlist hoặc đăng nhập Google trong Cài đặt.",
                    LibraryKind::Albums => "Chưa lưu album nào. Đăng nhập Google trong Cài đặt để đồng bộ album của bạn.",
                    LibraryKind::Artists => "Chưa lưu nghệ sĩ nào. Đăng nhập Google trong Cài đặt để đồng bộ nghệ sĩ của bạn.",
                    LibraryKind::Liked => "Chưa có bài hát đã thích.",
                }
            };
            ui.set_library_status(msg.into());
        }
        return;
    }

    if state.settings.offline {
        ui.set_library_status("Tắt Offline để mở thư viện Sora PC".into());
        return;
    }
    let (Some(kind), Some(source)) = (kind, state.desktop.clone()) else {
        ui.set_library_status("Kết nối Sora PC để mở thư viện".into());
        return;
    };
    ui.set_library_status("Đang tải thư viện…".into());
    ui.set_library_loading(true);
    let sender = sender.clone();
    let google = state.google_account().cloned();
    let device_playlists = if matches!(kind, LibraryKind::Playlists) && id.is_none() {
        state
            .library
            .playlists
            .iter()
            .map(|pl| Collection {
                id: pl.id.clone(),
                title: pl.title.clone(),
                subtitle: format!("{} bài hát · Trên thiết bị", pl.tracks.len()),
                thumbnail: pl.tracks.first().map_or_else(String::new, |t| t.thumbnail.clone()),
            })
            .collect()
    } else {
        Vec::new()
    };
    std::thread::spawn(move || {
        let google_id = id.as_deref().and_then(|value| value.strip_prefix("google:"));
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
        let merged = match result {
            Ok(LibraryContent::Collections(mut items, auth)) => {
                let mut merged = device_playlists;
                merged.append(&mut items);
                Ok(LibraryContent::Collections(merged, auth))
            }
            other => other,
        };
        let _ = sender.send(Event::Library(generation, merged));
    });
}

fn update_audio_cache_ui(ui: &SoraWindow) {
    let (count, bytes) = stream_proxy::audio_cache_stats();
    if count == 0 && bytes == 0 {
        ui.set_audio_cache_status("".into());
    } else {
        let mb = (bytes as f64) / (1024.0 * 1024.0);
        ui.set_audio_cache_status(format!("Cache {count} bài ({mb:.1} MB)").into());
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct CachedHomeFeed {
    quick_picks: Vec<Track>,
    featured: Vec<CachedCollectionItem>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CachedCollectionItem {
    id: String,
    title: String,
    subtitle: String,
    thumbnail: String,
}

fn home_song_from_track(track: &Track) -> Option<Song> {
    if !youtube::valid_id(&track.id) {
        return None;
    }
    let url = url::Url::parse(&format!("https://music.youtube.com/watch?v={}", track.id)).ok()?;
    let mut clean = track.clone();
    clean.path = None;
    if !clean.thumbnail.starts_with("https://") {
        clean.thumbnail = format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", clean.id);
    } else {
        clean.thumbnail = youtube::upgrade_thumb_url(&clean.thumbnail, 544);
    }
    Some(Song {
        track: clean,
        download_url: Some(url.clone()),
        stream_url: url,
        format: None,
    })
}

fn account_seed_ids(state: &State, shuffle: bool) -> Vec<String> {
    let mut pool = Vec::new();
    let mut seen = HashSet::new();
    for track in state
        .library
        .home_picks
        .iter()
        .chain(state.library.liked.iter())
        .chain(state.queue.recent().iter())
        .chain(state.library.playlists.iter().flat_map(|pl| pl.tracks.iter()))
    {
        if youtube::valid_id(&track.id) && seen.insert(track.id.clone()) {
            pool.push(track.id.clone());
            if pool.len() >= 48 {
                break;
            }
        }
    }
    if pool.is_empty() {
        return pool;
    }
    if shuffle && pool.len() > 3 {
        let mut chosen = Vec::with_capacity(3);
        let start = fastrand::usize(..pool.len());
        let step = (pool.len() / 3).max(1);
        for k in 0..3 {
            let idx = (start + k * step) % pool.len();
            chosen.push(pool[idx].clone());
        }
        chosen
    } else {
        pool.into_iter().take(3).collect()
    }
}

fn load_home_cache(path: &Path) -> Option<(Vec<Song>, Vec<Collection>)> {
    let bytes = std::fs::read(path).ok()?;
    let parsed: CachedHomeFeed = serde_json::from_slice(&bytes).ok()?;
    let songs = parsed
        .quick_picks
        .into_iter()
        .filter_map(|track| {
            let url = url::Url::parse(&format!("https://music.youtube.com/watch?v={}", track.id)).ok()?;
            Some(Song {
                track,
                download_url: Some(url.clone()),
                stream_url: url,
                format: None,
            })
        })
        .collect::<Vec<_>>();
    let cols = parsed
        .featured
        .into_iter()
        .map(|item| Collection {
            id: item.id,
            title: item.title,
            subtitle: item.subtitle,
            thumbnail: item.thumbnail,
        })
        .collect::<Vec<_>>();
    (!songs.is_empty() || !cols.is_empty()).then_some((songs, cols))
}

fn save_home_cache(path: &Path, songs: &[Song], featured: &[Collection]) {
    let payload = CachedHomeFeed {
        quick_picks: songs.iter().take(40).map(|s| s.track.clone()).collect(),
        featured: featured
            .iter()
            .take(24)
            .map(|c| CachedCollectionItem {
                id: c.id.clone(),
                title: c.title.clone(),
                subtitle: c.subtitle.clone(),
                thumbnail: c.thumbnail.clone(),
            })
            .collect(),
    };
    if let Ok(encoded) = serde_json::to_vec(&payload) {
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, encoded).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

fn format_lyric_offset(offset: f64) -> String {
    let rounded = (offset * 10.0).round() / 10.0;
    if rounded.abs() < 0.05 {
        "0.0s".into()
    } else if rounded > 0.0 {
        format!("+{rounded:.1}s")
    } else {
        format!("{rounded:.1}s")
    }
}

fn patch_active_page_covers(ui: &SoraWindow, state: &mut State, url: &str, slint_img: &slint::Image) {
    let page = ui.get_page();
    let patch_home = page == 0;
    let patch_search = page == 1;
    let patch_downloads = page == 2 || page == 0;
    let patch_library = matches!(page, 7 | 8);
    let patch_recent = page == 11;
    if !patch_home && !patch_search && !patch_library && !patch_recent {
        state.covers_dirty = true;
    }
    if patch_home {
        patch_cover_rows(
            &state.home_rows,
            state.combined_home.iter().map(|s| s.track.thumbnail.as_str()),
            url,
            slint_img,
        );
        patch_cover_rows(
            &state.featured_rows,
            state.featured_collections.iter().map(|c| c.thumbnail.as_str()),
            url,
            slint_img,
        );
    }
    if patch_search {
        if state.search_collections.is_empty() {
            patch_cover_rows(
                &state.search_rows,
                state.visible.iter().map(|s| s.track.thumbnail.as_str()),
                url,
                slint_img,
            );
        } else {
            patch_cover_rows(
                &state.search_rows,
                state.search_collections.iter().map(|c| c.thumbnail.as_str()),
                url,
                slint_img,
            );
        }
    }
    if patch_library {
        patch_cover_rows(
            &state.library_rows,
            state.library_songs.iter().map(|s| s.track.thumbnail.as_str()),
            url,
            slint_img,
        );
        patch_cover_rows(
            &state.collection_rows,
            state.library_collections.iter().map(|c| c.thumbnail.as_str()),
            url,
            slint_img,
        );
    }
    if patch_downloads {
        patch_cover_rows(
            &state.download_rows,
            state.saved_tracks(false).map(|d| d.track.thumbnail.as_str()),
            url,
            slint_img,
        );
    }
    if patch_recent {
        patch_cover_rows(
            &state.recent_rows,
            state.queue.recent().iter().map(|t| t.thumbnail.as_str()),
            url,
            slint_img,
        );
    }
}

fn render_queue(ui: &SoraWindow, state: &State) {
    let queue = &state.queue;
    let cur = queue.current_index();
    ui.set_queue_current(cur.map_or(-1, |index| index as i32));
    let next_title = cur
        .and_then(|idx| queue.tracks().get(idx + 1))
        .map(|t| t.title.as_str())
        .unwrap_or("");
    ui.set_next_track_title(next_title.into());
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
            .map(|track| track_row(state, track, "", false))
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
    let days = summary
        .daily
        .into_iter()
        .map(|(label, ms)| ListeningDay {
            label: label.into(),
            value: listening_duration(ms).into(),
            progress: ms as f32 / max as f32,
        })
        .collect::<Vec<_>>();
    let mut tracks = Vec::new();
    state.listening_tracks.clear();
    for (track, plays) in summary.top_tracks {
        tracks.push(row(&track.title, format!("{plays} lượt")));
        state.listening_tracks.push(track);
    }
    let artists = summary
        .top_artists
        .into_iter()
        .map(|(artist, ms)| row(&artist, listening_duration(ms)))
        .collect::<Vec<_>>();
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
    }
    ui.set_playing_id(id.into());
    ui.set_playing_title(track.map_or("", |track| &track.title).into());
    ui.set_playing_artist(track.map_or("", |track| &track.artist).into());
    ui.set_playing_playlist_eligible(track.is_some());
    ui.set_playing_liked(track.is_some_and(|t| state.library.is_liked(&t.id)));
    render_lyrics(ui, track.and_then(|track| track.lyrics.as_ref()));
    if state.jam_room.is_some() {
        let idx = compute_active_lyric_idx(state, ui.get_elapsed().max(0.0) as u32);
        if ui.get_active_lyric() != idx {
            ui.set_active_lyric(idx);
        }
    }
    render_translation(ui, state);
    render_current_download(ui, state);
}

fn request_rating(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    if ui.get_page() != 5 || state.rating_change.is_some() {
        return;
    }
    let Some(track) = state.queue.current() else {
        state.rating_editable = false;
        ui.set_rating_busy(false);
        return;
    };
    let locally_liked = state.library.is_liked(&track.id);
    if state.settings.offline || state.desktop.is_none() || !DesktopSource::can_add_to_playlist(track) || state.google_account().is_some() {
        state.rating_probe = None;
        state.rating_editable = false;
        ui.set_rating_busy(false);
        ui.set_playing_liked(locally_liked);
        return;
    }
    let Some(source) = state.desktop.as_ref() else { return };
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
    ui.set_lyric_offset_label(format_lyric_offset(lyrics.map_or(0.0, |l| l.offset)).into());
    ui.set_active_lyric(
        lyrics
            .filter(|l| !l.synced.is_empty())
            .map_or(-1, |lyrics| {
                lyrics
                    .active_line(f64::from(ui.get_elapsed()) / 1000.0)
                    .unwrap_or(0) as i32
            }),
    );
}

fn request_lyrics(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    let Some(track) = state.queue.current().cloned() else {
        return;
    };
    if let Some(ov) = state.lyrics_overrides.get(&track.id).cloned()
        && track.lyrics.as_ref() != Some(&ov)
    {
        let id = track.id.clone();
        if state.queue.save_current_lyrics(&id, ov.clone()) {
            ui.set_lyrics_status("".into());
            ui.set_lyrics_retry(false);
            render_lyrics(ui, Some(&ov));
            persist_queue(ui, state);
            if !ov.synced.is_empty() {
                return;
            }
        }
    }
    if state.settings.offline {
        return;
    }
    let has_any = track.lyrics.as_ref().is_some_and(|l| !l.is_empty());
    let has_synced = track.lyrics.as_ref().is_some_and(|l| !l.synced.is_empty());
    if has_synced {
        return;
    }
    if has_any {
        if !state.lyrics_sync_upgraded.insert(track.id.clone()) {
            return;
        }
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
    if !has_any {
        ui.set_lyrics_status("Đang tải lời bài hát…".into());
        ui.set_lyrics_retry(false);
    }
    let (track, source, sender) = (track.clone(), state.desktop.clone(), sender.clone());
    std::thread::spawn(move || {
        let result = lyrics::lookup(source.as_ref(), &track);
        let _ = sender.send(Event::Lyrics(generation, track.id, result));
    });
}

fn norm_lyric_cmp(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn render_translation(ui: &SoraWindow, state: &State) {
    let translated = state
        .queue
        .current()
        .and_then(|track| track.lyrics.as_ref())
        .map_or_else(Vec::new, |lyrics| {
            let Some(lines) = lyrics.translation(state.settings.lyrics_translation) else {
                return Vec::new();
            };
            lines
                .iter()
                .enumerate()
                .map(|(idx, line)| {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        return slint::SharedString::default();
                    }
                    if let Some(orig) = lyrics.synced.get(idx)
                        && norm_lyric_cmp(&orig.text) == norm_lyric_cmp(trimmed)
                    {
                        return slint::SharedString::default();
                    }
                    slint::SharedString::from(trimmed)
                })
                .collect()
        });
    ui.set_translated_rows(ModelRc::new(VecModel::from(translated)));
    ui.set_translation_notice("".into());
    ui.set_translation_retry(false);
}

fn request_translation(ui: &SoraWindow, state: &mut State, sender: &mpsc::Sender<Event>) {
    let mode = state.settings.lyrics_translation;
    if ui.get_page() != 5 || ui.get_plain_mode() || mode == TranslationMode::Off {
        return;
    }
    let Some(track) = state.queue.current() else { return };
    let Some(lyrics) = track.lyrics.as_ref() else { return };
    if lyrics.synced.is_empty() || lyrics.translation(mode).is_some() {
        return;
    }
    let key = (state.desktop_generation, state.playback_generation, mode);
    if state.translation_attempt == Some(key) {
        return;
    }
    if state.settings.offline {
        let notice = "Bản dịch này chưa được lưu để xem offline.";
        if ui.get_translation_notice().as_str() != notice {
            ui.set_translation_notice(notice.into());
            ui.set_translation_retry(false);
        }
        return;
    }
    let source = state.desktop.clone();
    let lines: Vec<String> = lyrics
        .synced
        .iter()
        .take(TRANSLATION_LINE_LIMIT)
        .map(|line| line.text.clone())
        .collect();
    let (id, sender) = (track.id.clone(), sender.clone());
    state.translation_attempt = Some(key);
    ui.set_translation_notice("Đang tải bản dịch…".into());
    ui.set_translation_retry(false);
    std::thread::spawn(move || {
        let result = if let Some(src) = source {
            src.translate_lyrics(&id, mode, lines.clone())
                .map_err(|e| e.to_string())
                .or_else(|_| lyrics::translate_standalone(mode, &lines))
        } else {
            lyrics::translate_standalone(mode, &lines)
        };
        let _ = sender.send(Event::Translation(key.0, key.1, key.2, result));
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

fn prewarm_next_track(state: &State, downloads: &Downloads, events: &mpsc::Sender<Event>) {
    if state.settings.offline || state.desktop.is_some() {
        return;
    }
    let Some(idx) = state.queue.current_index() else { return };
    if let Some(next) = state.queue.tracks().get(idx + 1)
        && downloads.audio_path(&next.id).is_none()
        && stream_resolver::valid_video_id(&next.id)
    {
        let next_id = next.id.clone();
        let next_id_ev = next_id.clone();
        let ev = events.clone();
        stream_proxy::prefetch_next_track(next_id, move |proxy_url| {
            let _ = ev.send(Event::NextStreamReady(next_id_ev, proxy_url, None));
        });
    }
}

fn play(
    ui: &SoraWindow,
    state: &mut State,
    downloads: &Downloads,
    controls: &mpsc::Sender<Command>,
    events: &mpsc::Sender<Event>,
) {
    play_from(ui, state, downloads, controls, events, 0, false, false);
}

fn play_from(
    ui: &SoraWindow,
    state: &mut State,
    downloads: &Downloads,
    controls: &mpsc::Sender<Command>,
    events: &mpsc::Sender<Event>,
    resume_ms: u32,
    force_refresh: bool,
    bypass_proxy: bool,
) {
    if let Some(recorder) = &mut state.recorder {
        recorder.finish_track();
    }
    save_queue(ui, state);
    state.loaded = false;
    state.opening = false;
    state.streaming = false;
    state.playing_active = false;
    state.playback_retried = false;
    state.last_elapsed_ms = resume_ms;
    state.pending_seek_ms = resume_ms;
    if !force_refresh {
        state.mid_song_retries = 0;
    }
    if force_refresh && let Some(track) = state.queue.current() {
        stream_resolver::invalidate(&track.id);
    }
    state.opening_since = Some(Instant::now());
    state.playback_generation += 1;
    state.search_radio_generation = None;
    state.stream_freshness.mark_stream_resolved();
    state.stream_freshness.record_pause_state(false);
    ui.set_elapsed(resume_ms as f32);
    if resume_ms == 0 {
        ui.set_duration(0.0);
    }
    ui.set_playing(false);
    render_track(ui, state);
    let Some(track) = state.queue.current().cloned() else {
        player::stop_service();
        return;
    };
    let cover_disk = state
        .cover_pool
        .as_ref()
        .and_then(|pool| pool.disk_path(&track.thumbnail))
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_default();
    state.last_service_progress_ms = resume_ms;
    player::update_service_metadata_rich(
        &track.title,
        &track.artist,
        &cover_disk,
        track.duration.saturating_mul(1000),
        resume_ms,
    );

    // Update cover & ambient immediately
    if track.thumbnail != state.cover_for {
        state.cover_for = track.thumbnail.clone();
        ui.set_has_art(false);
        if let Some(art) = state.covers.get(&state.cover_for) {
            ui.set_artwork(art.clone());
            ui.set_has_art(true);
            apply_ambient_for_current(ui, state);
            apply_now_backdrop(ui, state);
        } else {
            apply_now_backdrop(ui, state);
            request_covers(state, [state.cover_for.clone()]);
        }
    }

    let vol = if !state.jam_hold_paused_epoch.is_empty() || state.jam_scheduled_start_at.is_some() {
        0.0
    } else {
        f32::from(state.settings.volume) / 100.0
    };
    let spd = f32::from(state.settings.speed) / 100.0;
    let dsp = state.dsp_config();

    match downloads.playback_source(&track.id, !state.settings.offline) {
        PlaybackSource::Downloaded(path) => {
            ui.set_engine_state(1);
            state.streaming = false;
            state.loaded = controls
                .send(Command::Load(
                    state.playback_generation,
                    Media::File(path),
                    vol,
                    spd,
                    dsp,
                    resume_ms,
                ))
                .is_ok();
            state.opening = state.loaded;
        }
        PlaybackSource::UnavailableOffline => {
            let _ = controls.send(Command::Stop(state.playback_generation));
            player::stop_service();
            ui.set_engine_state(0);
            ui.set_status("Bật Offline · bài này chưa tải".into());
        }
        PlaybackSource::Online => {
            if track.source == "sora-pc"
                && let Some(desktop) = state.desktop.as_ref()
                && let Some(song) = desktop.song(track.clone())
            {
                ui.set_engine_state(1);
                state.streaming = true;
                state.loaded = controls
                    .send(Command::Load(
                        state.playback_generation,
                        Media::Online(song.stream_url.to_string()),
                        vol,
                        spd,
                        dsp,
                        resume_ms,
                    ))
                    .is_ok();
                state.opening = state.loaded;
            } else if stream_resolver::valid_video_id(&track.id) {
                if !force_refresh
                    && let Some(cached_file) = stream_proxy::cached_audio_file(&track.id)
                {
                    ui.set_engine_state(1);
                    state.streaming = false;
                    state.loaded = controls
                        .send(Command::Load(
                            state.playback_generation,
                            Media::File(cached_file),
                            vol,
                            spd,
                            dsp,
                            resume_ms,
                        ))
                        .is_ok();
                    state.opening = state.loaded;
                } else if !force_refresh && !bypass_proxy && resume_ms == 0
                    && let Some(standby_url) = stream_proxy::take_standby_proxy_url(&track.id)
                {
                    ui.set_engine_state(1);
                    state.streaming = true;
                    state.loaded = controls
                        .send(Command::Load(
                            state.playback_generation,
                            Media::Online(standby_url),
                            vol,
                            spd,
                            dsp,
                            0,
                        ))
                        .is_ok();
                    state.opening = state.loaded;
                } else if !force_refresh
                    && let Some(cached) = stream_resolver::cached(&track.id)
                {
                    let media = if bypass_proxy {
                        Media::OnlineWithHeaders(cached.url.to_string(), cached.user_agent)
                    } else {
                        match stream_proxy::register(&track.id, cached.clone()) {
                            Ok(proxy_url) => Media::Online(proxy_url),
                            Err(_) => Media::OnlineWithHeaders(
                                cached.url.to_string(),
                                cached.user_agent,
                            ),
                        }
                    };
                    ui.set_engine_state(1);
                    state.streaming = true;
                    state.loaded = controls
                        .send(Command::Load(
                            state.playback_generation,
                            media,
                            vol,
                            spd,
                            dsp,
                            resume_ms,
                        ))
                        .is_ok();
                    state.opening = state.loaded;
                } else {
                    let _ = controls.send(Command::Stop(state.playback_generation));
                    ui.set_engine_state(1);
                    if force_refresh {
                        ui.set_status("Đang khôi phục luồng phát…".into());
                    }
                    state.streaming = true;
                    state.opening = true;
                    let generation = state.playback_generation;
                    let id = track.id.clone();
                    let title = track.title.clone();
                    let artist = track.artist.clone();
                    let duration = track.duration;
                    let desktop_stream_url = state
                        .desktop
                        .as_ref()
                        .and_then(|d| d.stream_url(&id));
                    let events = events.clone();
                    std::thread::spawn(move || {
                        let res = stream_resolver::resolve_with_fallback(
                            &id,
                            &title,
                            &artist,
                            duration,
                            force_refresh,
                            desktop_stream_url,
                        );
                        let _ = events.send(Event::StreamResolved(generation, id, bypass_proxy, res));
                    });
                }
            } else if let Some(song) = state.song(&track.id) {
                ui.set_engine_state(1);
                state.streaming = true;
                state.loaded = controls
                    .send(Command::Load(
                        state.playback_generation,
                        Media::Online(song.stream_url.to_string()),
                        vol,
                        spd,
                        dsp,
                        resume_ms,
                    ))
                    .is_ok();
                state.opening = state.loaded;
            } else {
                let _ = controls.send(Command::Stop(state.playback_generation));
                player::stop_service();
                ui.set_engine_state(0);
                ui.set_status("Bài hát này chưa sẵn sàng để phát".into());
            }
        }
    }
    prewarm_next_track(state, downloads, events);
    if state.queue.endless_playback()
        && !state.settings.offline
        && state.search_radio_generation.is_none()
        && let Some(cur_idx) = state.queue.current_index()
        && state.queue.tracks().len().saturating_sub(cur_idx + 1) <= 2
    {
        request_search_radio(state, events);
    }
}

fn transfer(downloads: &Downloads, song: Song) -> Result<(), Box<dyn std::error::Error>> {
    let is_youtube_watch = song.track.source == "ytm-direct"
        || song
            .download_url
            .as_ref()
            .is_some_and(|u| u.host_str().is_some_and(|h| h.contains("youtube.com")) && u.path() == "/watch");

    if is_youtube_watch || song.download_url.is_none() {
        if !stream_resolver::valid_video_id(&song.track.id) {
            return Err("Nguồn nhạc không cấp URL tải".into());
        }
        let resolved = stream_resolver::resolve(&song.track.id, false)
            .map_err(std::io::Error::other)?;
        stream_proxy::download_resolved(&resolved, downloads, song.track)?;
        return Ok(());
    }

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
    let library_path = data_directory.join("library.json");
    let google_path = data_directory.join("google_session.json");
    let ytm_session_path = data_directory.join("ytm_session.json");
    let ytm_session = ytm_auth::YtmSession::read(&ytm_session_path).unwrap_or_default();
    ytm_auth::set_active(ytm_session.clone());
    let sora_session_path = data_directory.join("sora_account.json");
    let sora_session = sora_cloud::SoraAccountSession::read(&sora_session_path).ok().flatten();
    let settings = Settings::read(&settings_path).unwrap_or_else(|error| {
        ui.set_status(format!("Không đọc được cài đặt: {error}").into());
        Settings::default()
    });
    let library = OnDeviceLibrary::read(&library_path).unwrap_or_default();

    let theme = ui.global::<Theme>();
    let preset = theme
        .get_presets()
        .iter()
        .find(|preset| preset.id.as_str() == settings.theme);
    theme.set_selected(preset.map_or(0, |preset| preset.index));
    ui.set_volume(f32::from(settings.volume));
    ui.set_speed(i32::from(settings.speed));
    ui.set_offline(settings.offline);
    ui.set_playlist_editable(!settings.offline);
    ui.set_lyric_language(settings.lyrics_translation.index());
    ui.set_desktop_url("".into());
    ui.set_google_available(cfg!(target_os = "android"));
    if let Some(active_ytm) = ytm_auth::active() {
        ui.set_google_name(
            if active_ytm.name.is_empty() {
                "YouTube Music"
            } else {
                active_ytm.name.as_str()
            }
            .into(),
        );
    }
    ui.set_version(app_updater::local_version().into());
    ui.set_greeting("Sora".into());
    sync_dsp_ui(&ui, &settings);
    sync_search_history_ui(&ui, &settings);

    let (events, updates) = mpsc::channel();
    let queue_events = events.clone();
    let queue_writer = QueueWriter::start(queue_path, move |error| {
        let _ = queue_events.send(Event::QueueWriteFailed(error.to_string()));
    })?;
    let listening_events = events.clone();
    let recorder = stats::Recorder::start(data_directory.join("listening.json"), move |update| {
        let _ = listening_events.send(Event::Listening(update));
    })?;

    stream_proxy::init_audio_cache(data_directory.join("audio_cache"));
    let cover_pool = CoverPool::start(data_directory.join("covers"));
    let (cover_tx, cover_rx) = mpsc::channel::<CoverResult>();
    let lyrics_overrides_path = data_directory.join("lyrics_overrides.json");
    let lyrics_overrides = lyrics::LyricsOverrides::load(&lyrics_overrides_path);
    let home_cache_path = data_directory.join("home_cache.json");
    let cached_home = load_home_cache(&home_cache_path);
    let lyric_search_rows = Rc::new(VecModel::default());
    let jam_reactions_model = Rc::new(VecModel::default());
    let jam_reaction_timer = Rc::new(Timer::default());

    let anime_items: Vec<AnimeThemeItem> = ANIME_PRESETS
        .iter()
        .map(|spec| AnimeThemeItem {
            id: spec.id.into(),
            name: spec.name.into(),
            collection: spec.collection.into(),
            accent: parse_hex_color(spec.accent),
            accent2: parse_hex_color(spec.accent2),
            bg_tint: parse_hex_color(spec.bg_tint),
            preview: slint::Image::default(),
            has_preview: false,
        })
        .collect();
    let anime_rows = Rc::new(VecModel::from(anime_items));
    theme.set_anime_choices(ModelRc::from(anime_rows.clone()));

    let jam_audio_offset_ms = load_jam_audio_offset(&data_directory);
    ui.set_jam_audio_offset_label(format_signed_audio_offset_ms(jam_audio_offset_ms).into());

    let mut initial_state = State {
        data_dir: data_directory.clone(),
        catalog: catalog::builtin().to_vec(),
        downloaded,
        saved_ids,
        queue,
        queue_writer: Some(queue_writer),
        recorder: Some(recorder),
        settings,
        settings_path,
        library,
        library_path,
        google: GoogleSession::read(&google_path).unwrap_or_default(),
        google_path,
        ytm_session: ytm_auth::active(),
        ytm_session_path,
        sora_session,
        sora_session_path,
        cover_pool: Some(cover_pool),
        cover_tx: Some(cover_tx),
        cover_rx: Some(cover_rx),
        lyrics_overrides,
        lyrics_overrides_path,
        lyric_search_rows: lyric_search_rows.clone(),
        home_cache_path,
        anime_rows,
        last_synced_page: -1,
        jam_reactions_model: jam_reactions_model.clone(),
        jam_last_speed_factor: 1.0,
        jam_audio_offset_ms,
        taste_draft_explore: 35,
        ..State::default()
    };
    if let Some((cached_songs, cached_featured)) = cached_home {
        initial_state.ytm_home = cached_songs;
        initial_state.ytm_featured = cached_featured;
    }
    initial_state.rebuild_combined_home();
    let state = Rc::new(RefCell::new(initial_state));
    {
        let mut st = state.borrow_mut();
        sync_avatar_ui(&ui, &mut st);
    }

    let (download_jobs, download_queue) = mpsc::channel::<Song>();
    {
        let (downloads, events) = (downloads.clone(), events.clone());
        std::thread::Builder::new()
            .name("sora-downloads".into())
            .spawn(move || {
                for song in download_queue {
                    let id = song.track.id.clone();
                    let result = transfer(&downloads, song).map_err(|error| error.to_string());
                    if events.send(Event::DownloadFinished(id, result)).is_err() {
                        break;
                    }
                }
            })?;
    }

    let (controls, playback) = player::spawn();
    let playback = Rc::new(RefCell::new(playback));
    {
        let clock_start = Instant::now();
        ui.on_now_ms(move || clock_start.elapsed().as_secs_f64() as f32 * 1000.0);
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_sync_active_lyric(move || {
            let Some(ui) = weak.upgrade() else { return };
            let state = state.borrow();
            let idx = compute_active_lyric_idx(&state, state.last_elapsed_ms);
            if ui.get_active_lyric() != idx {
                ui.set_active_lyric(idx);
            }
        });
    }
    {
        let mut state = state.borrow_mut();
        ui.set_home_songs(ModelRc::from(state.home_rows.clone()));
        ui.set_featured_collections(ModelRc::from(state.featured_rows.clone()));
        ui.set_songs(ModelRc::from(state.search_rows.clone()));
        ui.set_downloaded(ModelRc::from(state.download_rows.clone()));
        ui.set_local_songs(ModelRc::from(state.local_rows.clone()));
        ui.set_recent_songs(ModelRc::from(state.recent_rows.clone()));
        ui.set_import_available(cfg!(any(target_os = "android", target_os = "ios")));
        ui.set_queue_rows(ModelRc::from(state.queue_rows.clone()));
        ui.set_lyric_search_results(ModelRc::from(lyric_search_rows.clone()));
        ui.set_jam_floating_reactions(ModelRc::from(jam_reactions_model.clone()));
        sync_taste_ui(&ui, &mut state);
        render_jam_ui(&ui, &state);
        update_audio_cache_ui(&ui);
        ui.set_library_tracks(ModelRc::from(state.library_rows.clone()));
        ui.set_library_collections(ModelRc::from(state.collection_rows.clone()));
        sync_hub_counts(&ui, &state);
        sync_sora_account_ui(&ui, &state);
        if state.settings.offline {
            filter_catalog(&mut state, "");
        }
        update_recent_rows(&state);
        let saved_anime = state.settings.anime_wallpaper.clone();
        if !saved_anime.is_empty() {
            state.sora_suppress_dirty = true;
            apply_anime_wallpaper(&ui, &mut state, &saved_anime);
            state.sora_suppress_dirty = false;
        }
        // Fast cold-start: preload only top 6 Quick-Pick covers + active track art for Mini-Player
        let mut urls: Vec<_> = state
            .home()
            .iter()
            .take(6)
            .map(|s| s.track.thumbnail.clone())
            .collect();
        if let Some(current_thumb) = state
            .queue
            .current()
            .map(|t| t.thumbnail.clone())
            .filter(|t| !t.is_empty())
        {
            state.cover_for = current_thumb.clone();
            urls.push(current_thumb);
        }
        request_covers(&state, urls);
    }
    render_downloads(&ui, &mut state.borrow_mut());
    render_queue(&ui, &state.borrow());
    render_track(&ui, &state.borrow());
    request_lyrics(&ui, &mut state.borrow_mut(), &events);
    refresh_catalog(&ui, &state.borrow());
    let configuration = data_directory.join("catalog.txt");

    // Theme & Anime Wallpaper callbacks
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        theme.on_filter(move |category| {
            let Some(ui) = weak.upgrade() else { return };
            let theme = ui.global::<Theme>();
            let choices = theme
                .get_presets()
                .iter()
                .filter(|preset| category.is_empty() || preset.category == category)
                .collect::<Vec<_>>();
            theme.set_choices(ModelRc::new(VecModel::from(choices)));
            if category == "anime" {
                let mut state = state.borrow_mut();
                if !state.anime_previews_loaded && !state.settings.offline {
                    state.anime_previews_loaded = true;
                    let urls: Vec<_> = ANIME_PRESETS
                        .iter()
                        .map(|s| anime_thumb_url(s.id, 400))
                        .collect();
                    request_covers(&state, urls);
                }
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        theme.on_select_anime(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            apply_anime_wallpaper(&ui, &mut state, id.as_str());
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        theme.on_random_anime(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let current = state.settings.anime_wallpaper.clone();
            let candidates: Vec<_> = ANIME_PRESETS.iter().filter(|s| s.id != current).collect();
            if let Some(chosen) = candidates.get(fastrand::usize(..candidates.len())) {
                apply_anime_wallpaper(&ui, &mut state, chosen.id);
            }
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
                apply_anime_wallpaper(&ui, &mut state, "");
                save_settings(&ui, &mut state);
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

    // Audio Pro DSP callbacks
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_select_eq_preset(move |preset| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if let Some(bands) = preset_bands(preset.as_str()) {
                state.settings.eq_preset = preset.to_string();
                state.settings.eq_bands = bands;
                let _ = controls.send(Command::SetDsp(state.dsp_config()));
                sync_dsp_ui(&ui, &state.settings);
                save_settings(&ui, &mut state);
            }
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_adjust_eq_band(move |idx, delta| {
            let Some(ui) = weak.upgrade() else { return };
            let Ok(idx) = usize::try_from(idx) else { return };
            if idx >= 10 {
                return;
            }
            let mut state = state.borrow_mut();
            let next = (i32::from(state.settings.eq_bands[idx]) + delta).clamp(-12, 12) as i8;
            state.settings.eq_bands[idx] = next;
            state.settings.eq_preset = "custom".into();
            let _ = controls.send(Command::SetDsp(state.dsp_config()));
            sync_dsp_ui(&ui, &state.settings);
            save_settings(&ui, &mut state);
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_set_bass_boost(move |val| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.settings.bass_boost = val.clamp(0, 100) as u8;
            let _ = controls.send(Command::SetDsp(state.dsp_config()));
            sync_dsp_ui(&ui, &state.settings);
            save_settings(&ui, &mut state);
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_set_reverb(move |val| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.settings.reverb = val.clamp(0, 100) as u8;
            let _ = controls.send(Command::SetDsp(state.dsp_config()));
            sync_dsp_ui(&ui, &state.settings);
            save_settings(&ui, &mut state);
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_set_crossfade(move |val| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.settings.crossfade_sec = val.clamp(0, 12) as u8;
            let _ = controls.send(Command::SetDsp(state.dsp_config()));
            sync_dsp_ui(&ui, &state.settings);
            save_settings(&ui, &mut state);
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_toggle_normalize(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.settings.normalize = !state.settings.normalize;
            let _ = controls.send(Command::SetDsp(state.dsp_config()));
            sync_dsp_ui(&ui, &state.settings);
            save_settings(&ui, &mut state);
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_set_visualizer(move |mode| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let clean = match mode.as_str() {
                "wave" => "wave",
                "off" => "off",
                _ => "bars",
            };
            state.settings.visualizer_mode = clean.into();
            sync_dsp_ui(&ui, &state.settings);
            save_settings(&ui, &mut state);
        });
    }

    // In-App Self-Updater callbacks
    {
        let (weak, events) = (ui.as_weak(), events.clone());
        ui.on_check_updates(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_update_checking() || ui.get_offline() {
                return;
            }
            ui.set_update_checking(true);
            ui.set_update_status("Đang kiểm tra phiên bản trên GitHub…".into());
            let events = events.clone();
            std::thread::spawn(move || {
                let res = app_updater::check_for_updates();
                let _ = events.send(Event::UpdateChecked(res));
            });
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_download_update(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_update_downloading() || ui.get_offline() {
                return;
            }
            let state_ref = state.borrow();
            let Some(info) = state_ref.update_info.clone() else { return };
            if !info.has_update {
                return;
            }
            if cfg!(target_os = "ios") {
                if !info.ios_url.is_empty() {
                    let _ = webbrowser::open(&info.ios_url);
                }
                ui.set_update_status("Đã mở trang phát hành iOS trên trình duyệt.".into());
                return;
            }
            if info.apk_url.is_empty() {
                ui.set_update_status("Chưa có gói APK trong bản phát hành này.".into());
                return;
            }
            let data_dir = state_ref.data_dir.clone();
            let events = events.clone();
            ui.set_update_downloading(true);
            ui.set_update_progress(0);
            ui.set_update_status("Đang tải bản cập nhật APK…".into());
            std::thread::spawn(move || {
                let res = app_updater::download_apk_and_verify(
                    &data_dir,
                    &info.apk_url,
                    &info.sha256,
                    |pct| {
                        let _ = events.send(Event::UpdateProgress(pct));
                    },
                );
                let _ = events.send(Event::UpdateDownloaded(res));
            });
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_install_update(move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(apk_path) = state.borrow().downloaded_apk.clone() else { return };
            match app_updater::launch_installer(&apk_path) {
                Ok(()) => ui.set_status("Đã mở trình cài đặt bản cập nhật Sora.".into()),
                Err(error) => ui.set_update_status(error.into()),
            }
        });
    }

    // Volume / Speed / Offline / Cache / Endless
    {
        let (state, controls) = (state.clone(), controls.clone());
        ui.on_change_volume(move |value| {
            let mut state = state.borrow_mut();
            state.settings.volume = value.round().clamp(0.0, 100.0) as u8;
            apply_jam_voice_ducking(&state, &controls);
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_commit_volume(move || {
            if let Some(ui) = weak.upgrade() {
                save_settings(&ui, &mut state.borrow_mut());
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
            save_settings(&ui, &mut state);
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
            ui.set_playlist_editable(!state.settings.offline);
            state.lyrics_attempt = None;
            state.translation_attempt = None;
            render_translation(&ui, &state);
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
                if ytm_auth::is_authenticated() && state.ytm_home.is_empty() {
                    let generation = state.catalog_generation;
                    let ev = events.clone();
                    std::thread::spawn(move || {
                        let res = youtube::home_feed().map_err(|e| e.to_string());
                        let _ = ev.send(Event::YtmHome(generation, true, res));
                    });
                } else if state.sora_session.is_none() && state.library.home_picks.is_empty() && state.ytm_home.is_empty() {
                    let generation = state.catalog_generation;
                    let ev = events.clone();
                    std::thread::spawn(move || {
                        let res = youtube::home_feed().map_err(|e| e.to_string());
                        let _ = ev.send(Event::YtmHome(generation, false, res));
                    });
                }
            }
            if state.settings.offline && state.streaming && state.loaded {
                state.playback_generation += 1;
                state.loaded = false;
                state.opening = false;
                state.streaming = false;
                state.playing_active = false;
                let _ = controls.send(Command::Stop(state.playback_generation));
                player::stop_service();
                ui.set_playing(false);
                ui.set_elapsed(0.0);
                ui.set_duration(0.0);
                ui.set_engine_state(0);
            }
            ui.set_status(
                if state.settings.offline {
                    "Đã bật Offline"
                } else {
                    "Đã tắt Offline"
                }
                .into(),
            );
            save_settings(&ui, &mut state);
            if !state.settings.offline
                && state.sora_session.is_some()
                && (state.sora_last_synced == 0 || state.sora_local_dirty_at.is_some())
            {
                trigger_sora_sync(&ui, &mut state, &events);
            }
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
            state.cover_backdrops.clear();
            state.cover_ambients.clear();
            state.cover_order.clear();
            state.cover_generation += 1;
            if let Some(pool) = &state.cover_pool {
                pool.clear_disk();
            }
            ui.set_has_art(false);
            ui.set_artwork(slint::Image::default());
            apply_now_backdrop(&ui, &state);
            ui.set_cover_count(0);
            refresh_storage_ui(&ui, &state);
            render_downloads(&ui, &mut state);
            refresh_catalog(&ui, &state);
            ui.set_status("Đã xóa cache ảnh bìa".into());
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_clear_audio_cache(move || {
            stream_proxy::clear_audio_cache();
            player::clear_standby_stream();
            if let Some(ui) = weak.upgrade() {
                update_audio_cache_ui(&ui);
                refresh_storage_ui(&ui, &state.borrow());
                ui.set_status("Đã xóa cache âm thanh offline".into());
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_refresh_storage(move || {
            if let Some(ui) = weak.upgrade() {
                refresh_storage_ui(&ui, &state.borrow());
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_trim_cache(move || {
            let Some(ui) = weak.upgrade() else { return };
            let st = state.borrow();
            let before = cover_cache::storage_breakdown(&st.data_dir);
            let freed_covers = cover_cache::trim_cover_cache_to_ceiling(&st.data_dir, before.ceiling_bytes);
            stream_proxy::clear_audio_cache();
            player::clear_standby_stream();
            let after = cover_cache::storage_breakdown(&st.data_dir);
            let freed_total = freed_covers.saturating_add(before.audio_cache_bytes.saturating_sub(after.audio_cache_bytes));
            update_audio_cache_ui(&ui);
            refresh_storage_ui(&ui, &st);
            ui.set_status(
                format!(
                    "Đã dọn {} MB cache (giữ nguyên bài đã tải offline)",
                    fmt_mb(freed_total).trim_end_matches(" MB")
                )
                .into(),
            );
        });
    }
    // Sora Jam callbacks
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_jam_open(move || {
            let Some(ui) = weak.upgrade() else { return };
            render_jam_ui(&ui, &state.borrow());
        });
    }
    {
        let (state, events, weak) = (state.clone(), events.clone(), ui.as_weak());
        ui.on_jam_create_room(move |room_name, nick| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if st.settings.offline {
                ui.set_jam_notice("Đang bật Offline — hãy tắt Offline để tạo phòng Jam.".into());
                return;
            }
            ui.set_jam_notice("".into());
            let (identity, refresh_sora) = jam_identity_inputs(&st);
            let tx = ensure_jam_worker(&mut st, &events);
            let _ = tx.send(JamCmd::CreateRoom {
                identity,
                refresh_sora,
                room_name: room_name.trim().to_owned(),
                nickname: nick.trim().to_owned(),
            });
        });
    }
    {
        let (state, events, weak) = (state.clone(), events.clone(), ui.as_weak());
        ui.on_jam_join_room(move |code, nick| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if st.settings.offline {
                ui.set_jam_notice("Đang bật Offline — hãy tắt Offline để vào phòng Jam.".into());
                return;
            }
            ui.set_jam_notice("".into());
            let normalized = jam::normalize_room_code(code.as_str());
            if !jam::is_valid_room_code(&normalized) {
                ui.set_jam_notice("Mã phòng phải gồm 6 ký tự (không chứa 0/O/1/I).".into());
                return;
            }
            let (identity, refresh_sora) = jam_identity_inputs(&st);
            let tx = ensure_jam_worker(&mut st, &events);
            let _ = tx.send(JamCmd::JoinRoom {
                identity,
                refresh_sora,
                room_code: normalized,
                nickname: nick.trim().to_owned(),
            });
        });
    }
    {
        let state = state.clone();
        ui.on_jam_leave_room(move || {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::LeaveRoom);
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_jam_copy_code(move || {
            let Some(ui) = weak.upgrade() else { return };
            if let Some(room) = &state.borrow().jam_room {
                let code = room.room_code.clone();
                ui.set_status(format!("Mã phòng Jam: {code} — chia sẻ để nghe chung!").into());
            }
        });
    }
    {
        let (state, rx_timer, weak) = (state.clone(), jam_reaction_timer.clone(), ui.as_weak());
        ui.on_jam_send_reaction(move |emoji| {
            let emoji_str = emoji.to_string();
            let (tx, preview) = {
                let st = state.borrow();
                let color = st
                    .jam_room
                    .as_ref()
                    .and_then(|r| {
                        r.members
                            .iter()
                            .find(|m| m.uid == st.jam_self_uid)
                            .map(|m| r.state.role_for_member(m).color)
                    })
                    .unwrap_or_else(|| "#38BDF8".into());
                let name = if st.jam_identity_label.is_empty() {
                    "Bạn".to_owned()
                } else {
                    st.jam_identity_label.clone()
                };
                (
                    st.jam_tx.clone(),
                    jam::JamReaction {
                        id: jam::make_reaction_id(&st.jam_self_uid),
                        emoji: emoji_str.clone(),
                        sender_uid: st.jam_self_uid.clone(),
                        sender_name: name,
                        role_color: color,
                        sent_at_ms: jam_client::local_now_ms(),
                    },
                )
            };
            push_floating_reactions(
                &mut state.borrow_mut(),
                vec![preview],
                &rx_timer,
                state.clone(),
            );
            if let Some(tx) = tx {
                let _ = tx.send(JamCmd::SendReaction(emoji_str));
            }
            let _ = weak;
        });
    }
    {
        let state = state.clone();
        ui.on_jam_adjust_lyric_offset(move |delta| {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::AdjustLyricOffset(delta));
            }
        });
    }
    {
        let (state, controls, weak) = (state.clone(), controls.clone(), ui.as_weak());
        ui.on_jam_adjust_audio_offset(move |delta| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            st.jam_audio_offset_ms = (st.jam_audio_offset_ms + delta).clamp(-500, 500);
            let offset_ms = st.jam_audio_offset_ms;
            save_jam_audio_offset(&st.data_dir, offset_ms);
            ui.set_jam_audio_offset_label(format_signed_audio_offset_ms(offset_ms).into());
            run_jam_drift_pll(&ui, &mut st, &controls);
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_jam_add_current(move || {
            let Some(ui) = weak.upgrade() else { return };
            let st = state.borrow();
            let Some(track) = st.queue.current().cloned() else {
                ui.set_jam_notice("Chưa có bài hát nào đang phát.".into());
                return;
            };
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::AddCurrentTrack(track));
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_jam_add_radio(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            if st.jam_radio_busy {
                return;
            }
            st.jam_radio_busy = true;
            ui.set_jam_radio_busy(true);
            let seed = st
                .jam_room
                .as_ref()
                .and_then(|r| r.state.playback.track.as_ref())
                .map(Track::from)
                .or_else(|| st.queue.current().cloned());
            let taste = mood_flow::TasteProfile::from_settings(&st.settings);
            let history = History::read(&st.data_dir.join("listening.json")).unwrap_or_default();
            let liked = st.library.liked.clone();
            let recent = st.queue.recent().to_vec();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::AddRadio {
                    seed,
                    taste,
                    history,
                    liked,
                    recent,
                });
            } else {
                st.jam_radio_busy = false;
                ui.set_jam_radio_busy(false);
                ui.set_jam_notice("Bạn chưa vào phòng Sora Jam.".into());
            }
        });
    }
    {
        let state = state.clone();
        ui.on_jam_clear_queue(move || {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::ClearQueue);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_jam_open_mic_settings(move || {
            voice::open_app_settings();
            if let Some(ui) = weak.upgrade() {
                ui.set_status("Bật quyền Micro trong Cài đặt rồi quay lại bấm Thử lại".into());
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        pick_avatar::set_callback(move |data_uri| {
            let _ = events.send(Event::AvatarPicked(data_uri));
        });
        ui.on_sora_pick_avatar(move || {
            if let Err(err) = pick_avatar::open()
                && let Some(ui) = weak.upgrade()
            {
                ui.set_sora_notice(format!("Không mở được trình chọn ảnh: {err}").into());
            }
        });
        let (state_c, weak_c) = (state.clone(), ui.as_weak());
        ui.on_sora_clear_avatar(move || {
            let Some(ui) = weak_c.upgrade() else { return };
            let mut st = state_c.borrow_mut();
            st.settings.profile_avatar.clear();
            let _ = st.settings.save(&st.settings_path);
            sync_avatar_ui(&ui, &mut st);
            if let Some(tx) = &st.jam_tx {
                let dname = st
                    .sora_session
                    .as_ref()
                    .map(|s| s.display_name.clone())
                    .unwrap_or_default();
                let _ = tx.send(JamCmd::SyncProfile {
                    display_name: dname,
                    avatar: String::new(),
                });
            }
            ui.set_sora_notice("Đã xóa ảnh đại diện.".into());
        });
        let (weak_b, state_b) = (ui.as_weak(), state.clone());
        let handle_back_fn = move || -> bool {
            let Some(ui) = weak_b.upgrade() else { return false };
            let cur = ui.get_page();
            let mut st = state_b.borrow_mut();
            if let Some(prev) = st.nav_history.pop()
                && prev != cur
            {
                ui.set_page(prev);
                return true;
            }
            if cur == 15 {
                let t = ui.get_jam_return_page();
                ui.set_page(t);
                true
            } else if cur == 14 {
                let t = ui.get_account_return_page();
                ui.set_page(t);
                true
            } else if cur == 3 {
                let t = ui.get_settings_return_page();
                ui.set_page(t);
                true
            } else if cur == 5 {
                let t = ui.get_return_page();
                ui.set_page(t);
                true
            } else if cur == 12 {
                ui.set_page(5);
                true
            } else if cur == 10 || cur == 11 || cur == 13 || cur == 2 || cur == 7 {
                ui.set_page(6);
                true
            } else if cur == 8 {
                let t = ui.get_collection_return_page();
                ui.set_page(t);
                true
            } else if cur == 9 {
                let t = ui.get_playlist_return_page();
                ui.set_page(t);
                true
            } else if cur != 0 {
                ui.set_page(0);
                true
            } else {
                false
            }
        };
        let last_back_handled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hb_ui = handle_back_fn.clone();
        let lbh_ui = last_back_handled.clone();
        ui.on_handle_back(move || {
            let handled = hb_ui();
            lbh_ui.store(handled, Ordering::SeqCst);
        });
        let weak_jni = ui.as_weak();
        let lbh_jni = last_back_handled;
        back_bridge::set_back_handler(move || {
            let (tx_res, rx_res) = std::sync::mpsc::channel::<bool>();
            let w = weak_jni.clone();
            let flag = lbh_jni.clone();
            let _ = slint::invoke_from_event_loop(move || {
                let handled = if let Some(ui) = w.upgrade() {
                    flag.store(false, Ordering::SeqCst);
                    ui.invoke_handle_back();
                    flag.load(Ordering::SeqCst)
                } else {
                    false
                };
                let _ = tx_res.send(handled);
            });
            rx_res
                .recv_timeout(Duration::from_millis(250))
                .unwrap_or(false)
        });
    }
    {
        let state = state.clone();
        ui.on_jam_play_queue(move |qid| {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::PlayQueueItem(qid.into()));
            }
        });
    }
    {
        let state = state.clone();
        ui.on_jam_remove_queue(move |qid| {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::RemoveQueueItem(qid.into()));
            }
        });
    }
    {
        let state = state.clone();
        ui.on_jam_cycle_member_role(move |uid| {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::CycleMemberRole(uid.into()));
            }
        });
    }
    {
        let state = state.clone();
        ui.on_jam_kick_member(move |uid| {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::KickMember(uid.into()));
            }
        });
    }
    {
        let state = state.clone();
        ui.on_jam_save_role(move |rid, name, color, p_play, p_add, p_edit, p_manage| {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::SaveRole {
                    role_id: rid.into(),
                    name: name.into(),
                    color: color.into(),
                    perms: jam::JamPermissions {
                        can_control_playback: p_play,
                        can_add_queue: p_add,
                        can_edit_queue: p_edit,
                        can_manage_members: p_manage,
                    },
                });
            }
        });
    }
    {
        let state = state.clone();
        ui.on_jam_delete_role(move |rid| {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::DeleteRole(rid.into()));
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_jam_send_chat(move |txt| {
            let st = state.borrow();
            let clean = txt.trim();
            if clean.is_empty() || st.jam_room.is_none() {
                return;
            }
            let (role_name, role_color) = current_jam_role_info(&st);
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::SendChat {
                    text: clean.to_owned(),
                    role_name,
                    role_color,
                });
            } else if let Some(ui) = weak.upgrade() {
                ui.set_jam_notice("Chưa sẵn sàng kết nối phòng chat.".into());
            }
        });
    }
    {
        let state = state.clone();
        ui.on_jam_delete_chat(move |mid| {
            let st = state.borrow();
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::DeleteChat(mid.into()));
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_jam_clear_chat_unread(move || {
            let mut st = state.borrow_mut();
            st.jam_chat_unread = 0;
            if let Some(ui) = weak.upgrade() {
                ui.set_jam_chat_unread(0);
            }
        });
    }
    {
        let state = state.clone();
        ui.on_jam_chat_tab_selected(move |active| {
            let mut st = state.borrow_mut();
            st.jam_chat_tab_hidden = !active;
            if active {
                st.jam_chat_unread = 0;
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_jam_join_voice(move || {
            let mut st = state.borrow_mut();
            if st.jam_room.is_none() || st.jam_in_voice || st.jam_voice_connecting {
                return;
            }
            let my_uid = st.jam_self_uid.clone();
            if my_uid.is_empty() {
                return;
            }
            let session_id = jam::make_voice_session_id(&my_uid);
            let muted = st.jam_voice_muted;
            let deafened = st.jam_voice_deafened;
            let (role_name, role_color) = current_jam_role_info(&st);
            st.jam_voice_connecting = true;
            st.jam_voice_session_id = session_id.clone();
            st.jam_voice_status.clear();
            if let Some(ui) = weak.upgrade() {
                render_jam_chat_and_voice_ui(&ui, &st);
            }
            voice::join(&my_uid, &session_id, muted, deafened, 1.0);
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::JoinVoice {
                    session_id,
                    muted,
                    deafened,
                    role_name,
                    role_color,
                });
            }
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_jam_leave_voice(move || {
            voice::leave();
            let mut st = state.borrow_mut();
            if let Some(ui) = weak.upgrade() {
                reset_jam_voice_local(&ui, &mut st, &controls);
            } else {
                st.jam_in_voice = false;
                st.jam_voice_connecting = false;
                st.jam_voice_ducked = false;
                apply_jam_voice_ducking(&st, &controls);
            }
            if let Some(tx) = &st.jam_tx {
                let _ = tx.send(JamCmd::LeaveVoice);
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_jam_toggle_voice_mute(move || {
            let mut st = state.borrow_mut();
            st.jam_voice_muted = !st.jam_voice_muted;
            if st.jam_voice_muted {
                st.jam_voice_speaking = false;
            }
            voice::set_muted(st.jam_voice_muted);
            let (role_name, role_color) = current_jam_role_info(&st);
            if st.jam_in_voice
                && let Some(tx) = &st.jam_tx
            {
                let _ = tx.send(JamCmd::UpdateVoiceState {
                    muted: st.jam_voice_muted,
                    deafened: st.jam_voice_deafened,
                    speaking: st.jam_voice_speaking,
                    role_name,
                    role_color,
                });
            }
            if let Some(ui) = weak.upgrade() {
                render_jam_chat_and_voice_ui(&ui, &st);
            }
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_jam_toggle_voice_deafen(move || {
            let mut st = state.borrow_mut();
            st.jam_voice_deafened = !st.jam_voice_deafened;
            if st.jam_voice_deafened {
                st.jam_voice_ducked = false;
                apply_jam_voice_ducking(&st, &controls);
            }
            voice::set_deafened(st.jam_voice_deafened);
            let (role_name, role_color) = current_jam_role_info(&st);
            if st.jam_in_voice
                && let Some(tx) = &st.jam_tx
            {
                let _ = tx.send(JamCmd::UpdateVoiceState {
                    muted: st.jam_voice_muted,
                    deafened: st.jam_voice_deafened,
                    speaking: st.jam_voice_speaking,
                    role_name,
                    role_color,
                });
            }
            if let Some(ui) = weak.upgrade() {
                render_jam_chat_and_voice_ui(&ui, &st);
            }
        });
    }
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_jam_toggle_voice_auto_duck(move || {
            let mut st = state.borrow_mut();
            st.jam_voice_duck_off = !st.jam_voice_duck_off;
            if st.jam_voice_duck_off {
                st.jam_voice_ducked = false;
            }
            apply_jam_voice_ducking(&st, &controls);
            if let Some(ui) = weak.upgrade() {
                render_jam_chat_and_voice_ui(&ui, &st);
            }
        });
    }
    // Mood Flow & Taste Picker callbacks
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_open_taste_picker(move || {
            let Some(ui) = weak.upgrade() else { return };
            sync_taste_ui(&ui, &mut state.borrow_mut());
            ui.set_taste_picker_open(true);
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_toggle_taste_genre(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let i = idx as usize;
            if i < 9 {
                st.taste_draft_genres[i] = !st.taste_draft_genres[i];
                ui.set_taste_genres(ModelRc::new(VecModel::from(st.taste_draft_genres.to_vec())));
            }
        });
    }
    {
        let state = state.clone();
        ui.on_set_taste_explore(move |val| {
            state.borrow_mut().taste_draft_explore = val.round().clamp(0.0, 100.0) as u8;
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_save_taste_profile(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = state.borrow_mut();
            let selected: Vec<String> = mood_flow::ALL_GENRES
                .iter()
                .enumerate()
                .filter(|(idx, _)| *idx < 9 && st.taste_draft_genres[*idx])
                .map(|(_, g)| g.as_str().to_owned())
                .collect();
            st.settings.taste_genres = mood_flow::sanitize_genre_ids(&selected);
            st.settings.taste_explore = st.taste_draft_explore.min(100);
            sync_taste_ui(&ui, &mut st);
            save_settings(&ui, &mut st);
            ui.set_status("Đã lưu gu nhạc cá nhân · Đồng bộ khi có mạng".into());
        });
    }
    {
        let (state, controls, events, weak) = (state.clone(), controls.clone(), events.clone(), ui.as_weak());
        ui.on_start_mood_flow(move |mood_raw| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(mood) = mood_flow::MoodId::parse(mood_raw.as_str()) else {
                return;
            };
            let mut st = state.borrow_mut();
            if !st.mood_loading_id.is_empty() {
                return;
            }
            st.mood_loading_id = mood.as_str().to_owned();
            ui.set_mood_loading_id(mood.as_str().into());
            ui.set_status(format!("Đang trộn Mood Flow · {}…", mood.label()).into());

            let auto_sleep = mood.auto_sleep_minutes();
            if let Some(mins) = auto_sleep
                && let Some(deadline) = SleepDeadline::from_minutes(mins, Instant::now())
            {
                st.sleep_request += 1;
                st.sleep_at_end = false;
                st.sleep_deadline = Some(deadline);
                let _ = controls.send(Command::SetSleep(Some((st.sleep_request, deadline))));
                render_sleep_timer(&ui, &st);
            }

            let profile = mood_flow::TasteProfile::from_settings(&st.settings);
            let offline = st.settings.offline;
            let liked = st.library.liked.clone();
            let recent = st.queue.recent().to_vec();
            let saved_artists = st.library.saved_artists.clone();
            let sessions = st
                .recorder
                .as_ref()
                .map(|r| r.snapshot_sessions())
                .unwrap_or_default();
            let mut fallback_tracks: Vec<Track> = st
                .downloaded
                .iter()
                .map(|d| d.track.clone())
                .collect();
            if !offline {
                for s in st.home() {
                    fallback_tracks.push(s.track.clone());
                }
            }
            let ev = events.clone();
            std::thread::Builder::new()
                .name("sora-mood-flow".into())
                .spawn(move || {
                    let mut history = History::default();
                    history.replace_sessions(sessions);
                    let mut combined_liked = liked;
                    if combined_liked.is_empty() {
                        combined_liked = fallback_tracks;
                    }
                    let plan = mood_flow::build_mood_plan(
                        mood,
                        &profile,
                        &history,
                        &combined_liked,
                        &recent,
                        &saved_artists,
                        sora_mobile_core::listening::now(),
                        mood_flow::DEFAULT_TARGET_SIZE,
                    );
                    let mut radio_tracks = Vec::new();
                    let mut discovery_tracks = Vec::new();
                    if !offline {
                        for seed in plan.seeds.iter().take(2) {
                            if youtube::valid_id(&seed.id)
                                && let Ok(up_next) = youtube::radio_next(&seed.id, 12)
                            {
                                radio_tracks.extend(up_next);
                            }
                        }
                        for q in plan.discovery_queries.iter().take(2) {
                            if let Ok(found) =
                                youtube::search(q, SearchScope::Music, &|| false, |_| {})
                            {
                                discovery_tracks.extend(found.into_iter().take(10).map(|s| s.track));
                            }
                        }
                    }
                    let tracks = mood_flow::interleave_mood_queue(
                        &plan.familiar_ranked,
                        &radio_tracks,
                        &discovery_tracks,
                        profile.explore_ratio,
                        plan.target_size,
                    );
                    let _ = ev.send(Event::MoodFlowReady {
                        mood_id: mood.as_str().to_owned(),
                        mood_label: mood.label().to_owned(),
                        tracks,
                        auto_sleep_minutes: auto_sleep,
                    });
                })
                .ok();
        });
    }
    {
        ui.on_haptic(move |kind| {
            player::perform_haptic(kind);
        });
    }

    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_toggle_endless(move || {
            let mut state = state.borrow_mut();
            let enabled = !state.queue.endless_playback();
            state.queue.set_endless_playback(enabled);
            mark_sora_dirty(&mut state);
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
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_refresh_home(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state_ref = state.borrow_mut();
            if state_ref.settings.offline {
                ui.set_status("Đang bật Offline".into());
                return;
            }
            ui.set_status("Đang làm mới trang Home…".into());
            let generation = state_ref.catalog_generation;
            let desktop = state_ref.desktop.clone();
            let desktop_gen = state_ref.desktop_generation;
            let events_bg = events.clone();
            let has_ytm_auth = ytm_auth::is_authenticated();
            let seeds = account_seed_ids(&state_ref, true);
            let is_sora = state_ref.sora_session.is_some();
            if is_sora && !state_ref.sora_sync_inflight {
                trigger_sora_sync(&ui, &mut state_ref, &events);
            }
            drop(state_ref);
            std::thread::spawn(move || {
                if has_ytm_auth {
                    let feed = youtube::home_feed().map_err(|e| e.to_string());
                    let _ = events_bg.send(Event::YtmHome(generation, true, feed));
                } else if !seeds.is_empty() {
                    let picks = youtube::personalized_home_feed(&seeds, 18);
                    let feed = youtube::HomeFeed { quick_picks: picks, featured: Vec::new() };
                    let _ = events_bg.send(Event::YtmHome(generation, true, Ok(feed)));
                } else if !is_sora {
                    let feed = youtube::home_feed().map_err(|e| e.to_string());
                    let _ = events_bg.send(Event::YtmHome(generation, false, feed));
                }
                if let Some(src) = desktop
                    && let Ok(songs) = src.home()
                {
                    let _ = events_bg.send(Event::DesktopCatalog(desktop_gen, Ok(songs)));
                }
            });
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_open_featured_collection(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(item) = state.featured_collections.iter().find(|c| c.id == id.as_str()).cloned() else {
                return;
            };
            let kind = if item.id.starts_with("MPRE") || item.id.starts_with("OLAK") {
                LibraryKind::Albums
            } else if item.id.starts_with("UC") {
                LibraryKind::Artists
            } else {
                LibraryKind::Playlists
            };
            state.library_kind = Some(kind);
            state.library_id = Some(item.id.clone());
            state.library_meta = Some(SavedCollection {
                id: item.id,
                title: item.title.clone(),
                subtitle: item.subtitle,
                thumbnail: item.thumbnail,
            });
            ui.set_library_title(item.title.into());
            ui.set_collection_return_page(0);
            ui.set_page(8);
            fetch_library(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_toggle_save_collection(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let (Some(kind), Some(meta)) = (state.library_kind, state.library_meta.clone()) else {
                return;
            };
            let saved = match kind {
                LibraryKind::Albums => state.library.toggle_saved_album(meta),
                LibraryKind::Artists => state.library.toggle_saved_artist(meta),
                _ => return,
            };
            ui.set_library_saved(saved);
            save_library(&ui, &mut state);
            ui.set_status(if saved { "Đã lưu vào Thư viện" } else { "Đã bỏ lưu" }.into());
        });
    }
    {
        let (state, weak, downloads, controls, events) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
            events.clone(),
        );
        ui.on_play_library_all(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let tracks: Vec<Track> = state
                .library_songs
                .iter()
                .filter(|s| state.can_play(&s.track, &downloads))
                .map(|s| s.track.clone())
                .collect();
            if tracks.is_empty() {
                ui.set_status("Chưa có bài hát khả dụng để phát".into());
                return;
            }
            state.queue.replace(tracks, 0);
            play(&ui, &mut state, &downloads, &controls, &events);
        });
    }

    // Listening stats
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
            if state.recorder.as_mut().is_some_and(|recorder| recorder.clear(ui.get_listening_period(), playing)) {
                mark_sora_dirty(&mut state);
            } else {
                ui.set_status("Không xóa được thống kê nghe nhạc".into());
            }
        });
    }
    {
        let (state, weak, controls, downloads, events) = (
            state.clone(), ui.as_weak(), controls.clone(), downloads.clone(), events.clone(),
        );
        ui.on_play_listening(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(track) = state.listening_tracks.get(index as usize).cloned() else { return };
            if state.can_replay(&track) {
                state.queue.replace(vec![track], 0);
                play(&ui, &mut state, &downloads, &controls, &events);
            } else {
                ui.set_status("Nguồn phát của bài hát chưa sẵn sàng".into());
            }
        });
    }

    // Sleep timer
    {
        let (state, weak, controls) = (state.clone(), ui.as_weak(), controls.clone());
        ui.on_sleep_after(move |value| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(deadline) = value
                .trim()
                .parse::<u32>()
                .ok()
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

    // Sora PC Pairing
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_connect_desktop(move |address| {
            let Some(ui) = weak.upgrade() else { return };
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
                if events.send(Event::DesktopConnection(generation, result)).is_ok() && connected {
                    let _ = events.send(Event::PlaylistAccess(generation, source.playlist_editing()));
                    let result = source.home().map_err(|error| error.to_string());
                    let _ = events.send(Event::DesktopCatalog(generation, result));
                }
            });
        });
    }

    // Standalone + PC Search
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        let debounce = Timer::default();
        ui.on_search(move |query| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let query = query.trim().to_owned();
            let search_generation = state.search_generation.clone();
            let generation = search_generation.fetch_add(1, Ordering::Relaxed) + 1;
            debounce.stop();
            ui.set_search_loading(false);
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
            ui.set_search_loading(true);
            ui.set_search_status(format!("Đang tìm trên {}…", scope.label()).into());
            let events = events.clone();
            debounce.start(
                TimerMode::SingleShot,
                Duration::from_millis(220),
                move || {
                    let (events, source, query) = (events.clone(), source.clone(), query.clone());
                    let search_generation = search_generation.clone();
                    std::thread::spawn(move || {
                        let cancelled = || search_generation.load(Ordering::Relaxed) != generation;
                        if cancelled() {
                            return;
                        }
                        let result = if let Some(kind) = kind {
                            if let Some(source) = &source {
                                source
                                    .search_collections(&query, kind)
                                    .map(SearchResults::Collections)
                                    .map_err(|error| error.to_string())
                            } else {
                                youtube::search_collections(&query, kind)
                                    .map(SearchResults::Collections)
                                    .map_err(|error| error.to_string())
                            }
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

    // Standalone YouTube Music Session Import (File / Cookie / cURL)
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_refresh_account(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if state.settings.offline || ui.get_account_busy() || !ytm_auth::is_authenticated() {
                return;
            }
            refresh_account(&ui, &mut state, &events);
            let generation = state.catalog_generation;
            let ev = events.clone();
            std::thread::spawn(move || {
                let feed = youtube::home_feed().map_err(|e| e.to_string());
                let _ = ev.send(Event::YtmHome(generation, true, feed));
            });
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_google_sign_in(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if state.settings.offline || ui.get_account_busy() {
                return;
            }
            state.google_generation += 1;
            ui.set_account_notice("".into());
            match ytm_auth::open_login() {
                Ok(()) => {
                    ui.set_account_busy(true);
                    ui.set_account_notice("Chọn tệp ytmusic_session.json hoặc .txt chứa cookie…".into());
                }
                Err(error) => {
                    ui.set_account_busy(false);
                    ui.set_account_notice(error.to_string().into());
                }
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_google_confirm(move |raw| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if state.settings.offline || ui.get_account_busy() {
                return;
            }
            let Some(cookies) = ytm_auth::parse_session_input(raw.as_str()) else {
                ui.set_account_notice("Không tìm thấy SAPISID trong dữ liệu dán. Hãy dán cookie, cURL hoặc nội dung tệp ytmusic_session.json.".into());
                return;
            };
            state.google_generation += 1;
            ui.set_google_code("".into());
            let session = ytm_auth::YtmSession {
                cookies,
                name: String::new(),
                handle: String::new(),
            };
            store_ytm_session(&ui, &mut state, Some(session));
            ui.set_account_notice("Đang xác minh tài khoản Google…".into());
            refresh_account(&ui, &mut state, &events);
            let generation = state.catalog_generation;
            let ev = events.clone();
            std::thread::spawn(move || {
                let feed = youtube::home_feed().map_err(|e| e.to_string());
                let _ = ev.send(Event::YtmHome(generation, true, feed));
            });
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_google_cancel(move || {
            let Some(ui) = weak.upgrade() else { return };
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
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.google_generation += 1;
            store_ytm_session(&ui, &mut state, None);
            ytm_auth::clear_webview_cookies();
            ui.set_account_busy(false);
            ui.set_account_notice("".into());
            ui.set_status("Đã đăng xuất tài khoản Google".into());
            if !state.settings.offline && state.sora_session.is_none() && state.library.home_picks.is_empty() {
                let generation = state.catalog_generation;
                let ev = events.clone();
                std::thread::spawn(move || {
                    let feed = youtube::home_feed().map_err(|e| e.to_string());
                    let _ = ev.send(Event::YtmHome(generation, false, feed));
                });
            } else {
                state.rebuild_combined_home();
                refresh_catalog(&ui, &state);
            }
            if matches!(ui.get_page(), 7 | 8)
                || (ui.get_page() == 3 && matches!(ui.get_settings_return_page(), 7 | 8))
            {
                state.library_id = None;
                fetch_library(&ui, &mut state, &events);
            }
        });
    }

    // Sora Cloud Account & Sync (Firebase Auth + Firestore)
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_open_account(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_sora_notice("".into());
            sync_sora_account_ui(&ui, &state.borrow());
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_sora_sign_in(move |email, password| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if state.settings.offline {
                ui.set_sora_notice("Đang bật Offline · hãy tắt để đăng nhập.".into());
                return;
            }
            if ui.get_sora_busy() || ui.get_sora_google_busy() {
                return;
            }
            let email = email.trim().to_owned();
            let password = password.to_string();
            if email.is_empty() || password.is_empty() {
                ui.set_sora_notice("Vui lòng nhập đầy đủ email và mật khẩu.".into());
                return;
            }
            state.sora_generation += 1;
            let generation = state.sora_generation;
            let cfg = state.sora_config.clone();
            let events = events.clone();
            ui.set_sora_busy(true);
            ui.set_sora_notice("Đang đăng nhập Sora Cloud…".into());
            std::thread::Builder::new()
                .name("sora-sign-in".into())
                .spawn(move || {
                    let res = sora_cloud::sign_in_email(&cfg, &email, &password);
                    let _ = events.send(Event::SoraAuthDone(generation, res, "signin"));
                })
                .ok();
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_sora_sign_up(move |name, email, password| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if state.settings.offline {
                ui.set_sora_notice("Đang bật Offline · hãy tắt để đăng ký.".into());
                return;
            }
            if ui.get_sora_busy() || ui.get_sora_google_busy() {
                return;
            }
            let name = name.trim().to_owned();
            let email = email.trim().to_owned();
            let password = password.to_string();
            if email.is_empty() || password.is_empty() {
                ui.set_sora_notice("Vui lòng nhập đầy đủ email và mật khẩu.".into());
                return;
            }
            state.sora_generation += 1;
            let generation = state.sora_generation;
            let cfg = state.sora_config.clone();
            let events = events.clone();
            ui.set_sora_busy(true);
            ui.set_sora_notice("Đang tạo tài khoản Sora Cloud…".into());
            std::thread::Builder::new()
                .name("sora-sign-up".into())
                .spawn(move || {
                    let res = sora_cloud::sign_up_email(&cfg, &email, &password, &name);
                    let _ = events.send(Event::SoraAuthDone(generation, res, "signup"));
                })
                .ok();
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_sora_google_login(move || {
            let Some(ui) = weak.upgrade() else { return };
            let state = state.borrow();
            if state.settings.offline {
                ui.set_sora_notice("Đang bật Offline · hãy tắt để đăng nhập Google.".into());
                return;
            }
            if ui.get_sora_busy() || ui.get_sora_google_busy() {
                return;
            }
            ui.set_sora_google_busy(true);
            ui.set_sora_notice("Đang mở Chrome để đăng nhập Google…".into());
            if let Err(err) = google_oauth::start_chrome_google_login(&state.sora_config.android_oauth_client_id) {
                ui.set_sora_google_busy(false);
                ui.set_sora_notice(err.into());
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_sora_reset_password(move |email| {
            let Some(ui) = weak.upgrade() else { return };
            let state = state.borrow();
            if state.settings.offline {
                ui.set_sora_notice("Đang bật Offline · không thể gửi email khôi phục.".into());
                return;
            }
            if ui.get_sora_busy() || ui.get_sora_google_busy() {
                return;
            }
            let email = email.trim().to_owned();
            if email.is_empty() {
                ui.set_sora_notice("Nhập email của bạn vào ô Email rồi bấm Quên mật khẩu.".into());
                return;
            }
            let cfg = state.sora_config.clone();
            let events = events.clone();
            ui.set_sora_busy(true);
            ui.set_sora_notice("Đang gửi email đặt lại mật khẩu…".into());
            std::thread::Builder::new()
                .name("sora-reset-pw".into())
                .spawn(move || {
                    let res = sora_cloud::send_password_reset(&cfg, &email);
                    let _ = events.send(Event::SoraResetSent(res));
                })
                .ok();
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_sora_sync_now(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if state.settings.offline {
                ui.set_sora_notice("Đang bật Offline · hãy tắt để đồng bộ.".into());
                return;
            }
            ui.set_sora_notice("".into());
            trigger_sora_sync(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_sora_rename(move |name| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if state.settings.offline {
                ui.set_sora_notice("Đang bật Offline · không thể đổi tên.".into());
                return;
            }
            if ui.get_sora_busy() || ui.get_sora_google_busy() {
                return;
            }
            let Some(mut session) = state.sora_session.clone() else { return };
            let name = name.trim().to_owned();
            if name.is_empty() {
                ui.set_sora_notice("Vui lòng nhập tên hiển thị mới.".into());
                return;
            }
            state.sora_generation += 1;
            let generation = state.sora_generation;
            let cfg = state.sora_config.clone();
            let events = events.clone();
            ui.set_sora_busy(true);
            ui.set_sora_notice("Đang cập nhật tên hiển thị…".into());
            std::thread::Builder::new()
                .name("sora-rename".into())
                .spawn(move || {
                    let res = sora_cloud::update_display_name(&cfg, &mut session, &name)
                        .map(|()| session);
                    let _ = events.send(Event::SoraRenamed(generation, res));
                })
                .ok();
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_sora_logout(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.sora_generation += 1;
            state.sora_sync_inflight = false;
            state.sora_last_synced = 0;
            state.sora_local_dirty_at = None;
            state.library.home_picks.clear();
            state.library.home_featured.clear();
            state.library.home_updated_at = 0;
            state.personalized_home.clear();
            let _ = state.library.save(&state.library_path);
            store_sora_session(&ui, &mut state, None);
            state.rebuild_combined_home();
            refresh_catalog(&ui, &state);
            ui.set_sora_busy(false);
            ui.set_sora_google_busy(false);
            ui.set_sora_notice("".into());
            ui.set_status("Đã đăng xuất tài khoản Sora · Nhạc đã tải vẫn được giữ nguyên".into());
            if !state.settings.offline && !ytm_auth::is_authenticated() {
                let generation = state.catalog_generation;
                let ev = events.clone();
                std::thread::spawn(move || {
                    let feed = youtube::home_feed().map_err(|e| e.to_string());
                    let _ = ev.send(Event::YtmHome(generation, false, feed));
                });
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_sora_delete_account(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if state.settings.offline {
                ui.set_sora_notice("Đang bật Offline · không thể xóa tài khoản.".into());
                return;
            }
            if ui.get_sora_busy() || ui.get_sora_google_busy() {
                return;
            }
            let Some(session) = state.sora_session.clone() else { return };
            state.sora_generation += 1;
            let generation = state.sora_generation;
            let cfg = state.sora_config.clone();
            let events = events.clone();
            ui.set_sora_busy(true);
            ui.set_sora_notice("Đang xóa vĩnh viễn tài khoản Sora…".into());
            std::thread::Builder::new()
                .name("sora-delete-acct".into())
                .spawn(move || {
                    let res = sora_cloud::delete_account(&cfg, &session);
                    let _ = events.send(Event::SoraDeleted(generation, res));
                })
                .ok();
        });
    }

    // Play Catalog / Search Result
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
            let Some(song) = songs.get(index as usize).cloned() else {
                return;
            };
            if !state.can_play(&song.track, &downloads) {
                ui.set_status("Bật Offline · bài này chưa tải".into());
                return;
            }
            let selected_id = song.track.id.clone();
            if ui.get_page() == 1
                && SearchScope::from_ui(ui.get_search_scope()) != SearchScope::Local
                && !state.settings.offline
            {
                let q = ui.get_query().to_string();
                if state.settings.push_search_history(&q) {
                    sync_search_history_ui(&ui, &state.settings);
                    save_settings(&ui, &mut state);
                }
                let seed = song.track;
                state.pending_external = None;
                ui.set_source_needed_title("".into());
                state.queue.replace(vec![seed], 0);
                play(&ui, &mut state, &downloads, &controls, &events);
                request_search_radio(&mut state, &events);
                return;
            }
            let tracks = state
                .tracks_on_page(ui.get_page())
                .iter()
                .map(|entry| entry.track.clone())
                .collect::<Vec<_>>();
            let Some(selected) = tracks.iter().position(|entry| entry.id == selected_id) else {
                return;
            };
            state.pending_external = None;
            ui.set_source_needed_title("".into());
            state.queue.replace(tracks, selected);
            play(&ui, &mut state, &downloads, &controls, &events);
        });
    }

    // Library Hub & Collection Navigation
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_open_library(move |index| {
            let (Some(ui), Some(kind)) = (weak.upgrade(), LibraryKind::from_ui(index)) else {
                return;
            };
            let mut state = state.borrow_mut();
            state.library_kind = Some(kind);
            state.library_id = None;
            state.library_meta = None;
            ui.set_library_title(kind.title().into());
            fetch_library(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_open_search_collection(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(kind) = LibraryKind::for_search(ui.get_search_filter()) else {
                return;
            };
            let Some(item) = state
                .search_collections
                .iter()
                .find(|entry| entry.id == id.as_str())
                .cloned()
            else {
                return;
            };
            let q = ui.get_query().to_string();
            if state.settings.push_search_history(&q) {
                sync_search_history_ui(&ui, &state.settings);
                save_settings(&ui, &mut state);
            }
            ui.set_library_title(item.title.as_str().into());
            state.library_kind = Some(kind);
            state.library_id = Some(id.to_string());
            state.library_meta = Some(SavedCollection {
                id: item.id,
                title: item.title,
                subtitle: item.subtitle,
                thumbnail: item.thumbnail,
            });
            ui.set_collection_return_page(1);
            ui.set_page(8);
            fetch_library(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_open_collection(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(collection) = state
                .library_collections
                .iter()
                .find(|entry| entry.id == id.as_str())
                .cloned()
            else {
                return;
            };
            ui.set_library_title(collection.title.as_str().into());
            state.library_id = Some(collection.id.clone());
            state.library_meta = Some(SavedCollection {
                id: collection.id,
                title: collection.title,
                subtitle: collection.subtitle,
                thumbnail: collection.thumbnail,
            });
            fetch_library(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_back_from_collection(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.library_generation += 1;
            state.library_id = None;
            state.library_meta = None;
            ui.set_playlist_local(false);
            ui.set_library_can_save(false);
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

    // Hybrid Playlists (On-device mobpl_* + PC localpl_*)
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_load_playlist_choices(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(track) = state.queue.current().cloned() else { return };
            if ui.get_playlist_busy() || state.settings.offline {
                return;
            }
            ui.set_playlist_track_title(track.title.as_str().into());
            state.playlist_track = Some(track);
            let device_choices: Vec<Collection> = state
                .library
                .playlists
                .iter()
                .map(|pl| Collection {
                    id: pl.id.clone(),
                    title: pl.title.clone(),
                    subtitle: format!("{} bài hát · Trên thiết bị", pl.tracks.len()),
                    thumbnail: pl.tracks.first().map_or_else(String::new, |t| t.thumbnail.clone()),
                })
                .collect();

            if let Some(source) = state.desktop.clone() {
                ui.set_playlist_choices(ModelRc::default());
                ui.set_playlist_busy(true);
                let (generation, events) = (state.desktop_generation, events.clone());
                std::thread::spawn(move || {
                    let mut all = device_choices;
                    if let Ok(mut pc_list) = source.local_playlists() {
                        all.append(&mut pc_list);
                    }
                    let _ = events.send(Event::PlaylistChoices(generation, Ok(all)));
                });
            } else {
                let model = Rc::new(VecModel::default());
                render_collections(&state, &device_choices, &model);
                ui.set_playlist_choices(ModelRc::from(model));
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_submit_playlist(move |action, value| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            if ui.get_playlist_busy() || state.settings.offline {
                return;
            }
            let value = value.trim().to_owned();
            if matches!(action, 1 | 2) && value.chars().count() > 120 {
                ui.set_playlist_notice("Tên playlist tối đa 120 ký tự.".into());
                return;
            }
            let cur_lib_id = state.library_id.clone();
            let is_device = match action {
                1 => state.desktop.is_none(),
                2 | 3 | 5 => cur_lib_id.as_deref().is_some_and(|id| id.starts_with("mobpl_")),
                4 => value.starts_with("mobpl_"),
                _ => false,
            };

            if is_device {
                let ok = match action {
                    1 => state.library.create_playlist(&value).is_some(),
                    2 => cur_lib_id
                        .as_deref()
                        .is_some_and(|id| state.library.rename_playlist(id, &value)),
                    3 => cur_lib_id
                        .as_deref()
                        .is_some_and(|id| state.library.delete_playlist(id)),
                    4 => state
                        .playlist_track
                        .clone()
                        .is_some_and(|track| state.library.add_to_playlist(&value, track)),
                    5 => cur_lib_id
                        .as_deref()
                        .is_some_and(|id| state.library.remove_from_playlist(id, &value)),
                    _ => false,
                };
                if ok {
                    save_library(&ui, &mut state);
                    if action == 2 {
                        ui.set_library_title(value.into());
                    }
                    if ui.get_page() == 9 {
                        ui.set_page(if action == 3 { 7 } else { ui.get_playlist_return_page() });
                    }
                    if action == 3 {
                        state.library_id = None;
                        ui.set_library_title("Playlists".into());
                        ui.set_page(7);
                    }
                    if matches!(ui.get_page(), 7 | 8) {
                        fetch_library(&ui, &mut state, &events);
                    }
                    ui.set_status(
                        match action {
                            1 => "Đã tạo playlist trên thiết bị",
                            2 => "Đã đổi tên playlist",
                            3 => "Đã xóa playlist",
                            4 => "Đã thêm bài vào playlist",
                            _ => "Đã bỏ bài khỏi playlist",
                        }
                        .into(),
                    );
                } else {
                    let msg = if action == 4 {
                        "Bài hát đã có trong playlist này."
                    } else {
                        "Không thể cập nhật playlist."
                    };
                    if ui.get_page() == 9 {
                        ui.set_playlist_notice(msg.into());
                    } else {
                        ui.set_status(msg.into());
                    }
                }
                return;
            }

            let Some(source) = state.desktop.clone() else { return };
            let local_id = cur_lib_id.filter(|id| id.starts_with("localpl_"));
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
                    generation,
                    library_generation,
                    action,
                    source.change_playlist(change),
                ));
            });
        });
    }

    // Standalone Like / Rating (+ YTM Account sync when signed in)
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_toggle_rating(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(track) = state.queue.current().cloned() else { return };

            // Always update on-device Liked Songs immediately!
            let liked = state.library.toggle_like(track.clone());
            ui.set_playing_liked(liked);
            save_library(&ui, &mut state);

            if !state.settings.offline
                && ytm_auth::is_authenticated()
                && stream_resolver::valid_video_id(&track.id)
            {
                let id = track.id.clone();
                let events = events.clone();
                std::thread::spawn(move || {
                    let result = youtube::rate_track(&id, liked).map_err(|e| e.to_string());
                    let _ = events.send(Event::YtmRated(id, liked, result));
                });
            } else {
                ui.set_status(if liked { "Đã thích bài hát" } else { "Đã bỏ thích bài hát" }.into());
            }
        });
    }

    // Downloads & Recent & Transport
    {
        let (state, ui, downloads, controls, events) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
            events.clone(),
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
                play(&ui, &mut state, &downloads, &controls, &events);
            }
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
                play(&ui, &mut state, &downloads, &controls, &events);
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
            mark_sora_dirty(&mut state);
            ui.set_status("Đã xóa lịch sử nghe gần đây".into());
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
        ui.unwrap().on_next(move || {
            let mut state = state.borrow_mut();
            if let Some(index) = state.next_track(&downloads, true) {
                state.queue.select(index);
                play(&ui.unwrap(), &mut state, &downloads, &controls, &events);
            } else if state.queue.endless_playback()
                && !state.settings.offline
                && state.search_radio_generation.is_none()
            {
                request_search_radio(&mut state, &events);
            }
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
        ui.unwrap().on_previous(move || {
            let ui = ui.unwrap();
            let mut state = state.borrow_mut();
            match state
                .queue
                .previous_available(ui.get_elapsed() as u64, |track| state.can_play(track, &downloads))
            {
                Previous::Play(index) => {
                    state.queue.select(index);
                    play(&ui, &mut state, &downloads, &controls, &events);
                }
                Previous::Restart => {
                    let _ = controls.send(Command::Seek(0));
                }
                Previous::Stop => {}
            }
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
        ui.unwrap().on_play_queue(move |index| {
            let mut state = state.borrow_mut();
            let Some(track) = state.queue.tracks().get(index as usize) else { return };
            if !state.can_play(track, &downloads) {
                ui.unwrap().set_status("Bật Offline · bài này chưa tải".into());
                return;
            }
            if state.queue.select(index as usize) {
                play(&ui.unwrap(), &mut state, &downloads, &controls, &events);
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
        let (state, ui) = (state.clone(), ui.as_weak());
        ui.unwrap().on_queue_clear(move || {
            let mut state = state.borrow_mut();
            if state.queue.clear_upcoming() {
                state.search_radio_generation = None;
                player::clear_standby_stream();
                save_queue(&ui.unwrap(), &state);
            }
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
                state
                    .tracks_on_page(ui.get_page())
                    .get(index as usize)
                    .map(|entry| entry.track.clone())
            };
            if let Some(track) = track {
                let start = state.queue.current().is_none() && state.can_play(&track, &downloads);
                state.queue.enqueue(track, true);
                if start {
                    play(&ui, &mut state, &downloads, &controls, &events);
                } else {
                    save_queue(&ui, &state);
                    if !state.loaded {
                        render_track(&ui, &state);
                    }
                    ui.set_status("Đã thêm vào Hàng đợi".into());
                }
                prewarm_next_track(&state, &downloads, &events);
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
        let (state, ui, downloads, controls, events) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
            events.clone(),
        );
        ui.unwrap().on_toggle_play(move || {
            let mut state = state.borrow_mut();
            toggle_or_reopen(&ui.unwrap(), &mut state, &downloads, &controls, &events);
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
                let ms = (seconds * 1000.0) as u32;
                state.last_elapsed_ms = ms;
                state.pending_seek_ms = ms;
                let _ = controls.send(Command::Seek(ms));
            }
        });
    }
    {
        let (state, weak) = (state.clone(), ui.as_weak());
        ui.on_adjust_lyric_offset(move |delta_tenths| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(track) = state.queue.current() else { return };
            let track_id = track.id.clone();
            let Some(current_lyrics) = track.lyrics.clone() else { return };
            let new_offset = if delta_tenths == 0 {
                0.0
            } else {
                current_lyrics.offset + (f64::from(delta_tenths) / 10.0)
            };
            let updated = state
                .lyrics_overrides
                .set_offset(&track_id, &current_lyrics, new_offset);
            let _ = state.lyrics_overrides.save(&state.lyrics_overrides_path);
            if state.queue.save_current_lyrics(&track_id, updated.clone()) {
                render_lyrics(&ui, Some(&updated));
                persist_queue(&ui, &state);
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_search_lyrics(move |query| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.lyric_search_gen += 1;
            let generation = state.lyric_search_gen;
            state.lyric_search_results.clear();
            state.lyric_search_rows.set_vec(Vec::new());
            let q = query.trim().to_owned();
            if q.is_empty() {
                ui.set_lyric_search_status("Nhập tên bài hát để tìm lời trên LRCLib.".into());
                return;
            }
            ui.set_lyric_search_status(format!("Đang tìm lời cho \"{q}\"…").into());
            let ev = events.clone();
            std::thread::spawn(move || {
                let res = lyrics::search_lrclib(&q);
                let _ = ev.send(Event::LyricSearchDone(generation, res));
            });
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_pick_lyric_result(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let Some(pick) = state.lyric_search_results.get(index as usize).cloned() else { return };
            let Some(track_id) = state.queue.current().map(|t| t.id.clone()) else { return };
            state.lyrics_overrides.set(track_id.clone(), pick.lyrics.clone());
            let _ = state.lyrics_overrides.save(&state.lyrics_overrides_path);
            if state.queue.save_current_lyrics(&track_id, pick.lyrics.clone()) {
                ui.set_plain_mode(pick.synced_count == 0);
                ui.set_lyrics_status("".into());
                ui.set_lyrics_retry(false);
                render_lyrics(&ui, Some(&pick.lyrics));
                state.translation_attempt = None;
                render_translation(&ui, &state);
                request_translation(&ui, &mut state, &events);
                persist_queue(&ui, &state);
                ui.set_status("Đã lưu lời bài hát đã chọn".into());
            }
        });
    }
    {
        let (state, events, weak) = (state.clone(), events.clone(), ui.as_weak());
        ui.on_retry_lyrics(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.lyrics_attempt = None;
            request_lyrics(&ui, &mut state, &events);
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_choose_lyric_language(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            let mode = TranslationMode::from_index(index);
            if state.settings.lyrics_translation != mode {
                state.settings.lyrics_translation = mode;
                state.translation_attempt = None;
                ui.set_lyric_language(mode.index());
                render_translation(&ui, &state);
                save_settings(&ui, &mut state);
                request_translation(&ui, &mut state, &events);
            }
        });
    }
    {
        let (state, weak, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.on_retry_translation(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut state = state.borrow_mut();
            state.translation_attempt = None;
            request_translation(&ui, &mut state, &events);
        });
    }
    {
        let (state, controls) = (state.clone(), controls.clone());
        ui.on_seek(move |elapsed| {
            let mut state = state.borrow_mut();
            if let Some(recorder) = &mut state.recorder {
                recorder.reset_sample();
            }
            let ms = elapsed.max(0.0) as u32;
            state.last_elapsed_ms = ms;
            state.pending_seek_ms = ms;
            let _ = controls.send(Command::Seek(ms));
            let was_playing = state.playing_active;
            maybe_broadcast_jam_playback(&mut state, was_playing, u64::from(ms));
        });
    }

    // Playback position & Jam 250ms PLL polling
    let progress = Timer::default();
    {
        let (controls, state, weak) = (controls.clone(), state.clone(), ui.as_weak());
        progress.start(TimerMode::Repeated, Duration::from_millis(250), move || {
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

    // Download triggers
    {
        let (state, ui, jobs) = (state.clone(), ui.as_weak(), download_jobs.clone());
        ui.unwrap().on_download(move |id| {
            let mut state = state.borrow_mut();
            let Some(song) = state.song(id.as_str()) else { return };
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

    // Wake main event loop immediately when background Java MediaPlayer / Foreground Service changes state
    {
        let (wake_ui, wake_state, wake_playback, wake_dl, wake_ctrl, wake_ev) = (
            ui.as_weak(),
            state.clone(),
            playback.clone(),
            downloads.clone(),
            controls.clone(),
            events.clone(),
        );
        UI_PLAYBACK_WAKE.with(|slot| {
            *slot.borrow_mut() = Some(Rc::new(move || {
                let Some(ui) = wake_ui.upgrade() else { return };
                let Ok(mut state) = wake_state.try_borrow_mut() else {
                    return;
                };
                if player::take_java_wake() && state.loaded {
                    let _ = wake_ctrl.send(Command::Inspect);
                }
                process_google_oauth_event(&ui, &mut state, &wake_ev);
                drain_playback_state(&ui, &mut state, &wake_playback, &wake_dl, &wake_ctrl, &wake_ev);
            }));
        });
        player::set_wake_callback(Arc::new(|| {
            let _ = slint::invoke_from_event_loop(|| {
                UI_PLAYBACK_WAKE.with(|slot| {
                    if let Some(cb) = slot.borrow().as_ref().cloned() {
                        cb();
                    }
                });
            });
        }));
        voice::set_wake_callback(|| {
            let _ = slint::invoke_from_event_loop(|| {
                UI_PLAYBACK_WAKE.with(|slot| {
                    if let Some(cb) = slot.borrow().as_ref().cloned() {
                        cb();
                    }
                });
            });
        });
        google_oauth::register_wake_handler(|| {
            let _ = slint::invoke_from_event_loop(|| {
                UI_PLAYBACK_WAKE.with(|slot| {
                    if let Some(cb) = slot.borrow().as_ref().cloned() {
                        cb();
                    }
                });
            });
        });
    }

    // Main reactive UI loop (180ms) — visualizer runs natively at 60 FPS in Slint animation-tick()
    let timer = Timer::default();
    let weak = ui.as_weak();
    let event_state = state.clone();
    let bg_events = events.clone();
    let jam_rx_timer_loop = jam_reaction_timer.clone();
    timer.start(TimerMode::Repeated, Duration::from_millis(180), move || {
        let Some(ui) = weak.upgrade() else { return };
        if let Some(login) = ytm_auth::take_login_return() {
            let mut state = event_state.borrow_mut();
        process_google_oauth_event(&ui, &mut state, &bg_events);
            match login {
                ytm_auth::LoginReturn::Cookies(cookies) => {
                    let session = ytm_auth::YtmSession {
                        cookies,
                        name: String::new(),
                        handle: String::new(),
                    };
                    store_ytm_session(&ui, &mut state, Some(session));
                    ui.set_account_notice("Đang xác minh tài khoản Google…".into());
                    refresh_account(&ui, &mut state, &bg_events);
                    let generation = state.catalog_generation;
                    let ev = bg_events.clone();
                    std::thread::spawn(move || {
                        let feed = youtube::home_feed().map_err(|e| e.to_string());
                        let _ = ev.send(Event::YtmHome(generation, true, feed));
                    });
                }
                ytm_auth::LoginReturn::Invalid => {
                    ui.set_account_busy(false);
                    ui.set_account_notice("Tệp đã chọn không chứa cookie YouTube Music (thiếu SAPISID).".into());
                }
                ytm_auth::LoginReturn::Cancelled => {
                    ui.set_account_busy(false);
                    ui.set_account_notice("".into());
                }
            }
        }
        if ui.get_google_confirming()
            && !ui.get_account_busy()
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
        process_google_oauth_event(&ui, &mut state, &bg_events);

        // Targeted cover patching capped at 4 uploads per tick to keep scrolling at 60 FPS
        let mut arrived_covers = Vec::new();
        if let Some(rx) = &state.cover_rx {
            for res in rx.try_iter() {
                if res.generation == state.cover_generation {
                    arrived_covers.push(res);
                    if arrived_covers.len() >= 4 {
                        break;
                    }
                }
            }
        }
        for res in arrived_covers {
            if let Some(artwork_img) = res.image {
                let pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                    artwork_img.as_raw(),
                    artwork_img.width(),
                    artwork_img.height(),
                );
                let slint_img = slint::Image::from_rgba8(pixels);
                if let Some(bg_img) = res.backdrop {
                    let bg_pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                        bg_img.as_raw(),
                        bg_img.width(),
                        bg_img.height(),
                    );
                    state
                        .cover_backdrops
                        .insert(res.url.clone(), slint::Image::from_rgba8(bg_pixels));
                }
                if let Some(rgb) = res.ambient {
                    state.cover_ambients.insert(res.url.clone(), rgb);
                }
                if state.cover_order.len() >= 96
                    && let Some(oldest) = state.cover_order.pop_front()
                {
                    state.covers.remove(&oldest);
                    state.cover_backdrops.remove(&oldest);
                    state.cover_ambients.remove(&oldest);
                }
                state.cover_order.push_back(res.url.clone());
                state.covers.insert(res.url.clone(), slint_img.clone());

                if res.url == state.cover_for {
                    ui.set_artwork(slint_img.clone());
                    ui.set_has_art(true);
                    apply_ambient_for_current(&ui, &state);
                    apply_now_backdrop(&ui, &state);
                    if let Some(track) = state.queue.current()
                        && let Some(disk_path) = res.disk_path.as_ref().and_then(|p| p.to_str())
                    {
                        player::update_service_metadata_rich(
                            &track.title,
                            &track.artist,
                            disk_path,
                            track.duration.saturating_mul(1000),
                            state.last_elapsed_ms,
                        );
                    }
                }
                // Check anime wallpaper arrival
                let active_wp_id = state.settings.anime_wallpaper.clone();
                if !active_wp_id.is_empty() && res.url == anime_thumb_url(&active_wp_id, 1200) {
                    let theme = ui.global::<Theme>();
                    theme.set_wallpaper(slint_img.clone());
                    theme.set_has_wallpaper(true);
                }
                for (idx, spec) in ANIME_PRESETS.iter().enumerate() {
                    if res.url == anime_thumb_url(spec.id, 400)
                        && let Some(mut item) = state.anime_rows.row_data(idx)
                    {
                        item.preview = slint_img.clone();
                        item.has_preview = true;
                        state.anime_rows.set_row_data(idx, item);
                    }
                }
                // Patch ONLY active page VecModels to eliminate 7-model scan overhead
                patch_active_page_covers(&ui, &mut state, &res.url, &slint_img);
                ui.set_cover_count(state.covers.len() as i32);
            }
        }

        let mut catalog_changed = false;
        for event in updates.try_iter() {
            match event {
                Event::Catalog(generation, address, result)
                    if generation == state.catalog_generation =>
                {
                    match result {
                        Ok(songs) => {
                            let _ = std::fs::write(&configuration, address);
                            let urls: Vec<_> = songs.iter().take(16).map(|s| s.track.thumbnail.clone()).collect();
                            request_covers(&state, urls);
                            state.catalog = songs;
                            state.rebuild_combined_home();
                            if state.settings.offline
                                || SearchScope::from_ui(ui.get_search_scope()) == SearchScope::Local
                            {
                                filter_catalog(&mut state, ui.get_query().as_str());
                            }
                            catalog_changed = true;
                            ui.set_status(
                                if ui.get_page() == 3 { "Đã cập nhật nguồn nhạc" } else { "" }.into(),
                            );
                        }
                        Err(error) => {
                            ui.set_status(format!("Không kết nối được nguồn nhạc: {error}").into())
                        }
                    }
                }
                Event::Catalog(..) => {}
                Event::YtmHome(generation, is_personalized, result) if generation == state.catalog_generation => {
                    if let Ok(feed) = result {
                        if is_personalized {
                            if ytm_auth::is_authenticated() {
                                state.ytm_home = feed.quick_picks;
                                state.ytm_featured = feed.featured;
                            } else if !feed.quick_picks.is_empty() {
                                state.personalized_home = feed.quick_picks;
                            }
                        } else if !ytm_auth::is_authenticated()
                            && state.sora_session.is_none()
                            && state.library.home_picks.is_empty()
                        {
                            state.ytm_home = feed.quick_picks;
                            state.ytm_featured = feed.featured;
                        } else {
                            continue;
                        }
                        state.rebuild_combined_home();
                        let song_urls: Vec<_> = state.combined_home.iter().take(16).map(|s| s.track.thumbnail.clone()).collect();
                        let col_urls: Vec<_> = state.featured_collections.iter().take(12).map(|c| c.thumbnail.clone()).collect();
                        save_home_cache(&state.home_cache_path, &state.combined_home, &state.featured_collections);
                        request_covers(&state, song_urls.into_iter().chain(col_urls));
                        catalog_changed = true;
                        if ui.get_page() == 0 && ui.get_status().as_str().starts_with("Đang làm mới") {
                            ui.set_status("Đã làm mới trang Home".into());
                        }
                    }
                }
                Event::YtmHome(..) => {}
                Event::StreamResolved(generation, id, bypass_proxy, result)
                    if generation == state.playback_generation =>
                {
                    match result {
                        Ok(resolved) => {
                            let vol = if !state.jam_hold_paused_epoch.is_empty()
                                || state.jam_scheduled_start_at.is_some()
                            {
                                0.0
                            } else {
                                f32::from(state.settings.volume) / 100.0
                            };
                            let spd = f32::from(state.settings.speed) / 100.0;
                            let dsp = state.dsp_config();
                            let media = if bypass_proxy {
                                Media::OnlineWithHeaders(
                                    resolved.url.to_string(),
                                    resolved.user_agent,
                                )
                            } else {
                                match stream_proxy::register(&id, resolved.clone()) {
                                    Ok(proxy_url) => Media::Online(proxy_url),
                                    Err(_) => Media::OnlineWithHeaders(
                                        resolved.url.to_string(),
                                        resolved.user_agent,
                                    ),
                                }
                            };
                            ui.set_engine_state(1);
                            let resume_ms = state.pending_seek_ms;
                            state.loaded = controls
                                .send(Command::Load(
                                    generation,
                                    media,
                                    vol,
                                    spd,
                                    dsp,
                                    resume_ms,
                                ))
                                .is_ok();
                            state.opening = state.loaded;
                            state.opening_since = Some(Instant::now());
                            if !state.loaded {
                                ui.set_status("Không mở được trình phát".into());
                            }
                        }
                        Err(error) => {
                            state.opening = false;
                            state.opening_since = None;
                            state.loaded = false;
                            state.playing_active = false;
                            player::stop_service();
                            ui.set_engine_state(0);
                            ui.set_playing(false);
                            if let Some(room) = &state.jam_room
                                && room.state.playback.sync_phase == "preparing"
                                && room.state.playback.track.as_ref().is_some_and(|t| t.id == id)
                            {
                                let epoch = room.state.playback.track_epoch.clone();
                                state.jam_failed_track_id = id.clone();
                                state.jam_hold_paused_epoch.clear();
                                let vol = f32::from(state.settings.volume) / 100.0;
                                let _ = controls.send(Command::SetVolume(vol));
                                report_jam_ready(&mut state, &epoch, "f", "");
                                ui.set_jam_sync_label("Lỗi tải bài • Bấm Thử lại".into());
                            }
                            ui.set_status(format!("Không phát được ({id}): {error}").into());
                        }
                    }
                }
                Event::StreamResolved(..) => {}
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
                            state.search_radio_generation = None;
                            state.google_generation += 1;
                            state.google_flow = None;
                            ui.set_google_confirming(false);
                            ui.set_google_code("".into());
                            ui.set_google_available(false);
                            ui.set_pc_authenticated(false);
                            ui.set_account_busy(false);
                            ui.set_account_notice("".into());
                            ui.set_google_name(state.google_account().map_or("", |a| &a.name).into());
                            refresh_account(&ui, &mut state, &bg_events);
                            state.library_generation += 1;
                            state.library_songs.clear();
                            state.library_collections.clear();
                            render_collections(&state, &state.library_collections, &state.collection_rows);
                            if matches!(ui.get_page(), 7 | 8)
                                || (ui.get_page() == 3 && matches!(ui.get_settings_return_page(), 7 | 8))
                            {
                                fetch_library(&ui, &mut state, &bg_events);
                            }
                            state.desktop_home.clear();
                            state.rebuild_combined_home();
                            state.settings.desktop_url = state
                                .desktop
                                .as_ref()
                                .map_or("", DesktopSource::address)
                                .to_owned();
                            ui.set_desktop_url(state.settings.desktop_url.as_str().into());
                            ui.set_desktop_connected(state.desktop.is_some());
                            save_settings(&ui, &mut state);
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
                Event::PlaylistAccess(..) => {}
                Event::PlaylistChoices(generation, result) if generation == state.desktop_generation => {
                    ui.set_playlist_busy(false);
                    match result {
                        Ok(choices) => {
                            let model = Rc::new(VecModel::default());
                            render_collections(&state, &choices, &model);
                            ui.set_playlist_choices(ModelRc::from(model));
                        }
                        Err(_) => ui.set_playlist_notice("Không tải được danh sách playlist".into()),
                    }
                }
                Event::PlaylistChoices(..) => {}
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
                        if library_generation == state.library_generation
                            && (library_visible || returning_to_library)
                        {
                            if action == 3 {
                                state.library_id = None;
                                ui.set_library_title("Playlists".into());
                                ui.set_page(7);
                            }
                            fetch_library(&ui, &mut state, &bg_events);
                        }
                        ui.set_status(
                            match action {
                                1 => "Đã tạo playlist trên PC",
                                2 => "Đã đổi tên playlist",
                                3 => "Đã xóa playlist",
                                4 => "Đã thêm bài vào playlist",
                                _ => "Đã bỏ bài khỏi playlist",
                            }
                            .into(),
                        );
                    } else {
                        let error = "Chưa lưu được. Kiểm tra kết nối và quyền sửa playlist trên Sora PC.";
                        if ui.get_page() == 9 {
                            ui.set_playlist_notice(error.into());
                        } else {
                            ui.set_status(error.into());
                        }
                    }
                }
                Event::PlaylistChanged(..) => {}
                Event::Rating(desktop, playback, result)
                    if state.rating_probe == Some((desktop, playback))
                        && desktop == state.desktop_generation
                        && playback == state.playback_generation
                        && !state.settings.offline
                        && state.google_account().is_none() =>
                {
                    state.rating_editable = result.as_ref().is_some_and(|r| r.editable);
                    let local_liked = state
                        .queue
                        .current()
                        .is_some_and(|t| state.library.is_liked(&t.id));
                    ui.set_playing_liked(local_liked || result.is_some_and(|r| r.liked));
                    ui.set_rating_busy(false);
                }
                Event::RatingChanged(generation, id, result)
                    if state.rating_change.as_ref().is_some_and(|(p, t)| *p == generation && *t == id) =>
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
                                ui.set_status(
                                    if rating.remote_synced {
                                        if rating.liked { "Đã thích bài trên YouTube Music" } else { "Đã bỏ thích bài trên YouTube Music" }
                                    } else if rating.liked {
                                        "Đã thích bài trên Sora PC"
                                    } else {
                                        "Đã bỏ thích bài trên Sora PC"
                                    }
                                    .into(),
                                );
                            }
                            Err(_) => ui.set_status("Đã lưu cục bộ (chưa đồng bộ lên PC)".into()),
                        }
                    }
                }
                Event::Rating(..) | Event::RatingChanged(..) => {}
                Event::DesktopCatalog(generation, Ok(songs)) if generation == state.desktop_generation => {
                    let urls: Vec<_> = songs.iter().take(12).map(|s| s.track.thumbnail.clone()).collect();
                    state.desktop_home = songs;
                    state.rebuild_combined_home();
                    request_covers(&state, urls);
                    catalog_changed = true;
                }
                Event::DesktopCatalog(..) => {}
                Event::YtmAccount(generation, result) if generation == state.google_generation => {
                    ui.set_account_busy(false);
                    match result {
                        Ok((name, handle)) => {
                            if let Some(mut session) = state.ytm_session.clone() {
                                session.name = name;
                                session.handle = handle;
                                store_ytm_session(&ui, &mut state, Some(session));
                            }
                            ui.set_account_notice("".into());
                            ui.set_status("Đã đăng nhập YouTube Music".into());
                            if matches!(ui.get_page(), 7 | 8)
                                || (ui.get_page() == 3 && matches!(ui.get_settings_return_page(), 7 | 8))
                            {
                                fetch_library(&ui, &mut state, &bg_events);
                            }
                        }
                        Err(err) => {
                            if err.contains("hết hạn") || err.contains("không hợp lệ") {
                                store_ytm_session(&ui, &mut state, None);
                            }
                            ui.set_account_notice(err.into());
                        }
                    }
                }
                Event::YtmAccount(..) => {}
                Event::YtmRated(id, liked, result) => {
                    if state.queue.current().is_some_and(|t| t.id == id) {
                        match result {
                            Ok(()) => ui.set_status(
                                if liked {
                                    "Đã thích bài trên YouTube Music"
                                } else {
                                    "Đã bỏ thích bài trên YouTube Music"
                                }
                                .into(),
                            ),
                            Err(_) => ui.set_status(
                                if liked {
                                    "Đã thích bài hát (lưu trên máy)"
                                } else {
                                    "Đã bỏ thích bài hát"
                                }
                                .into(),
                            ),
                        }
                    }
                }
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
                        fetch_library(&ui, &mut state, &bg_events);
                    }
                }
                Event::Google(..) => {}
                Event::Lyrics(generation, id, lyrics)
                    if generation == state.desktop_generation
                        && !state.settings.offline
                        && state.queue.current().is_some_and(|track| track.id == id) =>
                {
                    let existing_plain = state
                        .queue
                        .current()
                        .and_then(|t| t.lyrics.as_ref())
                        .is_some_and(|l| !l.is_empty() && l.synced.is_empty());
                    let overridden = state
                        .lyrics_overrides
                        .get(&id)
                        .filter(|l| !l.synced.is_empty())
                        .cloned();
                    match overridden.map(Ok).unwrap_or(lyrics) {
                        Ok(lyrics) if !lyrics.is_empty() => {
                            if existing_plain && lyrics.synced.is_empty() {
                                // Keep existing plain lyrics untouched if no synced upgrade was found
                            } else {
                                ui.set_lyrics_status("".into());
                                ui.set_lyrics_retry(false);
                                if state.queue.save_current_lyrics(&id, lyrics) {
                                    render_lyrics(
                                        &ui,
                                        state.queue.current().and_then(|t| t.lyrics.as_ref()),
                                    );
                                    if state.jam_room.is_some() {
                                        let idx = compute_active_lyric_idx(&state, ui.get_elapsed().max(0.0) as u32);
                                        if ui.get_active_lyric() != idx {
                                            ui.set_active_lyric(idx);
                                        }
                                    }
                                    state.translation_attempt = None;
                                    render_translation(&ui, &state);
                                    request_translation(&ui, &mut state, &bg_events);
                                    persist_queue(&ui, &state);
                                }
                            }
                        }
                        Ok(_) => {
                            if !existing_plain {
                                ui.set_lyrics_status("Chưa có lời cho bài này".into());
                                ui.set_lyrics_retry(false);
                            }
                        }
                        Err(_) => {
                            if !existing_plain {
                                ui.set_lyrics_status("Không tải được lời bài hát".into());
                                ui.set_lyrics_retry(true);
                            }
                        }
                    }
                }
                Event::Lyrics(..) => {}
                Event::LyricSearchDone(search_gen, result) if search_gen == state.lyric_search_gen => {
                    match result {
                        Ok(cands) => {
                            let rows: Vec<SongRow> = cands
                                .iter()
                                .map(|c| SongRow {
                                    id: c.title.clone().into(),
                                    title: c.title.clone().into(),
                                    artist: format!(
                                        "{} • {}",
                                        c.artist,
                                        if c.synced_count > 0 {
                                            format!("SYNCED {}", c.synced_count)
                                        } else {
                                            "PLAIN".into()
                                        }
                                    )
                                    .into(),
                                    artwork: slint::Image::default(),
                                    has_art: false,
                                    download_label: "".into(),
                                    can_download: false,
                                    needs_source: false,
                                })
                                .collect();
                            state.lyric_search_results = cands;
                            state.lyric_search_rows.set_vec(rows);
                            ui.set_lyric_search_status(
                                if state.lyric_search_results.is_empty() {
                                    "Không tìm thấy lời khớp. Thử rút gọn tên bài hát.".into()
                                } else {
                                    "".into()
                                },
                            );
                        }
                        Err(err) => {
                            ui.set_lyric_search_status(err.into());
                        }
                    }
                }
                Event::LyricSearchDone(..) => {}
                Event::NextStreamReady(next_id, proxy_url, ua) => {
                    update_audio_cache_ui(&ui);
                    let still_next = state
                        .queue
                        .current_index()
                        .and_then(|idx| state.queue.tracks().get(idx + 1))
                        .is_some_and(|t| t.id == next_id);
                    if still_next {
                        player::prepare_next_stream(&proxy_url, ua.as_deref());
                    }
                }
                Event::Translation(desktop, playback, mode, result)
                    if (desktop, playback, mode)
                        == (state.desktop_generation, state.playback_generation, state.settings.lyrics_translation)
                        && !state.settings.offline =>
                {
                    if result.is_ok_and(|lines| state.queue.save_current_translation(mode, lines)) {
                        render_translation(&ui, &state);
                        persist_queue(&ui, &state);
                    } else {
                        ui.set_translation_notice("Chưa lấy được bản dịch cho bài này.".into());
                        ui.set_translation_retry(true);
                    }
                }
                Event::Translation(..) => {}
                Event::Search(generation, result)
                    if generation == state.search_generation.load(Ordering::Relaxed)
                        && !state.settings.offline =>
                {
                    ui.set_search_loading(false);
                    match result {
                        Ok(SearchResults::Songs(songs)) => {
                            let urls: Vec<_> = songs.iter().take(12).map(|s| s.track.thumbnail.clone()).collect();
                            request_covers(&state, urls);
                            state.visible = songs;
                            update_catalog_rows(&state, &state.visible, &state.search_rows);
                            ui.set_search_status("".into());
                        }
                        Ok(SearchResults::Collections(items)) => {
                            let urls: Vec<_> = items.iter().take(12).map(|i| i.thumbnail.clone()).collect();
                            request_covers(&state, urls);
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
                            prewarm_next_track(&state, &downloads, &bg_events);
                        }
                    }
                }
                Event::Library(generation, result)
                    if generation == state.library_generation && !state.settings.offline =>
                {
                    ui.set_library_loading(false);
                    let status = match result {
                        Ok(LibraryContent::Collections(items, authenticated)) => {
                            let urls: Vec<_> = items.iter().take(12).map(|i| i.thumbnail.clone()).collect();
                            request_covers(&state, urls);
                            state.library_collections = items;
                            render_collections(&state, &state.library_collections, &state.collection_rows);
                            if state.library_collections.is_empty() && !authenticated {
                                "Đăng nhập Google trong Cài đặt để đồng bộ mục này".to_owned()
                            } else {
                                String::new()
                            }
                        }
                        Ok(LibraryContent::Tracks { title, subtitle, songs }) => {
                            let merged = if state.library_id.is_none()
                                && matches!(state.library_kind, Some(LibraryKind::Liked))
                            {
                                let mut seen = HashSet::new();
                                let mut all = Vec::new();
                                for s in state
                                    .library
                                    .liked
                                    .iter()
                                    .cloned()
                                    .map(|t| song_from_track(&state, t))
                                    .chain(songs)
                                {
                                    if seen.insert(s.track.id.clone()) {
                                        all.push(s);
                                    }
                                }
                                all
                            } else {
                                songs
                            };
                            let urls: Vec<_> = merged.iter().take(12).map(|s| s.track.thumbnail.clone()).collect();
                            request_covers(&state, urls);
                            state.library_songs = merged;
                            ui.set_library_title(title.into());
                            let final_subtitle = if subtitle == "Not signed in" {
                                "Chưa đăng nhập tài khoản Google".to_owned()
                            } else if state.library_id.is_none()
                                && matches!(state.library_kind, Some(LibraryKind::Liked))
                                && !state.library_songs.is_empty()
                            {
                                format!("{} bài hát đã thích", state.library_songs.len())
                            } else {
                                subtitle
                            };
                            ui.set_library_subtitle(final_subtitle.into());
                            catalog_changed = true;
                            String::new()
                        }
                        Err(error) => {
                            if !state.library_songs.is_empty() || !state.library_collections.is_empty() {
                                ui.set_status("Chưa đồng bộ được YouTube Music".into());
                                String::new()
                            } else {
                                format!("Không tải được thư viện: {error}")
                            }
                        }
                    };
                    ui.set_library_status(status.into());
                }
                Event::Library(..) => {}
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
                Event::UpdateChecked(result) => {
                    ui.set_update_checking(false);
                    match result {
                        Ok(info) => {
                            ui.set_update_available(info.has_update);
                            ui.set_update_remote_version(info.remote_version.as_str().into());
                            ui.set_update_changelog(info.changelog.as_str().into());
                            ui.set_update_status(info.note.as_str().into());
                            state.update_info = Some(info);
                        }
                        Err(error) => {
                            ui.set_update_status(error.into());
                        }
                    }
                }
                Event::UpdateProgress(pct) => {
                    ui.set_update_progress(i32::from(pct));
                }
                Event::UpdateDownloaded(result) => {
                    ui.set_update_downloading(false);
                    match result {
                        Ok(path) => {
                            state.downloaded_apk = Some(path.clone());
                            ui.set_update_ready(true);
                            ui.set_update_status("Đã tải xong gói cập nhật. Đang mở trình cài đặt…".into());
                            if let Err(err) = app_updater::launch_installer(&path) {
                                ui.set_update_status(err.into());
                            }
                        }
                        Err(error) => {
                            ui.set_update_status(error.into());
                        }
                    }
                }
                Event::JamBusy(busy) => {
                    ui.set_jam_busy(busy);
                }
                Event::JamNotice(msg) => {
                    ui.set_jam_notice(msg.into());
                    state.jam_notice_set_at = Some(Instant::now());
                }
                Event::JamSoraRefreshed(refreshed) => {
                    store_sora_session(&ui, &mut state, Some(refreshed));
                }
                Event::JamRoomUpdated {
                    room,
                    self_uid,
                    clock_offset_ms,
                    rtt_ms,
                    new_reactions,
                    identity_label,
                } => {
                    state.jam_room = Some(room);
                    state.jam_self_uid = self_uid;
                    state.jam_clock_offset_ms = clock_offset_ms;
                    state.jam_rtt_ms = rtt_ms;
                    state.jam_identity_label = identity_label;
                    render_jam_ui(&ui, &state);
                    apply_jam_room_sync(&ui, &mut state, &downloads, &controls, &bg_events);
                    if !new_reactions.is_empty() {
                        push_floating_reactions(
                            &mut state,
                            new_reactions,
                            &jam_rx_timer_loop,
                            event_state.clone(),
                        );
                    }
                }
                Event::JamKicked(msg) => {
                    voice::leave();
                    state.jam_room = None;
                    state.jam_applied_track_id.clear();
                    state.jam_applied_is_playing = false;
                    state.jam_lyric_offset_ms = 0;
                    state.jam_prebuffered_id.clear();
                    reset_jam_sync_transient(&mut state);
                    let restore_vol = f32::from(state.settings.volume) / 100.0;
                    let _ = controls.send(Command::SetVolume(restore_vol));
                    state.jam_notice_set_at = Some(Instant::now());
                    state.jam_last_speed_factor = 1.0;
                    state.jam_suppress_broadcast_until = None;
                    state.jam_last_pll_at = None;
                    state.jam_last_drift_seek_at = None;
                    state.jam_messages.clear();
                    state.jam_seen_chat_ids.clear();
                    state.jam_chat_unread = 0;
                    state.jam_voice_peers.clear();
                    reset_jam_voice_local(&ui, &mut state, &controls);
                    let _ = controls.send(Command::SetSpeed(f32::from(state.settings.speed) / 100.0));
                    render_jam_ui(&ui, &state);
                    ui.set_jam_notice(msg.clone().into());
                    ui.set_status(msg.into());
                }
                Event::JamLeft => {
                    voice::leave();
                    state.jam_room = None;
                    state.jam_applied_track_id.clear();
                    state.jam_applied_is_playing = false;
                    state.jam_lyric_offset_ms = 0;
                    state.jam_prebuffered_id.clear();
                    reset_jam_sync_transient(&mut state);
                    let restore_vol = f32::from(state.settings.volume) / 100.0;
                    let _ = controls.send(Command::SetVolume(restore_vol));
                    state.jam_notice_set_at = Some(Instant::now());
                    state.jam_last_speed_factor = 1.0;
                    state.jam_suppress_broadcast_until = None;
                    state.jam_last_pll_at = None;
                    state.jam_last_drift_seek_at = None;
                    state.jam_messages.clear();
                    state.jam_seen_chat_ids.clear();
                    state.jam_chat_unread = 0;
                    state.jam_voice_peers.clear();
                    reset_jam_voice_local(&ui, &mut state, &controls);
                    let _ = controls.send(Command::SetSpeed(f32::from(state.settings.speed) / 100.0));
                    render_jam_ui(&ui, &state);
                    ui.set_status("Đã rời phòng Sora Jam".into());
                }
                Event::JamRadioDone { added, notice } => {
                    state.jam_radio_busy = false;
                    ui.set_jam_radio_busy(false);
                    ui.set_jam_notice(notice.clone().into());
                    if !notice.is_empty() {
                        state.jam_notice_set_at = Some(Instant::now());
                    }
                    if added > 0 || !notice.is_empty() {
                        ui.set_status(notice.into());
                    }
                }
                Event::AvatarPicked(data_uri) => {
                    let clean = sora_mobile_core::settings::sanitize_profile_avatar(
                        &data_uri,
                        sora_mobile_core::settings::MAX_PROFILE_AVATAR_CHARS,
                    );
                    if !clean.is_empty() {
                        state.settings.profile_avatar = clean.clone();
                        let _ = state.settings.save(&state.settings_path);
                        sync_avatar_ui(&ui, &mut state);
                        if let Some(tx) = &state.jam_tx {
                            let dname = state
                                .sora_session
                                .as_ref()
                                .map(|s| s.display_name.clone())
                                .unwrap_or_default();
                            let _ = tx.send(JamCmd::SyncProfile {
                                display_name: dname,
                                avatar: clean,
                            });
                        }
                        ui.set_sora_notice("Đã cập nhật ảnh đại diện!".into());
                        ui.set_status("Đã cập nhật ảnh đại diện".into());
                    }
                }
                Event::JamNextLyricsReady(track_id, lyr) => {
                    if state.jam_prebuffered_lyrics.len() >= 4 {
                        state.jam_prebuffered_lyrics.clear();
                    }
                    state.jam_prebuffered_lyrics.insert(track_id, lyr);
                }
                Event::JamChatUpdated(msgs) => {
                    let had_baseline = !state.jam_seen_chat_ids.is_empty();
                    let chat_visible = ui.get_page() == 15 && !state.jam_chat_tab_hidden;
                    if had_baseline && !chat_visible {
                        let new_others = msgs
                            .iter()
                            .filter(|m| {
                                !state.jam_seen_chat_ids.contains(&m.id)
                                    && m.uid != state.jam_self_uid
                            })
                            .count() as i32;
                        state.jam_chat_unread = (state.jam_chat_unread + new_others).min(99);
                    } else if chat_visible {
                        state.jam_chat_unread = 0;
                    }
                    state.jam_seen_chat_ids.clear();
                    for m in &msgs {
                        state.jam_seen_chat_ids.insert(m.id.clone());
                    }
                    state.jam_messages = msgs;
                    render_jam_chat_and_voice_ui(&ui, &state);
                }
                Event::JamVoiceUpdated { peers, signals } => {
                    state.jam_voice_peers = peers;
                    render_jam_chat_and_voice_ui(&ui, &state);
                    if state.jam_in_voice || state.jam_voice_connecting {
                        let peers_json =
                            serde_json::to_string(&state.jam_voice_peers).unwrap_or_else(|_| "[]".into());
                        let sigs_json =
                            serde_json::to_string(&signals).unwrap_or_else(|_| "[]".into());
                        voice::sync_peers_and_signals(&peers_json, &sigs_json);
                    }
                }
                Event::JamVoiceJoined(sid) => {
                    state.jam_voice_session_id = sid;
                    if !state.jam_voice_connecting {
                        state.jam_in_voice = true;
                    }
                    render_jam_chat_and_voice_ui(&ui, &state);
                }
                Event::JamVoiceLeft => {
                    reset_jam_voice_local(&ui, &mut state, &controls);
                }
                Event::MoodFlowReady {
                    mood_id,
                    mood_label,
                    tracks,
                    auto_sleep_minutes,
                } => {
                    if state.mood_loading_id == mood_id {
                        state.mood_loading_id.clear();
                        ui.set_mood_loading_id("".into());
                    }
                    if tracks.is_empty() {
                        ui.set_status("Chưa đủ bài phù hợp để tạo Mood Flow này.".into());
                    } else {
                        let count = tracks.len();
                        state.queue.replace(tracks, 0);
                        render_queue(&ui, &state);
                        play(&ui, &mut state, &downloads, &controls, &bg_events);
                        let notice = if let Some(mins) = auto_sleep_minutes {
                            format!("Mood Flow · {mood_label} ({count} bài) · Hẹn giờ tắt {mins}p")
                        } else {
                            format!("Mood Flow · {mood_label} ({count} bài)")
                        };
                        ui.set_status(notice.into());
                    }
                }
                Event::SoraAuthDone(generation, result, kind)
                    if generation == state.sora_generation =>
                {
                    ui.set_sora_busy(false);
                    ui.set_sora_google_busy(false);
                    match result {
                        Ok(session) => {
                            store_sora_session(&ui, &mut state, Some(session));
                            state.sora_last_synced = 0;
                            let notice = match kind {
                                "signup" => "Tạo tài khoản Sora thành công! Đang đồng bộ…",
                                "google" => "Đăng nhập Google thành công! Đang đồng bộ…",
                                _ => "Đăng nhập thành công! Đang đồng bộ…",
                            };
                            ui.set_sora_notice(notice.into());
                            trigger_sora_sync(&ui, &mut state, &bg_events);
                        }
                        Err(err) => {
                            ui.set_sora_notice(err.into());
                        }
                    }
                }
                Event::SoraAuthDone(..) => {}
                Event::SoraResetSent(result) => {
                    ui.set_sora_busy(false);
                    match result {
                        Ok(()) => ui.set_sora_notice(
                            "Đã gửi email đặt lại mật khẩu. Hãy kiểm tra hộp thư (kể cả Spam)."
                                .into(),
                        ),
                        Err(err) => ui.set_sora_notice(err.into()),
                    }
                }
                Event::SoraRenamed(generation, result)
                    if generation == state.sora_generation =>
                {
                    ui.set_sora_busy(false);
                    match result {
                        Ok(session) => {
                            store_sora_session(&ui, &mut state, Some(session));
                            ui.set_sora_notice("Đã cập nhật tên hiển thị.".into());
                        }
                        Err(err) => ui.set_sora_notice(err.into()),
                    }
                }
                Event::SoraRenamed(..) => {}
                Event::SoraDeleted(generation, result)
                    if generation == state.sora_generation =>
                {
                    ui.set_sora_busy(false);
                    ui.set_sora_google_busy(false);
                    match result {
                        Ok(()) => {
                            state.sora_sync_inflight = false;
                            state.sora_last_synced = 0;
                            state.sora_local_dirty_at = None;
                            store_sora_session(&ui, &mut state, None);
                            ui.set_sora_notice(
                                "Đã xóa vĩnh viễn tài khoản Sora. Nhạc đã tải vẫn được giữ trên máy."
                                    .into(),
                            );
                            ui.set_status("Đã xóa tài khoản Sora".into());
                        }
                        Err(err) => ui.set_sora_notice(err.into()),
                    }
                }
                Event::SoraDeleted(..) => {}
                Event::SoraSynced(generation, result)
                    if generation == state.sora_generation =>
                {
                    state.sora_sync_inflight = false;
                    match result {
                        Ok((session, sync_result)) => {
                            store_sora_session(&ui, &mut state, Some(session));
                            apply_remote_sync(
                                &ui,
                                &mut state,
                                sync_result,
                                &controls,
                                &bg_events,
                            );
                            catalog_changed = true;
                            if ui.get_page() == 14 {
                                ui.set_sora_notice("Đã đồng bộ dữ liệu với Sora Cloud.".into());
                            }
                        }
                        Err(err) => {
                            sync_sora_account_ui(&ui, &state);
                            if ui.get_page() == 14 {
                                ui.set_sora_notice(err.into());
                            }
                        }
                    }
                }
                Event::SoraSynced(..) => {}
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
        if catalog_changed {
            refresh_catalog(&ui, &state);
        }

        // Only evaluate lyrics / translation / rating when page == 5 and context actually changed
        let page = ui.get_page();
        if page != state.last_synced_page && state.covers_dirty {
            match page {
                0 | 1 => refresh_catalog(&ui, &state),
                2 => render_downloads(&ui, &mut state),
                7 => render_collections(&state, &state.library_collections, &state.collection_rows),
                8 => update_catalog_rows(&state, &state.library_songs, &state.library_rows),
                11 => update_recent_rows(&mut state),
                _ => {}
            }
            state.covers_dirty = false;
        }
        if page == 5
            && (state.last_synced_page != 5
                || state.last_synced_playback != state.playback_generation
                || state.last_synced_desktop != state.desktop_generation)
        {
            state.last_synced_page = page;
            state.last_synced_playback = state.playback_generation;
            state.last_synced_desktop = state.desktop_generation;
            request_lyrics(&ui, &mut state, &bg_events);
            request_translation(&ui, &mut state, &bg_events);
            request_rating(&ui, &mut state, &bg_events);
        } else if page != 5 {
            state.last_synced_page = page;
        }

        // Drain playback updates & remote notifications/MediaSession controls
        drain_playback_state(&ui, &mut state, &playback, &downloads, &controls, &bg_events);

        // Auto-expire top micro-pill status notifications cleanly (1.6s normal / 3.2s error)
        let cur_status = ui.get_status().to_string();
        if cur_status != state.last_seen_status {
            state.last_seen_status = cur_status.clone();
            if cur_status.is_empty() {
                state.status_expires_at = None;
            } else {
                let lower = cur_status.to_lowercase();
                let is_err = lower.contains("không ")
                    || lower.contains("lỗi")
                    || lower.contains("mất kết nối")
                    || lower.contains("offline")
                    || lower.contains("chưa sẵn sàng");
                state.status_expires_at = Some(
                    Instant::now() + Duration::from_millis(if is_err { 3200 } else { 1600 }),
                );
            }
        } else if !cur_status.is_empty()
            && state
                .status_expires_at
                .is_some_and(|exp| Instant::now() >= exp)
        {
            state.last_seen_status.clear();
            state.status_expires_at = None;
            ui.set_status("".into());
        }

        // Debounced auto-sync for dirty Sora Cloud data (2.5s)
        if state.sora_session.is_some()
            && !state.settings.offline
            && !state.sora_sync_inflight
            && state
                .sora_local_dirty_at
                .is_some_and(|dirty_at| dirty_at.elapsed() >= Duration::from_millis(2500))
        {
            trigger_sora_sync(&ui, &mut state, &bg_events);
        }
    });

    // Fast cold-start: defer initial Sora Cloud sync & update check by 2.5s so frame 1 is instant
    let boot_defer_timer = Timer::default();
    if !state.borrow().settings.offline {
        let is_ytm = ytm_auth::is_authenticated();
        let is_sora = state.borrow().sora_session.is_some();
        if is_ytm {
            refresh_account(&ui, &mut state.borrow_mut(), &events);
            let generation = state.borrow().catalog_generation;
            let home_ev = events.clone();
            std::thread::Builder::new()
                .name("sora-boot-home".into())
                .spawn(move || {
                    let feed = youtube::home_feed().map_err(|e| e.to_string());
                    let _ = home_ev.send(Event::YtmHome(generation, true, feed));
                })?;
        } else if is_sora {
            let needs_radio = state.borrow().library.home_picks.is_empty();
            let seeds = account_seed_ids(&state.borrow(), false);
            if needs_radio && !seeds.is_empty() {
                let generation = state.borrow().catalog_generation;
                let home_ev = events.clone();
                std::thread::Builder::new()
                    .name("sora-boot-home-radio".into())
                    .spawn(move || {
                        let picks = youtube::personalized_home_feed(&seeds, 18);
                        if !picks.is_empty() {
                            let feed = youtube::HomeFeed { quick_picks: picks, featured: Vec::new() };
                            let _ = home_ev.send(Event::YtmHome(generation, true, Ok(feed)));
                        }
                    })?;
            }
        } else {
            let generation = state.borrow().catalog_generation;
            let home_ev = events.clone();
            std::thread::Builder::new()
                .name("sora-boot-home".into())
                .spawn(move || {
                    let feed = youtube::home_feed().map_err(|e| e.to_string());
                    let _ = home_ev.send(Event::YtmHome(generation, false, feed));
                })?;
        }

        let weak_boot = ui.as_weak();
        let state_boot = state.clone();
        let events_boot = events.clone();
        boot_defer_timer.start(TimerMode::SingleShot, Duration::from_millis(2500), move || {
            let Some(ui) = weak_boot.upgrade() else { return };
            let mut st = state_boot.borrow_mut();
            if st.settings.offline {
                return;
            }
            if st.sora_session.is_some() {
                trigger_sora_sync(&ui, &mut st, &events_boot);
            }
            if st.settings.auto_check_updates {
                let upd_ev = events_boot.clone();
                let _ = std::thread::Builder::new()
                    .name("sora-boot-update".into())
                    .spawn(move || {
                        if let Ok(info) = app_updater::check_for_updates()
                            && info.has_update
                        {
                            let _ = upd_ev.send(Event::UpdateChecked(Ok(info)));
                        }
                    });
            }
        });
    }

    let result = ui.run();
    drop(boot_defer_timer);
    jam_reaction_timer.stop();
    UI_PLAYBACK_WAKE.with(|slot| {
        slot.borrow_mut().take();
    });
    player::stop_service();
    if let Some(writer) = state.borrow_mut().queue_writer.take() {
        writer.close().map_err(|_| std::io::Error::other("Không lưu được hàng đợi"))?;
    }
    if let Some(recorder) = state.borrow_mut().recorder.take() {
        recorder.close();
    }
    result?;
    Ok(())
}

fn toggle_or_reopen(
    ui: &SoraWindow,
    state: &mut State,
    downloads: &Downloads,
    controls: &mpsc::Sender<Command>,
    events: &mpsc::Sender<Event>,
) {
    let stuck_opening = state.opening
        && state
            .opening_since
            .is_some_and(|t| t.elapsed() > Duration::from_secs(10));
    if !state.loaded || stuck_opening {
        let resume = state.last_elapsed_ms;
        state.mid_song_retries = 0;
        play_from(ui, state, downloads, controls, events, resume, false, false);
    } else if state.streaming
        && !state.playing_active
        && state.stream_freshness.needs_stream_refresh_on_resume(Instant::now())
    {
        let resume = state.last_elapsed_ms;
        state.mid_song_retries = 0;
        ui.set_status("Đang làm mới luồng phát…".into());
        play_from(ui, state, downloads, controls, events, resume, true, false);
    } else {
        let _ = controls.send(Command::Toggle);
    }
}

fn mark_playback_started(ui: &SoraWindow, state: &mut State) {
    state.opening = false;
    state.opening_since = None;
    ui.set_playing(true);
    ui.set_engine_state(2);
    ui.set_status("".into());
    if state.queue.record_current_playback() {
        update_recent_rows(state);
        persist_queue(ui, state);
        mark_sora_dirty(state);
    }
    if let Some(track) = state.queue.current().cloned()
        && let Some(recorder) = &mut state.recorder
    {
        recorder.start_track(track);
    }
}

fn finish_or_advance_track(
    ui: &SoraWindow,
    state: &mut State,
    downloads: &Downloads,
    controls: &mpsc::Sender<Command>,
    events: &mpsc::Sender<Event>,
) {
    state.playing_active = false;
    state.opening = false;
    state.opening_since = None;
    ui.set_playing(false);
    if let Some(recorder) = &mut state.recorder {
        recorder.finish_track();
    }
    if state.sleep_at_end {
        state.sleep_at_end = false;
        state.loaded = false;
        ui.set_engine_state(0);
        player::stop_service();
        render_sleep_timer(ui, state);
        ui.set_status("Hẹn giờ tắt nhạc · Đã dừng sau khi hết bài".into());
    } else if state
        .sleep_deadline
        .is_none_or(|deadline| !deadline.remaining(Instant::now()).is_zero())
        && let Some(index) = state.next_track(downloads, false)
    {
        state.queue.select(index);
        play(ui, state, downloads, controls, events);
    } else {
        state.loaded = false;
        ui.set_engine_state(0);
        player::stop_service();
    }
}

fn try_mid_song_recover(
    ui: &SoraWindow,
    state: &mut State,
    downloads: &Downloads,
    controls: &mpsc::Sender<Command>,
    events: &mpsc::Sender<Event>,
    resume_ms: u32,
) -> bool {
    if !state.streaming || state.mid_song_retries >= 3 {
        return false;
    }
    let Some(track) = state.queue.current() else {
        return false;
    };
    if !stream_resolver::valid_video_id(&track.id) {
        return false;
    }
    let attempt = state.mid_song_retries;
    let next_retry = attempt + 1;
    let (target_ms, bypass_proxy) = match attempt {
        0 => (resume_ms.max(state.last_elapsed_ms), false),
        1 => (resume_ms.max(state.last_elapsed_ms), true),
        _ => (0, false),
    };
    play_from(ui, state, downloads, controls, events, target_ms, true, bypass_proxy);
    state.mid_song_retries = next_retry;
    true
}

fn drain_playback_state(
    ui: &SoraWindow,
    state: &mut State,
    playback: &RefCell<player::Events>,
    downloads: &Downloads,
    controls: &mpsc::Sender<Command>,
    events: &mpsc::Sender<Event>,
) {
    drain_voice_engine(ui, state, controls);
    // Auto-hide Jam notice banner after 4 seconds so it never sticks permanently on screen.
    if let Some(shown_at) = state.jam_notice_set_at
        && shown_at.elapsed() >= Duration::from_secs(4)
    {
        state.jam_notice_set_at = None;
        ui.set_jam_notice("".into());
    }
    // Fire scheduled Jam GO timestamp with high precision (monotonic Instant), verifying room/epoch/track first.
    if let Some(go_at) = state.jam_scheduled_start_at
        && Instant::now() >= go_at
    {
        let sched_ep = state.jam_scheduled_epoch.clone();
        state.jam_scheduled_start_at = None;
        state.jam_hold_paused_epoch.clear();
        let vol = f32::from(state.settings.volume) / 100.0;
        let _ = controls.send(Command::SetVolume(vol));
        let valid_go = state.jam_room.as_ref().is_some_and(|r| {
            let pb = &r.state.playback;
            pb.is_playing
                && pb.track_epoch == sched_ep
                && state
                    .queue
                    .current()
                    .is_some_and(|c| pb.track.as_ref().is_some_and(|t| t.id == c.id))
        });
        if valid_go && state.loaded && !state.opening {
            suppress_jam_broadcast(state, 2000);
            state.last_elapsed_ms = 0;
            state.pending_seek_ms = 0;
            let _ = controls.send(Command::Seek(0));
            if !state.playing_active {
                let _ = controls.send(Command::Toggle);
            }
            state.jam_applied_is_playing = true;
        }
    }
    let reports = playback.borrow_mut().drain();
    for (generation, status) in reports {
        if generation != state.playback_generation
            && !matches!(status, Ok(Update::SleepElapsed { .. }))
        {
            continue;
        }
        match status {
            Ok(Update::Preparing) => {
                state.opening = true;
                ui.set_engine_state(1);
            }
            Ok(Update::Playing(playing)) => {
                if !state.jam_hold_paused_epoch.is_empty() && playing {
                    let hold_epoch = state.jam_hold_paused_epoch.clone();
                    let still_preparing = state
                        .jam_room
                        .as_ref()
                        .is_some_and(|r| {
                            r.state.playback.sync_phase == "preparing"
                                && r.state.playback.track_epoch == hold_epoch
                        });
                    state.opening = false;
                    state.opening_since = None;
                    state.jam_hold_paused_epoch.clear();
                    if still_preparing {
                        let vol = f32::from(state.settings.volume) / 100.0;
                        let _ = controls.send(Command::Pause);
                        let _ = controls.send(Command::Seek(0));
                        let _ = controls.send(Command::SetVolume(vol));
                        state.playing_active = false;
                        state.jam_applied_is_playing = false;
                        ui.set_playing(false);
                        ui.set_engine_state(1);
                        report_jam_ready(state, &hold_epoch, "r", "");
                        continue;
                    } else if state.jam_scheduled_start_at.is_some() {
                        let _ = controls.send(Command::Pause);
                        let _ = controls.send(Command::Seek(0));
                        state.playing_active = false;
                        state.jam_applied_is_playing = false;
                        ui.set_playing(false);
                        continue;
                    } else {
                        let vol = f32::from(state.settings.volume) / 100.0;
                        let _ = controls.send(Command::SetVolume(vol));
                    }
                } else if state.jam_scheduled_start_at.is_some() && playing {
                    state.opening = false;
                    state.opening_since = None;
                    let _ = controls.send(Command::Pause);
                    let _ = controls.send(Command::Seek(0));
                    state.playing_active = false;
                    state.jam_applied_is_playing = false;
                    ui.set_playing(false);
                    continue;
                }
                let just_opened = state.opening && playing;
                state.opening = false;
                state.opening_since = None;
                state.playing_active = playing;
                state.stream_freshness.record_pause_state(!playing);
                maybe_broadcast_jam_playback(state, playing, u64::from(state.last_elapsed_ms));
                if just_opened {
                    if state.jam_room.is_some() {
                        state.jam_last_drift_seek_at = None;
                    }
                    mark_playback_started(ui, state);
                } else {
                    ui.set_playing(playing);
                    ui.set_engine_state(if playing { 2 } else { 0 });
                    if playing {
                        ui.set_status("".into());
                    } else if let Some(recorder) = &mut state.recorder {
                        recorder.reset_sample();
                        recorder.flush();
                    }
                }
            }
            Ok(Update::Position { elapsed, duration, playing }) => {
                if !state.jam_hold_paused_epoch.is_empty() && playing {
                    let hold_epoch = state.jam_hold_paused_epoch.clone();
                    let still_preparing = state.jam_room.as_ref().is_some_and(|r| {
                        r.state.playback.sync_phase == "preparing"
                            && r.state.playback.track_epoch == hold_epoch
                    });
                    state.opening = false;
                    state.opening_since = None;
                    state.jam_hold_paused_epoch.clear();
                    if still_preparing {
                        let vol = f32::from(state.settings.volume) / 100.0;
                        let _ = controls.send(Command::Pause);
                        let _ = controls.send(Command::Seek(0));
                        let _ = controls.send(Command::SetVolume(vol));
                        state.playing_active = false;
                        state.jam_applied_is_playing = false;
                        ui.set_playing(false);
                        ui.set_engine_state(1);
                        report_jam_ready(state, &hold_epoch, "r", "");
                        continue;
                    } else if state.jam_scheduled_start_at.is_some() {
                        let _ = controls.send(Command::Pause);
                        let _ = controls.send(Command::Seek(0));
                        state.playing_active = false;
                        state.jam_applied_is_playing = false;
                        ui.set_playing(false);
                        continue;
                    } else {
                        let vol = f32::from(state.settings.volume) / 100.0;
                        let _ = controls.send(Command::SetVolume(vol));
                    }
                }
                let just_opened = state.opening && playing;
                if state.opening {
                    state.opening = false;
                    state.opening_since = None;
                }
                state.playing_active = playing;
                if elapsed > 0 {
                    state.last_elapsed_ms = elapsed;
                }
                if playing && elapsed > state.pending_seek_ms.saturating_add(5_000) {
                    state.mid_song_retries = 0;
                }
                if just_opened {
                    mark_playback_started(ui, state);
                } else if ui.get_playing() != playing {
                    ui.set_playing(playing);
                    ui.set_engine_state(if playing { 2 } else { 0 });
                    if !playing && let Some(recorder) = &mut state.recorder {
                        recorder.reset_sample();
                        recorder.flush();
                    }
                }
                let speed = state.settings.speed;
                if let Some(recorder) = &mut state.recorder
                    && recorder.sample(elapsed.min(duration), playing, speed)
                    && ui.get_page() == 13
                {
                    recorder.summary(ui.get_listening_period());
                }
                let clamped_elapsed = elapsed.min(duration) as f32;
                let dur_f32 = duration as f32;
                if (ui.get_duration() - dur_f32).abs() >= 1.0 {
                    ui.set_duration(dur_f32);
                }
                if clamped_elapsed == 0.0 || (ui.get_elapsed() - clamped_elapsed).abs() >= 250.0 {
                    ui.set_elapsed(clamped_elapsed);
                }
                if elapsed.abs_diff(state.last_service_progress_ms) >= 2_000 {
                    state.last_service_progress_ms = elapsed;
                    player::update_service_progress(elapsed.min(duration), duration);
                }
                // Pre-buffer Jam queue[0] stream + lyrics 15s before current track ends
                if let Some(room) = &state.jam_room
                    && duration > 15_000
                    && elapsed.saturating_add(15_000) >= duration
                    && let Some(next_item) = room.state.queue.first()
                    && !next_item.track.id.is_empty()
                    && state.jam_prebuffered_id != next_item.track.id
                {
                    let next_track = Track::from(&next_item.track);
                    let next_id = next_track.id.clone();
                    state.jam_prebuffered_id = next_id.clone();
                    if !state.settings.offline
                        && downloads.audio_path(&next_id).is_none()
                        && stream_resolver::valid_video_id(&next_id)
                    {
                        let ev_stream = events.clone();
                        let next_id_ev = next_id.clone();
                        stream_proxy::prefetch_next_track(next_id.clone(), move |proxy_url| {
                            let _ = ev_stream.send(Event::NextStreamReady(next_id_ev, proxy_url, None));
                        });
                        let ev_lyr = events.clone();
                        let _ = std::thread::Builder::new()
                            .name("sora-jam-next-lyrics".into())
                            .spawn(move || {
                                if let Ok(lyr) = lyrics::lookup(None, &next_track)
                                    && !lyr.is_empty()
                                {
                                    let _ = ev_lyr.send(Event::JamNextLyricsReady(next_id, lyr));
                                }
                            });
                    }
                }
                let idx = compute_active_lyric_idx(state, elapsed);
                if ui.get_active_lyric() != idx {
                    ui.set_active_lyric(idx);
                }
                if state.jam_room.is_some()
                    && state
                        .jam_last_pll_at
                        .is_none_or(|t| t.elapsed() >= Duration::from_millis(220))
                {
                    run_jam_drift_pll(ui, state, controls);
                }
            }
            Ok(Update::Completed { elapsed, duration }) => {
                let resume = elapsed.max(state.last_elapsed_ms);
                let premature = state.streaming
                    && duration > 10_000
                    && resume.saturating_add(4_500) < duration;
                if premature && try_mid_song_recover(ui, state, downloads, controls, events, resume) {
                    continue;
                }
                finish_or_advance_track(ui, state, downloads, controls, events);
            }
            Ok(Update::NeedsReopen { resume_ms }) => {
                let resume = resume_ms.max(state.last_elapsed_ms);
                state.mid_song_retries = 0;
                state.stream_freshness.record_pause_state(false);
                if state.streaming {
                    ui.set_status("Đang làm mới luồng phát…".into());
                }
                play_from(ui, state, downloads, controls, events, resume, state.streaming, false);
            }
            Ok(Update::SleepElapsed { request, reopen })
                if request == state.sleep_request && state.sleep_deadline.is_some() =>
            {
                state.sleep_deadline = None;
                state.playing_active = false;
                if generation == state.playback_generation {
                    state.loaded &= !reopen;
                } else {
                    let _ = controls.send(Command::Pause);
                }
                ui.set_playing(false);
                ui.set_engine_state(0);
                if let Some(recorder) = &mut state.recorder {
                    recorder.reset_sample();
                    recorder.flush();
                }
                render_sleep_timer(ui, state);
                ui.set_status("Hẹn giờ tắt nhạc · Đã tạm dừng".into());
            }
            Ok(Update::SleepElapsed { .. }) => {}
            Ok(Update::Paused) => {
                state.opening = false;
                state.opening_since = None;
                state.playing_active = false;
                state.stream_freshness.record_pause_state(true);
                maybe_broadcast_jam_playback(state, false, u64::from(state.last_elapsed_ms));
                ui.set_playing(false);
                ui.set_engine_state(0);
                if let Some(recorder) = &mut state.recorder {
                    recorder.reset_sample();
                    recorder.flush();
                }
            }
            Ok(Update::Unchanged) => {}
            Err(error) => {
                let resume = state.last_elapsed_ms;
                if try_mid_song_recover(ui, state, downloads, controls, events, resume) {
                    continue;
                }
                if let Some(recorder) = &mut state.recorder {
                    recorder.finish_track();
                }
                state.loaded = false;
                state.opening = false;
                state.opening_since = None;
                state.playing_active = false;
                player::stop_service();
                ui.set_playing(false);
                ui.set_engine_state(0);
                if let Some(room) = &state.jam_room
                    && room.state.playback.sync_phase == "preparing"
                    && let Some(cur) = state.queue.current()
                    && room.state.playback.track.as_ref().is_some_and(|t| t.id == cur.id)
                {
                    let epoch = room.state.playback.track_epoch.clone();
                    let tid = cur.id.clone();
                    state.jam_failed_track_id = tid;
                    state.jam_hold_paused_epoch.clear();
                    let vol = f32::from(state.settings.volume) / 100.0;
                    let _ = controls.send(Command::SetVolume(vol));
                    report_jam_ready(state, &epoch, "f", "");
                    ui.set_jam_sync_label("Lỗi tải bài • Bấm Thử lại".into());
                }
                let friendly = if error.contains("-1004") || error.contains("Loi doc luong") {
                    "Mất kết nối luồng phát (-1004). Kiểm tra mạng rồi bấm Phát để thử lại.".to_owned()
                } else {
                    format!("Không phát được: {error}")
                };
                ui.set_status(friendly.into());
            }
        }
    }

    for remote in player::take_remote_commands() {
        match remote {
            RemoteCommand::Toggle => {
                toggle_or_reopen(ui, state, downloads, controls, events);
            }
            RemoteCommand::Play => {
                if !state.loaded {
                    toggle_or_reopen(ui, state, downloads, controls, events);
                } else if !state.playing_active && !state.opening {
                    toggle_or_reopen(ui, state, downloads, controls, events);
                }
            }
            RemoteCommand::Pause => {
                if state.loaded {
                    let _ = controls.send(Command::Pause);
                }
            }
            RemoteCommand::Next => {
                if let Some(index) = state.next_track(downloads, true) {
                    state.queue.select(index);
                    play(ui, state, downloads, controls, events);
                }
            }
            RemoteCommand::Prev => {
                match state
                    .queue
                    .previous_available(ui.get_elapsed() as u64, |track| state.can_play(track, downloads))
                {
                    Previous::Play(index) => {
                        state.queue.select(index);
                        play(ui, state, downloads, controls, events);
                    }
                    Previous::Restart => {
                        let _ = controls.send(Command::Seek(0));
                    }
                    Previous::Stop => {}
                }
            }
            RemoteCommand::Seek(ms) => {
                if state.loaded {
                    state.last_elapsed_ms = ms;
                    state.pending_seek_ms = ms;
                    let _ = controls.send(Command::Seek(ms));
                }
            }
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    let data_directory = app.internal_data_path().expect("app sandbox directory");
    slint::android::init(app).expect("initialize Slint Android backend");
    run(data_directory).expect("run Sora Mobile");
}
