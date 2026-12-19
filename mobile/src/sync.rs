use crate::{
    library::{LocalPlaylist, OnDeviceLibrary, SavedCollection},
    listening::{History, Session},
    lyrics::TranslationMode,
    queue::Track,
    settings::Settings,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_CLOUD_LIKED: usize = 1200;
pub const MAX_CLOUD_PLAYLISTS: usize = 100;
pub const MAX_CLOUD_PLAYLIST_TRACKS: usize = 400;
pub const MAX_CLOUD_COLLECTIONS: usize = 400;
pub const MAX_CLOUD_RECENT: usize = 120;
pub const MAX_CLOUD_SESSIONS: usize = 1200;
pub const MAX_CLOUD_HOME_PICKS: usize = 40;
pub const MAX_CLOUD_HOME_FEATURED: usize = 20;

const MAX_PLAYLIST_TITLE_CHARS: usize = 120;
const MAX_FIRESTORE_PAYLOAD_BYTES: usize = 380 * 1024;

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

fn default_taste_explore() -> u8 {
    crate::settings::default_taste_explore()
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloudLibraryDoc {
    #[serde(default = "default_schema_version", alias = "schema_version")]
    pub schema_version: u32,
    #[serde(alias = "updated_at")]
    pub updated_at: i64,
    pub liked: Vec<Track>,
    pub playlists: Vec<LocalPlaylist>,
    #[serde(alias = "saved_albums")]
    pub saved_albums: Vec<SavedCollection>,
    #[serde(alias = "saved_artists")]
    pub saved_artists: Vec<SavedCollection>,
    #[serde(default, alias = "home_picks")]
    pub home_picks: Vec<Track>,
    #[serde(default, alias = "home_featured")]
    pub home_featured: Vec<SavedCollection>,
    #[serde(default, alias = "home_updated_at")]
    pub home_updated_at: i64,
}

impl Default for CloudLibraryDoc {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            updated_at: 0,
            liked: Vec::new(),
            playlists: Vec::new(),
            saved_albums: Vec::new(),
            saved_artists: Vec::new(),
            home_picks: Vec::new(),
            home_featured: Vec::new(),
            home_updated_at: 0,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloudHistoryDoc {
    #[serde(default = "default_schema_version", alias = "schema_version")]
    pub schema_version: u32,
    #[serde(alias = "updated_at")]
    pub updated_at: i64,
    pub recent: Vec<Track>,
    pub sessions: Vec<Session>,
}

impl Default for CloudHistoryDoc {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            updated_at: 0,
            recent: Vec::new(),
            sessions: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CloudSettingsDoc {
    #[serde(default = "default_schema_version", alias = "schema_version")]
    pub schema_version: u32,
    #[serde(alias = "updated_at")]
    pub updated_at: i64,
    pub theme: String,
    #[serde(alias = "eq_preset")]
    pub eq_preset: String,
    #[serde(alias = "eq_bands")]
    pub eq_bands: [i8; 10],
    #[serde(alias = "bass_boost")]
    pub bass_boost: u8,
    pub reverb: u8,
    #[serde(alias = "crossfade_sec")]
    pub crossfade_sec: u8,
    pub normalize: bool,
    #[serde(alias = "visualizer_mode")]
    pub visualizer_mode: String,
    #[serde(alias = "anime_wallpaper")]
    pub anime_wallpaper: String,
    pub speed: u16,
    #[serde(alias = "lyrics_translation")]
    pub lyrics_translation: TranslationMode,
    #[serde(alias = "search_history")]
    pub search_history: Vec<String>,
    pub endless: bool,
    #[serde(default, alias = "taste_genres")]
    pub taste_genres: Vec<String>,
    #[serde(default = "default_taste_explore", alias = "taste_explore")]
    pub taste_explore: u8,
    #[serde(default, alias = "profile_avatar")]
    pub profile_avatar: String,
}

impl Default for CloudSettingsDoc {
    fn default() -> Self {
        let base = Settings::default();
        Self {
            schema_version: SCHEMA_VERSION,
            updated_at: 0,
            theme: base.theme,
            eq_preset: base.eq_preset,
            eq_bands: base.eq_bands,
            bass_boost: base.bass_boost,
            reverb: base.reverb,
            crossfade_sec: base.crossfade_sec,
            normalize: base.normalize,
            visualizer_mode: base.visualizer_mode,
            anime_wallpaper: base.anime_wallpaper,
            speed: base.speed,
            lyrics_translation: base.lyrics_translation,
            search_history: base.search_history,
            endless: true,
            taste_genres: base.taste_genres,
            taste_explore: base.taste_explore,
            profile_avatar: base.profile_avatar,
        }
    }
}

fn sanitize_track(track: &Track) -> Track {
    let mut clean = track.clone();
    clean.path = None;
    clean.lyrics = None;
    clean
}

fn clean_playlist_title(title: &str) -> String {
    title.trim().chars().take(MAX_PLAYLIST_TITLE_CHARS).collect()
}

fn normalized_playlist_title(title: &str) -> String {
    title.trim().to_lowercase()
}

fn fallback_playlist_id(title: &str, salt: usize) -> String {
    let mut hasher = Sha256::new();
    hasher.update(title.as_bytes());
    hasher.update((salt as u64).to_le_bytes());
    let digest = hasher.finalize();
    let hex: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
    format!("mobpl_{hex}")
}

fn dedup_tracks<'a>(
    tracks: impl Iterator<Item = &'a Track>,
    limit: usize,
    sanitize: bool,
) -> Vec<Track> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for track in tracks {
        if out.len() >= limit {
            break;
        }
        if track.id.trim().is_empty() || !seen.insert(track.id.clone()) {
            continue;
        }
        out.push(if sanitize {
            sanitize_track(track)
        } else {
            track.clone()
        });
    }
    out
}

fn dedup_collections<'a>(
    items: impl Iterator<Item = &'a SavedCollection>,
    limit: usize,
) -> Vec<SavedCollection> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        if out.len() >= limit {
            break;
        }
        if item.id.trim().is_empty() || !seen.insert(item.id.clone()) {
            continue;
        }
        out.push(item.clone());
    }
    out
}

