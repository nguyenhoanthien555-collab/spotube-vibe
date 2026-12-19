//! Caller-taste radio builder for Sora Jam `+ Radio` on Mobile.
//! Pulls 5–10 tracks matching the CALLER's own tastes, listening history,
//! liked songs, and recent plays while excluding the active track & queue.

use crate::youtube::{self, SearchScope};
use sora_mobile_core::{
    listening::History,
    mood_flow::{GenreId, TasteProfile, select_jam_radio_tracks},
    queue::Track,
};
use std::collections::HashSet;

pub fn build_caller_radio_tracks(
    seed_track: Option<&Track>,
    taste: &TasteProfile,
    history: &History,
    liked: &[Track],
    recent: &[Track],
    excluded_ids: &HashSet<String>,
    count: usize,
) -> Vec<Track> {
    let target = count.clamp(5, 10);

    let mut radio_tracks: Vec<Track> = Vec::new();
    let radio_seed = seed_track
        .filter(|t| !t.id.trim().is_empty() && t.source != "local" && !t.id.starts_with("local::"))
        .or_else(|| recent.iter().find(|t| !t.id.trim().is_empty() && t.source != "local"))
        .or_else(|| liked.iter().find(|t| !t.id.trim().is_empty() && t.source != "local"));

    if let Some(seed) = radio_seed
        && let Ok(batch) = youtube::radio_next(&seed.id, 12)
    {
        radio_tracks.extend(batch);
    }

    let mut search_tracks: Vec<Track> = Vec::new();
    let mut queries: Vec<String> = Vec::new();
    for gid in taste.selected_genres.iter().take(2) {
        if let Some(genre) = GenreId::parse(gid)
            && let Some(kw) = genre.discovery_keywords().first()
        {
            queries.push((*kw).to_owned());
        }
    }
    if queries.is_empty() {
        if let Some(seed) = radio_seed
            && !seed.artist.trim().is_empty()
        {
            queries.push(format!("{} songs", seed.artist.trim()));
        } else {
            queries.push("nhạc Việt chill hay nhất".to_owned());
        }
    }
    let never_cancel = || false;
    for q in queries.iter().take(2) {
        if let Ok(found) = youtube::search(q, SearchScope::Music, &never_cancel, |_| {}) {
            search_tracks.extend(found.into_iter().take(10).map(|s| s.track));
        }
    }

    select_jam_radio_tracks(
        seed_track,
        taste,
        history,
        &radio_tracks,
        &search_tracks,
        liked,
        recent,
        &[],
        excluded_ids,
        target,
    )
}