fn cap_library_doc_bytes(doc: &mut CloudLibraryDoc) {
    while let Ok(encoded) = serde_json::to_vec(doc) {
        if encoded.len() <= MAX_FIRESTORE_PAYLOAD_BYTES {
            break;
        }
        let ratio = (MAX_FIRESTORE_PAYLOAD_BYTES as f64 / encoded.len() as f64) * 0.85;
        let total_playlist_tracks: usize = doc.playlists.iter().map(|pl| pl.tracks.len()).sum();
        if total_playlist_tracks > 0 {
            for pl in &mut doc.playlists {
                if !pl.tracks.is_empty() {
                    let target = ((pl.tracks.len() as f64) * ratio).floor() as usize;
                    let keep = target.min(pl.tracks.len().saturating_sub(1));
                    pl.tracks.truncate(keep);
                }
            }
            continue;
        }
        if doc.liked.len() > 100 {
            let target = ((doc.liked.len() as f64) * ratio).floor() as usize;
            let keep = target.min(doc.liked.len().saturating_sub(1));
            doc.liked.truncate(keep);
            continue;
        }
        if !doc.playlists.is_empty() {
            let keep = ((doc.playlists.len() as f64) * ratio).floor() as usize;
            doc.playlists.truncate(keep.min(doc.playlists.len().saturating_sub(1)));
            continue;
        }
        if !doc.saved_albums.is_empty() {
            let keep = doc.saved_albums.len() / 2;
            doc.saved_albums.truncate(keep);
            continue;
        }
        if !doc.saved_artists.is_empty() {
            let keep = doc.saved_artists.len() / 2;
            doc.saved_artists.truncate(keep);
            continue;
        }
        if !doc.home_picks.is_empty() {
            doc.home_picks.truncate(doc.home_picks.len() / 2);
            continue;
        }
        if !doc.home_featured.is_empty() {
            doc.home_featured.truncate(doc.home_featured.len() / 2);
            continue;
        }
        if !doc.liked.is_empty() {
            doc.liked.truncate(doc.liked.len() / 2);
        } else {
            break;
        }
    }
}

fn cap_history_doc_bytes(doc: &mut CloudHistoryDoc) {
    while let Ok(encoded) = serde_json::to_vec(doc) {
        if encoded.len() <= MAX_FIRESTORE_PAYLOAD_BYTES {
            break;
        }
        let ratio = (MAX_FIRESTORE_PAYLOAD_BYTES as f64 / encoded.len() as f64) * 0.85;
        if doc.sessions.len() > 50 {
            let target_keep = (((doc.sessions.len() as f64) * ratio).floor() as usize).max(1);
            let drop_count = doc
                .sessions
                .len()
                .saturating_sub(target_keep)
                .max(1)
                .min(doc.sessions.len());
            doc.sessions.drain(..drop_count);
        } else if !doc.recent.is_empty() {
            doc.recent.truncate(doc.recent.len() / 2);
        } else if !doc.sessions.is_empty() {
            doc.sessions.remove(0);
        } else {
            break;
        }
    }
}

pub fn snapshot_library(local: &OnDeviceLibrary, updated_at: i64) -> CloudLibraryDoc {
    let mut playlists = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_titles = HashSet::new();
    for (idx, pl) in local.playlists.iter().enumerate() {
        if playlists.len() >= MAX_CLOUD_PLAYLISTS {
            break;
        }
        let title = clean_playlist_title(&pl.title);
        let id = if pl.id.trim().is_empty() {
            if title.is_empty() {
                continue;
            }
            fallback_playlist_id(&title, idx)
        } else {
            pl.id.trim().to_owned()
        };
        let norm_title = normalized_playlist_title(&title);
        if !seen_ids.insert(id.clone()) {
            continue;
        }
        if !norm_title.is_empty() && !seen_titles.insert(norm_title) {
            continue;
        }
        playlists.push(LocalPlaylist {
            id,
            title,
            tracks: dedup_tracks(pl.tracks.iter(), MAX_CLOUD_PLAYLIST_TRACKS, true),
        });
    }

    let mut doc = CloudLibraryDoc {
        schema_version: SCHEMA_VERSION,
        updated_at,
        liked: dedup_tracks(local.liked.iter(), MAX_CLOUD_LIKED, true),
        playlists,
        saved_albums: dedup_collections(local.saved_albums.iter(), MAX_CLOUD_COLLECTIONS),
        saved_artists: dedup_collections(local.saved_artists.iter(), MAX_CLOUD_COLLECTIONS),
        home_picks: dedup_tracks(local.home_picks.iter(), MAX_CLOUD_HOME_PICKS, true),
        home_featured: dedup_collections(local.home_featured.iter(), MAX_CLOUD_HOME_FEATURED),
        home_updated_at: local.home_updated_at,
    };
    cap_library_doc_bytes(&mut doc);
    doc
}

pub fn snapshot_history(recent: &[Track], history: &History, updated_at: i64) -> CloudHistoryDoc {
    let mut doc = CloudHistoryDoc {
        schema_version: SCHEMA_VERSION,
        updated_at,
        recent: dedup_tracks(recent.iter(), MAX_CLOUD_RECENT, true),
        sessions: normalize_sessions(history.sessions().iter(), true),
    };
    cap_history_doc_bytes(&mut doc);
    doc
}

pub fn snapshot_settings(
    settings: &Settings,
    endless: bool,
    updated_at: i64,
) -> CloudSettingsDoc {
    let mut clamped = settings.clone();
    clamped.clamp();
    CloudSettingsDoc {
        schema_version: SCHEMA_VERSION,
        updated_at,
        theme: clamped.theme,
        eq_preset: clamped.eq_preset,
        eq_bands: clamped.eq_bands,
        bass_boost: clamped.bass_boost,
        reverb: clamped.reverb,
        crossfade_sec: clamped.crossfade_sec,
        normalize: clamped.normalize,
        visualizer_mode: clamped.visualizer_mode,
        anime_wallpaper: clamped.anime_wallpaper,
        speed: clamped.speed,
        lyrics_translation: clamped.lyrics_translation,
        search_history: clamped.search_history,
        endless,
        taste_genres: clamped.taste_genres,
        taste_explore: clamped.taste_explore,
        profile_avatar: clamped.profile_avatar,
    }
}

pub fn merge_library(
    local: &mut OnDeviceLibrary,
    local_updated_at: i64,
    remote: &CloudLibraryDoc,
) -> CloudLibraryDoc {
    let merged_updated_at = local_updated_at.max(remote.updated_at);

    // Union liked: preserve local order & local tracks first, append new remote tracks sanitized.
    let mut seen_liked = HashSet::new();
    let mut merged_liked = Vec::new();
    for track in &local.liked {
        if merged_liked.len() >= MAX_CLOUD_LIKED {
            break;
        }
        if !track.id.trim().is_empty() && seen_liked.insert(track.id.clone()) {
            merged_liked.push(track.clone());
        }
    }
    for track in &remote.liked {
        if merged_liked.len() >= MAX_CLOUD_LIKED {
            break;
        }
        if !track.id.trim().is_empty() && seen_liked.insert(track.id.clone()) {
            merged_liked.push(sanitize_track(track));
        }
    }
    local.liked = merged_liked;

    // Union playlists by id or trimmed case-insensitive title, merging tracks up to 100 / 400.
    let mut merged_playlists: Vec<LocalPlaylist> = Vec::new();
    let mut id_to_idx: HashMap<String, usize> = HashMap::new();
    let mut title_to_idx: HashMap<String, usize> = HashMap::new();

    for (idx, pl) in local.playlists.iter().enumerate() {
        let title = clean_playlist_title(&pl.title);
        let norm = normalized_playlist_title(&title);
        let raw_id = pl.id.trim();
        let existing = (!raw_id.is_empty())
            .then(|| id_to_idx.get(raw_id).copied())
            .flatten()
            .or_else(|| (!norm.is_empty()).then(|| title_to_idx.get(&norm).copied()).flatten());

        if let Some(target_idx) = existing {
            merge_playlist_tracks(&mut merged_playlists[target_idx].tracks, &pl.tracks, false);
        } else if merged_playlists.len() < MAX_CLOUD_PLAYLISTS {
            let id = if raw_id.is_empty() {
                if title.is_empty() {
                    continue;
                }
                fallback_playlist_id(&title, idx)
            } else {
                raw_id.to_owned()
            };
            let pos = merged_playlists.len();
            if !id.is_empty() {
                id_to_idx.insert(id.clone(), pos);
            }
            if !norm.is_empty() {
                title_to_idx.insert(norm, pos);
            }
            merged_playlists.push(LocalPlaylist {
                id,
                title,
                tracks: dedup_tracks(pl.tracks.iter(), MAX_CLOUD_PLAYLIST_TRACKS, false),
            });
        }
    }

    for (idx, r_pl) in remote.playlists.iter().enumerate() {
        let title = clean_playlist_title(&r_pl.title);
        let norm = normalized_playlist_title(&title);
        let raw_id = r_pl.id.trim();
        let existing = (!raw_id.is_empty())
            .then(|| id_to_idx.get(raw_id).copied())
            .flatten()
            .or_else(|| (!norm.is_empty()).then(|| title_to_idx.get(&norm).copied()).flatten());

        if let Some(target_idx) = existing {
            if merged_playlists[target_idx].id.is_empty() && !raw_id.is_empty() {
                merged_playlists[target_idx].id = raw_id.to_owned();
                id_to_idx.insert(raw_id.to_owned(), target_idx);
            }
            if merged_playlists[target_idx].title.is_empty() && !title.is_empty() {
                merged_playlists[target_idx].title = title;
            }
            merge_playlist_tracks(&mut merged_playlists[target_idx].tracks, &r_pl.tracks, true);
        } else if merged_playlists.len() < MAX_CLOUD_PLAYLISTS {
            if raw_id.is_empty() && title.is_empty() {
                continue;
            }
            let id = if raw_id.is_empty() {
                fallback_playlist_id(&title, 1000 + idx)
            } else {
                raw_id.to_owned()
            };
            let pos = merged_playlists.len();
            id_to_idx.insert(id.clone(), pos);
            if !norm.is_empty() {
                title_to_idx.insert(norm, pos);
            }
            merged_playlists.push(LocalPlaylist {
                id,
                title,
                tracks: dedup_tracks(r_pl.tracks.iter(), MAX_CLOUD_PLAYLIST_TRACKS, true),
            });
        }
    }
    local.playlists = merged_playlists;

    local.saved_albums = dedup_collections(
        local.saved_albums.iter().chain(remote.saved_albums.iter()),
        MAX_CLOUD_COLLECTIONS,
    );
    local.saved_artists = dedup_collections(
        local.saved_artists.iter().chain(remote.saved_artists.iter()),
        MAX_CLOUD_COLLECTIONS,
    );

    // LWW on home_updated_at without letting an empty side wipe a non-empty Home feed.
    let remote_wins_home = remote.home_updated_at >= local.home_updated_at;
    let pick_tracks = |first: &[Track], second: &[Track], sanitize_first: bool, sanitize_second: bool| {
        if !first.is_empty() {
            dedup_tracks(first.iter(), MAX_CLOUD_HOME_PICKS, sanitize_first)
        } else {
            dedup_tracks(second.iter(), MAX_CLOUD_HOME_PICKS, sanitize_second)
        }
    };
    let pick_cols = |first: &[SavedCollection], second: &[SavedCollection]| {
        if !first.is_empty() {
            dedup_collections(first.iter(), MAX_CLOUD_HOME_FEATURED)
        } else {
            dedup_collections(second.iter(), MAX_CLOUD_HOME_FEATURED)
        }
    };
    if remote_wins_home {
        local.home_picks = pick_tracks(&remote.home_picks, &local.home_picks, true, false);
        local.home_featured = pick_cols(&remote.home_featured, &local.home_featured);
    } else {
        local.home_picks = pick_tracks(&local.home_picks, &remote.home_picks, false, true);
        local.home_featured = pick_cols(&local.home_featured, &remote.home_featured);
    }
    local.home_updated_at = local.home_updated_at.max(remote.home_updated_at);

    snapshot_library(local, merged_updated_at)
}

fn merge_playlist_tracks(target: &mut Vec<Track>, incoming: &[Track], sanitize_incoming: bool) {
    let mut seen: HashSet<String> = target.iter().map(|t| t.id.clone()).collect();
    for track in incoming {
        if target.len() >= MAX_CLOUD_PLAYLIST_TRACKS {
            break;
        }
        if track.id.trim().is_empty() || !seen.insert(track.id.clone()) {
            continue;
        }
        target.push(if sanitize_incoming {
            sanitize_track(track)
        } else {
            track.clone()
        });
    }
}

fn normalize_sessions<'a>(
    sessions: impl Iterator<Item = &'a Session>,
    sanitize: bool,
) -> Vec<Session> {
    let mut by_id: HashMap<String, Session> = HashMap::new();
    for session in sessions {
        let id = session.id.trim();
        if id.is_empty() {
            continue;
        }
        match by_id.get_mut(id) {
            Some(existing) => {
                existing.milliseconds = existing.milliseconds.max(session.milliseconds);
                if existing.timestamp == 0 && session.timestamp != 0 {
                    existing.timestamp = session.timestamp;
                }
                if existing.track.id.trim().is_empty() && !session.track.id.trim().is_empty() {
                    existing.track = if sanitize {
                        sanitize_track(&session.track)
                    } else {
                        session.track.clone()
                    };
                }
            }
            None => {
                let mut entry = session.clone();
                entry.id = id.to_owned();
                if sanitize {
                    entry.track = sanitize_track(&entry.track);
                }
                by_id.insert(id.to_owned(), entry);
            }
        }
    }
    let mut out: Vec<Session> = by_id.into_values().collect();
    out.sort_by(|a, b| a.timestamp.cmp(&b.timestamp).then_with(|| a.id.cmp(&b.id)));
    if out.len() > MAX_CLOUD_SESSIONS {
        let extra = out.len() - MAX_CLOUD_SESSIONS;
        out.drain(..extra);
    }
    out
}

pub fn merge_history(
    recent: &mut Vec<Track>,
    history: &mut History,
    local_updated_at: i64,
    remote: &CloudHistoryDoc,
) -> CloudHistoryDoc {
    let merged_updated_at = local_updated_at.max(remote.updated_at);

    let mut seen_recent = HashSet::new();
    let mut merged_recent = Vec::new();
    for track in recent.iter() {
        if merged_recent.len() >= MAX_CLOUD_RECENT {
            break;
        }
        if !track.id.trim().is_empty() && seen_recent.insert(track.id.clone()) {
            merged_recent.push(track.clone());
        }
    }
    for track in &remote.recent {
        if merged_recent.len() >= MAX_CLOUD_RECENT {
            break;
        }
        if !track.id.trim().is_empty() && seen_recent.insert(track.id.clone()) {
            merged_recent.push(sanitize_track(track));
        }
    }
    *recent = merged_recent;

    let merged_sessions = normalize_sessions(
        history.sessions().iter().chain(remote.sessions.iter()),
        false,
    );
    history.replace_sessions(merged_sessions);

    snapshot_history(recent, history, merged_updated_at)
}

pub fn merge_settings(
    local: &mut Settings,
    local_endless: &mut bool,
    local_updated_at: i64,
    remote: &CloudSettingsDoc,
) -> CloudSettingsDoc {
    let merged_updated_at = if remote.updated_at > local_updated_at {
        if !remote.theme.trim().is_empty() {
            local.theme = remote.theme.clone();
        }
        if !remote.eq_preset.trim().is_empty() {
            local.eq_preset = remote.eq_preset.clone();
        }
        local.eq_bands = remote.eq_bands;
        local.bass_boost = remote.bass_boost;
        local.reverb = remote.reverb;
        local.crossfade_sec = remote.crossfade_sec;
        local.normalize = remote.normalize;
        if !remote.visualizer_mode.trim().is_empty() {
            local.visualizer_mode = remote.visualizer_mode.clone();
        }
        local.anime_wallpaper = remote.anime_wallpaper.clone();
        local.speed = remote.speed;
        local.lyrics_translation = remote.lyrics_translation;
        local.search_history = remote.search_history.clone();
        local.taste_genres = remote.taste_genres.clone();
        local.taste_explore = remote.taste_explore;
        local.profile_avatar = crate::settings::sanitize_profile_avatar(
            &remote.profile_avatar,
            crate::settings::MAX_PROFILE_AVATAR_CHARS,
        );
        *local_endless = remote.endless;
        remote.updated_at
    } else {
        local_updated_at
    };
    local.clamp();
    snapshot_settings(local, *local_endless, merged_updated_at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::Lyrics;

    fn make_track(id: &str, title: &str) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: "Artist".into(),
            album: "Album".into(),
            duration: 180,
            thumbnail: String::new(),
            source: "ytm-direct".into(),
            path: None,
            lyrics: None,
        }
    }

    fn make_collection(id: &str, title: &str) -> SavedCollection {
        SavedCollection {
            id: id.into(),
            title: title.into(),
            subtitle: "Subtitle".into(),
            thumbnail: String::new(),
        }
    }

    #[test]
    fn merges_library_unions_likes_playlists_collections_and_caps_cleanly() {
        let mut local = OnDeviceLibrary::default();
        let t1 = make_track("t1", "Song 1");
        let mut t2 = make_track("t2", "Song 2");
        t2.path = Some("/data/user/0/local.mp3".into());
        t2.lyrics = Some(Lyrics::from_lrc("[00:01.00]hello", "hello".into(), "LRCLIB".into()));
        let t3 = make_track("t3", "Song 3");

        local.toggle_like(t1.clone());
        let pl_id = local.create_playlist("Night Vibes").unwrap().id.clone();
        local.add_to_playlist(&pl_id, t1.clone());
        local.toggle_saved_album(make_collection("alb_1", "Album 1"));
        local.toggle_saved_artist(make_collection("art_1", "Artist 1"));

        let mut huge_liked = vec![t1.clone(), t2.clone(), t3.clone()];
        // Include many remote tracks so serialized remote exceeds 350 KB.
        for idx in 0..1600 {
            let mut extra = make_track(
                &format!("remote_{idx:04}"),
                &format!("Long Remote Track Title Number {idx:04} with extra metadata"),
            );
            extra.thumbnail = format!(
                "https://lh3.googleusercontent.com/cover-art-example-long-url-segment-{idx:04}=w544-h544-l90-rj"
            );
            extra.artist = format!("Remote Artist {idx:04} & Collaborator");
            extra.album = format!("Remote Album Collection Vol. {idx:04}");
            huge_liked.push(extra);
        }
        let remote = CloudLibraryDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 200,
            liked: huge_liked,
            playlists: vec![
                LocalPlaylist {
                    id: "remote_pl_other_id".into(),
                    title: "  night vibes ".into(),
                    tracks: vec![t1.clone(), t3.clone()],
                },
                LocalPlaylist {
                    id: "remote_pl_2".into(),
                    title: "Chill".into(),
                    tracks: vec![t2.clone()],
                },
            ],
            saved_albums: vec![
                make_collection("alb_1", "Album 1"),
                make_collection("alb_2", "Album 2"),
            ],
            saved_artists: vec![make_collection("art_2", "Artist 2")],
            ..Default::default()
        };
        let remote_bytes = serde_json::to_vec(&remote).unwrap().len();
        assert!(
            remote_bytes > 350 * 1024,
            "expected remote fixture > 350 KB, got {remote_bytes}"
        );

        let merged = merge_library(&mut local, 100, &remote);
        assert_eq!(merged.updated_at, 200);
        assert_eq!(local.liked.len(), MAX_CLOUD_LIKED);
        assert_eq!(merged.liked.len(), MAX_CLOUD_LIKED);
        assert_eq!(local.liked[0].id, "t1");
        assert!(local.liked.iter().any(|t| t.id == "t2"));
        assert!(local.liked.iter().any(|t| t.id == "t3"));

        // Playlists merged by trimmed case-insensitive title ("Night Vibes" + "  night vibes ")
        assert_eq!(local.playlists.len(), 2);
        assert_eq!(local.playlists[0].id, pl_id);
        assert_eq!(
            local.playlists[0]
                .tracks
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            vec!["t1", "t3"]
        );
        assert_eq!(local.playlists[1].id, "remote_pl_2");
        assert!(local.playlists[1].tracks[0].lyrics.is_none());
        assert!(local.playlists[1].tracks[0].path.is_none());

        assert_eq!(local.saved_albums.len(), 2);
        assert_eq!(local.saved_artists.len(), 2);
        assert!(
            serde_json::to_vec(&merged).unwrap().len() <= MAX_FIRESTORE_PAYLOAD_BYTES
        );
    }

    #[test]
    fn merges_history_unions_recent_and_takes_max_session_duration_ascending() {
        let mut recent = vec![make_track("t2", "Track 2"), make_track("t1", "Track 1")];
        let mut history = History::default();
        history.record(Session {
            id: "sess_a".into(),
            track: make_track("t1", "Track 1"),
            timestamp: 1000,
            milliseconds: 12_000,
        });
        history.record(Session {
            id: "sess_c".into(),
            track: make_track("t2", "Track 2"),
            timestamp: 3000,
            milliseconds: 15_000,
        });

        let mut remote_sessions = vec![
            Session {
                id: "sess_b".into(),
                track: make_track("t3", "Track 3"),
                timestamp: 2000,
                milliseconds: 25_000,
            },
            Session {
                id: "sess_a".into(),
                track: make_track("t1", "Track 1"),
                timestamp: 1000,
                milliseconds: 45_000,
            },
        ];
        for i in 0..1300 {
            remote_sessions.push(Session {
                id: format!("bulk_{i:04}"),
                track: make_track("t_bulk", "Bulk"),
                timestamp: 100 + i as i64,
                milliseconds: 9_000,
            });
        }
        let remote = CloudHistoryDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 500,
            recent: vec![make_track("t1", "Track 1"), make_track("t3", "Track 3")],
            sessions: remote_sessions,
        };

        let merged = merge_history(&mut recent, &mut history, 400, &remote);
        assert_eq!(merged.updated_at, 500);
        assert_eq!(
            recent.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["t2", "t1", "t3"]
        );
        assert_eq!(history.sessions().len(), MAX_CLOUD_SESSIONS);
        assert_eq!(merged.sessions.len(), MAX_CLOUD_SESSIONS);
        // Sorted ascending by timestamp
        for pair in history.sessions().windows(2) {
            assert!(pair[0].timestamp <= pair[1].timestamp);
        }
        let sess_a = history.sessions().iter().find(|s| s.id == "sess_a").unwrap();
        assert_eq!(sess_a.milliseconds, 45_000);
        assert!(history.sessions().iter().any(|s| s.id == "sess_b"));
        assert!(history.sessions().iter().any(|s| s.id == "sess_c"));
    }

    #[test]
    fn merges_settings_lww_and_preserves_local_offline_and_desktop_url() {
        let mut local = Settings {
            theme: "obsidian".into(),
            offline: true,
            desktop_url: "http://192.168.1.42:8765/m/0123456789abcdef0123456789abcdef01234567".into(),
            speed: 100,
            ..Default::default()
        };
        let mut endless = true;

        let remote_newer = CloudSettingsDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 200,
            theme: "tokyo-night".into(),
            eq_preset: "bass".into(),
            eq_bands: [7, 6, 5, 2, 0, 0, 1, 1, 2, 99], // 99 should clamp to 12
            bass_boost: 150,                             // should clamp to 100
            reverb: 25,
            crossfade_sec: 4,
            normalize: true,
            visualizer_mode: "wave".into(),
            anime_wallpaper: "1b1EyjUuzWj2UeFUV2bWddKNByolfvGxe".into(),
            speed: 135,
            lyrics_translation: TranslationMode::Vi,
            search_history: vec!["YOASOBI".into(), "   ".into()],
            endless: false,
            taste_genres: vec!["INDIE".into(), "invalid".into(), "indie".into(), "lofi".into()],
            taste_explore: 140, // should clamp to 100
            profile_avatar: "data:image/jpeg;base64,/9j/4AAQ".into(),
        };

        let merged = merge_settings(&mut local, &mut endless, 100, &remote_newer);
        assert_eq!(merged.updated_at, 200);
        assert_eq!(local.theme, "tokyo-night");
        assert_eq!(local.eq_preset, "bass");
        assert_eq!(local.eq_bands[9], 12);
        assert_eq!(local.bass_boost, 100);
        assert_eq!(local.speed, 135);
        assert_eq!(local.lyrics_translation, TranslationMode::Vi);
        assert_eq!(local.search_history, vec!["YOASOBI"]);
        assert_eq!(local.taste_genres, vec!["indie", "lofi"]);
        assert_eq!(local.taste_explore, 100);
        assert_eq!(local.profile_avatar, "data:image/jpeg;base64,/9j/4AAQ");
        assert!(!endless);
        assert!(local.offline);
        assert_eq!(
            local.desktop_url,
            "http://192.168.1.42:8765/m/0123456789abcdef0123456789abcdef01234567"
        );

        // Older remote must not overwrite newer local settings.
        let remote_older = CloudSettingsDoc {
            updated_at: 150,
            theme: "sakura".into(),
            endless: true,
            ..Default::default()
        };
        let merged2 = merge_settings(&mut local, &mut endless, 300, &remote_older);
        assert_eq!(merged2.updated_at, 300);
        assert_eq!(local.theme, "tokyo-night");
        assert!(!endless);
        assert!(local.offline);
    }

    #[test]
    fn guest_merge_preserves_all_local_items_when_signing_in() {
        let mut guest_lib = OnDeviceLibrary::default();
        guest_lib.toggle_like(make_track("guest_song", "Guest Song"));
        let guest_pl = guest_lib.create_playlist("Guest Mix").unwrap().id.clone();
        guest_lib.add_to_playlist(&guest_pl, make_track("guest_song", "Guest Song"));

        let mut guest_recent = vec![make_track("guest_recent", "Guest Recent")];
        let mut guest_history = History::default();
        guest_history.record(Session {
            id: "guest_sess".into(),
            track: make_track("guest_song", "Guest Song"),
            timestamp: 100,
            milliseconds: 15_000,
        });

        let cloud_lib = CloudLibraryDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 900,
            liked: vec![make_track("cloud_song", "Cloud Song")],
            playlists: vec![LocalPlaylist {
                id: "cloud_pl".into(),
                title: "Cloud Mix".into(),
                tracks: vec![make_track("cloud_song", "Cloud Song")],
            }],
            saved_albums: vec![make_collection("cloud_alb", "Cloud Album")],
            saved_artists: vec![],
            ..Default::default()
        };
        let cloud_hist = CloudHistoryDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 900,
            recent: vec![make_track("cloud_recent", "Cloud Recent")],
            sessions: vec![Session {
                id: "cloud_sess".into(),
                track: make_track("cloud_song", "Cloud Song"),
                timestamp: 500,
                milliseconds: 20_000,
            }],
        };

        let merged_lib = merge_library(&mut guest_lib, 0, &cloud_lib);
        assert_eq!(merged_lib.liked.len(), 2);
        assert!(guest_lib.is_liked("guest_song"));
        assert!(guest_lib.is_liked("cloud_song"));
        assert_eq!(guest_lib.playlists.len(), 2);
        assert!(guest_lib.is_album_saved("cloud_alb"));

        let merged_hist = merge_history(&mut guest_recent, &mut guest_history, 0, &cloud_hist);
        assert_eq!(merged_hist.recent.len(), 2);
        assert_eq!(merged_hist.sessions.len(), 2);
        assert!(guest_history.sessions().iter().any(|s| s.id == "guest_sess"));
        assert!(guest_history.sessions().iter().any(|s| s.id == "cloud_sess"));
    }

    #[test]
    fn deserializes_both_camel_and_snake_case_and_respects_playlist_caps() {
        let camel = r#"{
            "schemaVersion": 1,
            "updatedAt": 42,
            "theme": "sakura",
            "eqPreset": "vocal",
            "eqBands": [1,2,3,4,5,5,4,3,2,1],
            "bassBoost": 15,
            "crossfadeSec": 5,
            "visualizerMode": "wave",
            "animeWallpaper": "wp1",
            "lyricsTranslation": "vi",
            "searchHistory": ["yoasobi"],
            "endless": false
        }"#;
        let parsed_camel: CloudSettingsDoc = serde_json::from_str(camel).unwrap();
        assert_eq!(parsed_camel.schema_version, 1);
        assert_eq!(parsed_camel.updated_at, 42);
        assert_eq!(parsed_camel.eq_preset, "vocal");
        assert_eq!(parsed_camel.lyrics_translation, TranslationMode::Vi);
        assert!(!parsed_camel.endless);

        let snake = r#"{
            "schema_version": 1,
            "updated_at": 42,
            "theme": "sakura",
            "eq_preset": "vocal",
            "eq_bands": [1,2,3,4,5,5,4,3,2,1],
            "bass_boost": 15,
            "crossfade_sec": 5,
            "visualizer_mode": "wave",
            "anime_wallpaper": "wp1",
            "lyrics_translation": "vi",
            "search_history": ["yoasobi"],
            "endless": false
        }"#;
        let parsed_snake: CloudSettingsDoc = serde_json::from_str(snake).unwrap();
        assert_eq!(parsed_snake, parsed_camel);
        assert!(parsed_camel.taste_genres.is_empty());
        assert_eq!(parsed_camel.taste_explore, 35);

        let with_taste_snake: CloudSettingsDoc = serde_json::from_str(
            r#"{"schema_version":1,"updated_at":50,"taste_genres":["vpop","rnb"],"taste_explore":60}"#,
        )
        .unwrap();
        assert_eq!(with_taste_snake.taste_genres, vec!["vpop", "rnb"]);
        assert_eq!(with_taste_snake.taste_explore, 60);

        let empty_doc: CloudLibraryDoc = serde_json::from_str("{}").unwrap();
        assert_eq!(empty_doc.schema_version, SCHEMA_VERSION);

        // Verify 100 playlists / 400 tracks cap in merge_library
        let mut local = OnDeviceLibrary::default();
        let remote = CloudLibraryDoc {
            schema_version: 1,
            updated_at: 10,
            playlists: (0..120)
                .map(|i| LocalPlaylist {
                    id: format!("pl_{i}"),
                    title: format!("Playlist {i}"),
                    tracks: (0..450)
                        .map(|j| make_track(&format!("trk_{i}_{j}"), "T"))
                        .collect(),
                })
                .collect(),
            ..Default::default()
        };
        let merged = merge_library(&mut local, 0, &remote);
        assert_eq!(local.playlists.len(), MAX_CLOUD_PLAYLISTS);
        assert!(local.playlists.iter().all(|p| p.tracks.len() <= MAX_CLOUD_PLAYLIST_TRACKS));
        assert!(merged.playlists.len() <= MAX_CLOUD_PLAYLISTS);
        assert!(
            serde_json::to_vec(&merged).unwrap().len() <= MAX_FIRESTORE_PAYLOAD_BYTES
        );
    }

    #[test]
    fn merges_home_feed_lww_and_preserves_non_empty_side() {
        // Empty mobile must never wipe PC's personalized home picks/featured.
        let mut mobile = OnDeviceLibrary::default();
        let pc_remote = CloudLibraryDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 1000,
            home_picks: vec![make_track("UyBrEfSNaik", "Neu Nhu Ta Chang Con")],
            home_featured: vec![make_collection("MPREb_60w4tGr3jy0", "Danh Doi")],
            home_updated_at: 900,
            ..Default::default()
        };
        let merged = merge_library(&mut mobile, 1200, &pc_remote);
        assert_eq!(mobile.home_picks.len(), 1);
        assert_eq!(mobile.home_picks[0].id, "UyBrEfSNaik");
        assert_eq!(mobile.home_featured.len(), 1);
        assert_eq!(mobile.home_featured[0].id, "MPREb_60w4tGr3jy0");
        assert_eq!(mobile.home_updated_at, 900);
        assert_eq!(merged.home_picks.len(), 1);

        // Newer empty remote must not wipe existing local home either.
        let empty_newer_remote = CloudLibraryDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 2000,
            home_updated_at: 1999,
            ..Default::default()
        };
        let merged2 = merge_library(&mut mobile, 1500, &empty_newer_remote);
        assert_eq!(mobile.home_picks.len(), 1);
        assert_eq!(mobile.home_featured.len(), 1);
        assert_eq!(merged2.home_picks.len(), 1);

        // Newer non-empty remote replaces older local home cleanly.
        let newer_remote = CloudLibraryDoc {
            schema_version: SCHEMA_VERSION,
            updated_at: 3000,
            home_picks: vec![make_track("nx6EPle_ZrE", "Glimpse of Us")],
            home_featured: vec![make_collection("RDCLAK5uy_jpop", "J-Pop Hits 2026")],
            home_updated_at: 2500,
            ..Default::default()
        };
        let _ = merge_library(&mut mobile, 1500, &newer_remote);
        assert_eq!(mobile.home_picks[0].id, "nx6EPle_ZrE");
        assert_eq!(mobile.home_featured[0].id, "RDCLAK5uy_jpop");
        assert_eq!(mobile.home_updated_at, 2500);

        // Legacy JSON without home fields deserializes cleanly.
        let legacy: CloudLibraryDoc =
            serde_json::from_str(r#"{"schemaVersion":1,"updatedAt":5,"liked":[],"playlists":[],"savedAlbums":[],"savedArtists":[]}"#).unwrap();
        assert!(legacy.home_picks.is_empty());
        assert!(legacy.home_featured.is_empty());
        assert_eq!(legacy.home_updated_at, 0);
    }
}
