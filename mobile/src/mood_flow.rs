//! Sora Mood Flow: personalized mood presets, taste profile scoring,
//! and anti-repeat / artist-diverse queue interleaving.

use crate::{
    library::SavedCollection,
    listening::History,
    queue::Track,
    settings::Settings,
};
use chrono::{DateTime, Local, Timelike};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const EARLY_SKIP_THRESHOLD_MS: u64 = 25_000;
pub const REPEAT_COOLDOWN_SECS: i64 = 2 * 60 * 60;
pub const DEFAULT_TARGET_SIZE: usize = 24;
pub const MIN_TARGET_SIZE: usize = 20;
pub const MAX_TARGET_SIZE: usize = 25;
pub const DISCOVERY_EXPLORE_THRESHOLD: u8 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GenreId {
    Vpop,
    Ballad,
    RapViet,
    Indie,
    JpopAnime,
    UsUk,
    Lofi,
    Rnb,
    Bolero,
}

pub const ALL_GENRES: &[GenreId] = &[
    GenreId::Vpop,
    GenreId::Ballad,
    GenreId::RapViet,
    GenreId::Indie,
    GenreId::JpopAnime,
    GenreId::UsUk,
    GenreId::Lofi,
    GenreId::Rnb,
    GenreId::Bolero,
];

impl GenreId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Vpop => "vpop",
            Self::Ballad => "ballad",
            Self::RapViet => "rap_viet",
            Self::Indie => "indie",
            Self::JpopAnime => "jpop_anime",
            Self::UsUk => "us_uk",
            Self::Lofi => "lofi",
            Self::Rnb => "rnb",
            Self::Bolero => "bolero",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Vpop => "V-Pop",
            Self::Ballad => "Ballad",
            Self::RapViet => "Rap Việt",
            Self::Indie => "Indie",
            Self::JpopAnime => "J-Pop / Anime",
            Self::UsUk => "US-UK",
            Self::Lofi => "Lo-fi",
            Self::Rnb => "R&B",
            Self::Bolero => "Bolero",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "vpop" => Some(Self::Vpop),
            "ballad" => Some(Self::Ballad),
            "rap_viet" => Some(Self::RapViet),
            "indie" => Some(Self::Indie),
            "jpop_anime" => Some(Self::JpopAnime),
            "us_uk" => Some(Self::UsUk),
            "lofi" => Some(Self::Lofi),
            "rnb" => Some(Self::Rnb),
            "bolero" => Some(Self::Bolero),
            _ => None,
        }
    }

    pub const fn discovery_keywords(self) -> &'static [&'static str] {
        match self {
            Self::Vpop => &["nhạc Việt mới", "V-Pop chill"],
            Self::Ballad => &["ballad Việt buồn", "acoustic ballad"],
            Self::RapViet => &["rap Việt chill", "underground Việt"],
            Self::Indie => &["indie Việt", "dream pop indie"],
            Self::JpopAnime => &["J-Pop hits", "anime OST"],
            Self::UsUk => &["US UK indie pop", "chill pop English"],
            Self::Lofi => &["lofi hip hop chill", "lofi study beats"],
            Self::Rnb => &["Vietnamese R&B", "chill R&B"],
            Self::Bolero => &["bolero trữ tình", "acoustic bolero"],
        }
    }

    const fn affinity_tokens(self) -> &'static [&'static str] {
        match self {
            Self::Vpop => &["vpop", "v-pop", "việt", "sơn tùng", "mono", "hieuthuhai", "wren", "tlinh"],
            Self::Ballad => &["ballad", "buồn", "tình", "acoustic", "piano", "lệ quyên", "bùi anh tuấn"],
            Self::RapViet => &["rap", "hip hop", "hip-hop", "đến", "đen", "mck", "obito", "low g", "b ray"],
            Self::Indie => &["indie", "ngọt", "cá hồi hoang", "vũ.", "vũ", "tv girl", "cig", "bedroom"],
            Self::JpopAnime => &["j-pop", "jpop", "anime", "ost", "yoasobi", "kenshi", "ado", "radwimps", "lisa"],
            Self::UsUk => &["english", "pop", "billie", "weeknd", "taylor", "joji", "lana", "frank"],
            Self::Lofi => &["lofi", "lo-fi", "chillhop", "beats", "study", "rain", "instrumental"],
            Self::Rnb => &["r&b", "rnb", "soul", "groov", "sza", "daniel caesar", "keshi"],
            Self::Bolero => &["bolero", "trữ tình", "nhạc vàng", "quê hương", "lệ quyên", "quang lê"],
        }
    }
}

pub fn sanitize_genre_ids(raw: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in raw {
        if let Some(id) = GenreId::parse(item) {
            let key = id.as_str();
            if seen.insert(key) {
                out.push(key.to_owned());
            }
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MoodId {
    NightDrive,
    DeepFocus,
    RainyChill,
    EnergyBoost,
    DeepSleep,
    DailyMix,
}

pub const ALL_MOODS: &[MoodId] = &[
    MoodId::NightDrive,
    MoodId::DeepFocus,
    MoodId::RainyChill,
    MoodId::EnergyBoost,
    MoodId::DeepSleep,
    MoodId::DailyMix,
];

impl MoodId {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NightDrive => "night_drive",
            Self::DeepFocus => "deep_focus",
            Self::RainyChill => "rainy_chill",
            Self::EnergyBoost => "energy_boost",
            Self::DeepSleep => "deep_sleep",
            Self::DailyMix => "daily_mix",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::NightDrive => "Chạy xe đêm",
            Self::DeepFocus => "Code tập trung",
            Self::RainyChill => "Mưa buồn nhẹ",
            Self::EnergyBoost => "Tăng năng lượng",
            Self::DeepSleep => "Ngủ sâu",
            Self::DailyMix => "Gu của bạn",
        }
    }

    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::NightDrive => "Synth, R&B & city pop êm đường đêm",
            Self::DeepFocus => "Lo-fi, instrumental & nhịp đều dễ tập trung",
            Self::RainyChill => "Indie & ballad nhẹ cho ngày mưa",
            Self::EnergyBoost => "Pop, rap & nhịp nhanh tiếp năng lượng",
            Self::DeepSleep => "Âm sắc dịu, tự hẹn giờ tắt sau 30 phút",
            Self::DailyMix => "Pha trộn bài quen và gợi ý hợp gu bạn",
        }
    }

    pub const fn auto_sleep_minutes(self) -> Option<u32> {
        match self {
            Self::DeepSleep => Some(30),
            _ => None,
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "night_drive" => Some(Self::NightDrive),
            "deep_focus" => Some(Self::DeepFocus),
            "rainy_chill" => Some(Self::RainyChill),
            "energy_boost" => Some(Self::EnergyBoost),
            "deep_sleep" => Some(Self::DeepSleep),
            "daily_mix" => Some(Self::DailyMix),
            _ => None,
        }
    }

    pub const fn discovery_queries(self) -> &'static [&'static str] {
        match self {
            Self::NightDrive => &["night drive synthwave chill", "city pop late night"],
            Self::DeepFocus => &["lofi coding focus beats", "ambient instrumental study"],
            Self::RainyChill => &["nhạc mưa buồn indie chill", "rainy day acoustic ballad"],
            Self::EnergyBoost => &["workout hype pop rap", "upbeat electronic hits"],
            Self::DeepSleep => &["ambient sleep piano rain", "deep sleep calm music"],
            Self::DailyMix => &["nhạc Việt chill mới", "indie pop mix"],
        }
    }

    const fn match_tokens(self) -> &'static [&'static str] {
        match self {
            Self::NightDrive => &["night", "đêm", "drive", "xe", "city", "synth", "midnight", "neon"],
            Self::DeepFocus => &["lofi", "lo-fi", "focus", "study", "piano", "instrumental", "code", "ambient"],
            Self::RainyChill => &["rain", "mưa", "buồn", "chill", "ballad", "indie", "acoustic", "chiều"],
            Self::EnergyBoost => &["remix", "boost", "run", "hype", "rap", "party", "dance", "fire", "nhảy"],
            Self::DeepSleep => &["sleep", "ngủ", "calm", "soft", "piano", "ambient", "lullaby", "mơ", "êm"],
            Self::DailyMix => &[],
        }
    }

    fn matches_hour(self, hour: u32) -> bool {
        match self {
            Self::NightDrive => matches!(hour, 20..=23 | 0..=3),
            Self::DeepFocus => matches!(hour, 8..=11 | 13..=17),
            Self::RainyChill => matches!(hour, 15..=22),
            Self::EnergyBoost => matches!(hour, 6..=11 | 16..=19),
            Self::DeepSleep => matches!(hour, 22..=23 | 0..=5),
            Self::DailyMix => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoodPreset {
    pub id: MoodId,
    pub label: &'static str,
    pub subtitle: &'static str,
    pub auto_sleep_minutes: Option<u32>,
}

pub fn presets() -> Vec<MoodPreset> {
    ALL_MOODS
        .iter()
        .copied()
        .map(|id| MoodPreset {
            id,
            label: id.label(),
            subtitle: id.subtitle(),
            auto_sleep_minutes: id.auto_sleep_minutes(),
        })
        .collect()
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TasteProfile {
    pub selected_genres: Vec<String>,
    pub explore_ratio: u8,
}

impl Default for TasteProfile {
    fn default() -> Self {
        Self {
            selected_genres: Vec::new(),
            explore_ratio: 35,
        }
    }
}

impl TasteProfile {
    pub fn from_settings(settings: &Settings) -> Self {
        Self {
            selected_genres: sanitize_genre_ids(&settings.taste_genres),
            explore_ratio: settings.taste_explore.min(100),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MoodPlan {
    pub mood: MoodId,
    pub seeds: Vec<Track>,
    pub discovery_queries: Vec<String>,
    pub familiar_ranked: Vec<Track>,
    pub target_size: usize,
    pub auto_sleep_minutes: Option<u32>,
}

#[derive(Default)]
struct TrackStats {
    play_count: u32,
    early_skip_count: u32,
    last_played_ts: i64,
    hour_matches: u32,
}

fn primary_artist_key(artist: &str) -> String {
    let trimmed = artist.trim().trim_end_matches("- Topic").trim();
    trimmed
        .split([',', '&', '×'])
        .next()
        .unwrap_or(trimmed)
        .split("feat.")
        .next()
        .unwrap_or(trimmed)
        .split("ft.")
        .next()
        .unwrap_or(trimmed)
        .trim()
        .to_lowercase()
}

fn hour_distance(a: u32, b: u32) -> u32 {
    let diff = a.abs_diff(b);
    diff.min(24 - diff)
}

pub fn build_mood_plan(
    mood: MoodId,
    profile: &TasteProfile,
    history: &History,
    liked: &[Track],
    recent: &[Track],
    saved_artists: &[SavedCollection],
    now: DateTime<Local>,
    target_size: usize,
) -> MoodPlan {
    let target_size = target_size.clamp(MIN_TARGET_SIZE, MAX_TARGET_SIZE);
    let now_ts = now.timestamp();
    let now_hour = now.hour();

    let liked_ids: HashSet<&str> = liked
        .iter()
        .filter(|t| !t.id.trim().is_empty())
        .map(|t| t.id.as_str())
        .collect();
    let recent_ids: HashSet<&str> = recent
        .iter()
        .filter(|t| !t.id.trim().is_empty())
        .map(|t| t.id.as_str())
        .collect();
    let saved_artist_names: HashSet<String> = saved_artists
        .iter()
        .map(|a| primary_artist_key(&a.title))
        .filter(|s| !s.is_empty())
        .collect();

    let mut catalog: HashMap<String, Track> = HashMap::new();
    for track in liked.iter().chain(recent.iter()) {
        if !track.id.trim().is_empty() {
            catalog
                .entry(track.id.clone())
                .or_insert_with(|| track.clone());
        }
    }

    let mut stats: HashMap<String, TrackStats> = HashMap::new();
    for session in history.sessions() {
        let id = session.track.id.trim();
        if id.is_empty() {
            continue;
        }
        catalog
            .entry(id.to_owned())
            .or_insert_with(|| session.track.clone());
        let entry = stats.entry(id.to_owned()).or_default();
        if session.milliseconds < EARLY_SKIP_THRESHOLD_MS {
            entry.early_skip_count = entry.early_skip_count.saturating_add(1);
        } else {
            entry.play_count = entry.play_count.saturating_add(1);
        }
        if session.timestamp > entry.last_played_ts {
            entry.last_played_ts = session.timestamp;
        }
        if let Some(dt) = DateTime::from_timestamp(session.timestamp, 0) {
            let local_hour = dt.with_timezone(&Local).hour();
            if hour_distance(local_hour, now_hour) <= 2 {
                entry.hour_matches = entry.hour_matches.saturating_add(1);
            }
        }
    }

    let selected_genres: Vec<GenreId> = sanitize_genre_ids(&profile.selected_genres)
        .into_iter()
        .filter_map(|id| GenreId::parse(&id))
        .collect();
    let mood_tokens = mood.match_tokens();
    let mood_hour_bonus = if mood.matches_hour(now_hour) { 8 } else { 0 };

    let mut scored: Vec<(i64, Track)> = catalog
        .into_iter()
        .map(|(id, track)| {
            let mut score = 0i64;
            if liked_ids.contains(id.as_str()) {
                score += 20;
            }
            if recent_ids.contains(id.as_str()) {
                score += 8;
            }
            let artist_key = primary_artist_key(&track.artist);
            if !artist_key.is_empty() && saved_artist_names.contains(&artist_key) {
                score += 15;
            }

            if let Some(st) = stats.get(&id) {
                score += i64::from(st.play_count.min(10)) * 6;
                score -= i64::from(st.early_skip_count.min(4)) * 18;
                if st.hour_matches > 0 {
                    score += 10;
                }
                let age = now_ts - st.last_played_ts;
                if (0..REPEAT_COOLDOWN_SECS).contains(&age) {
                    score -= 45;
                }
            }

            score += mood_hour_bonus;
            let haystack = format!("{} {} {}", track.title, track.artist, track.album).to_lowercase();
            let mood_hits = mood_tokens
                .iter()
                .filter(|tok| haystack.contains(**tok))
                .count() as i64;
            score += mood_hits.min(2) * 16;

            let mut genre_hits = 0i64;
            for genre in &selected_genres {
                if genre
                    .affinity_tokens()
                    .iter()
                    .any(|tok| haystack.contains(*tok))
                {
                    genre_hits += 1;
                }
            }
            score += genre_hits.min(2) * 14;

            (score, track)
        })
        .collect();

    scored.sort_by(|(sa, ta), (sb, tb)| sb.cmp(sa).then_with(|| ta.id.cmp(&tb.id)));
    let familiar_ranked: Vec<Track> = scored.into_iter().map(|(_, track)| track).collect();

    // Pick up to 3 seeds favoring distinct primary artists for diverse Radio expansion.
    let mut seeds = Vec::new();
    let mut used_artists = HashSet::new();
    for track in &familiar_ranked {
        if seeds.len() >= 3 {
            break;
        }
        let artist_key = primary_artist_key(&track.artist);
        if artist_key.is_empty() || used_artists.insert(artist_key) {
            seeds.push(track.clone());
        }
    }
    if seeds.len() < 2 {
        for track in &familiar_ranked {
            if seeds.len() >= 3 {
                break;
            }
            if !seeds.iter().any(|s| s.id == track.id) {
                seeds.push(track.clone());
            }
        }
    }

    let mut discovery_queries = Vec::new();
    if profile.explore_ratio > DISCOVERY_EXPLORE_THRESHOLD {
        let mut seen_q = HashSet::new();
        for q in mood.discovery_queries() {
            let owned = (*q).to_owned();
            if seen_q.insert(owned.to_lowercase()) {
                discovery_queries.push(owned);
            }
        }
        for genre in &selected_genres {
            if discovery_queries.len() >= 4 {
                break;
            }
            if let Some(q) = genre.discovery_keywords().first() {
                let owned = (*q).to_owned();
                if seen_q.insert(owned.to_lowercase()) {
                    discovery_queries.push(owned);
                }
            }
        }
        discovery_queries.truncate(4);
    }

    MoodPlan {
        mood,
        seeds,
        discovery_queries,
        familiar_ranked,
        target_size,
        auto_sleep_minutes: mood.auto_sleep_minutes(),
    }
}

fn pop_next_track(
    pool: &mut Vec<Track>,
    last_artist: Option<&str>,
    require_diff_artist: bool,
) -> Option<Track> {
    if pool.is_empty() {
        return None;
    }
    if require_diff_artist
        && let Some(prev) = last_artist
        && !prev.is_empty()
    {
        if let Some(idx) = pool
            .iter()
            .position(|track| primary_artist_key(&track.artist) != prev)
        {
            return Some(pool.remove(idx));
        }
        return None;
    }
    Some(pool.remove(0))
}

pub fn interleave_mood_queue(
    familiar: &[Track],
    radio_tracks: &[Track],
    discovery_tracks: &[Track],
    explore_ratio: u8,
    target_size: usize,
) -> Vec<Track> {
    let cap = target_size.clamp(1, MAX_TARGET_SIZE);
    let ratio = f64::from(explore_ratio.min(100)) / 100.0;

    let mut seen = HashSet::new();
    let mut familiar_pool = Vec::new();
    for track in familiar {
        if !track.id.trim().is_empty() && seen.insert(track.id.clone()) {
            familiar_pool.push(track.clone());
        }
    }

    let mut radio_unique = Vec::new();
    for track in radio_tracks {
        if !track.id.trim().is_empty() && seen.insert(track.id.clone()) {
            radio_unique.push(track.clone());
        }
    }
    let mut discovery_unique = Vec::new();
    for track in discovery_tracks {
        if !track.id.trim().is_empty() && seen.insert(track.id.clone()) {
            discovery_unique.push(track.clone());
        }
    }

    // Alternate radio & discovery into the explore pool so both sources surface cleanly.
    let mut explore_pool = Vec::with_capacity(radio_unique.len() + discovery_unique.len());
    let mut ri = radio_unique.into_iter();
    let mut di = discovery_unique.into_iter();
    loop {
        match (ri.next(), di.next()) {
            (Some(r), Some(d)) => {
                explore_pool.push(r);
                explore_pool.push(d);
            }
            (Some(r), None) => explore_pool.push(r),
            (None, Some(d)) => explore_pool.push(d),
            (None, None) => break,
        }
    }

    let mut out: Vec<Track> = Vec::with_capacity(cap);
    let mut explore_picked = 0usize;

    while out.len() < cap && (!familiar_pool.is_empty() || !explore_pool.is_empty()) {
        let last_artist = out.last().map(|t| primary_artist_key(&t.artist));
        let want_explore = if explore_pool.is_empty() {
            false
        } else if familiar_pool.is_empty() {
            true
        } else if explore_ratio == 0 {
            false
        } else if explore_ratio >= 100 {
            true
        } else {
            let target_explore = ((out.len() + 1) as f64) * ratio;
            (explore_picked as f64) + 0.5 < target_explore
        };

        let (chosen, from_explore) = if want_explore {
            if let Some(t) = pop_next_track(&mut explore_pool, last_artist.as_deref(), true) {
                (t, true)
            } else if let Some(t) = pop_next_track(&mut familiar_pool, last_artist.as_deref(), true)
            {
                (t, false)
            } else if let Some(t) = pop_next_track(&mut explore_pool, None, false) {
                (t, true)
            } else {
                (pop_next_track(&mut familiar_pool, None, false).unwrap(), false)
            }
        } else if let Some(t) = pop_next_track(&mut familiar_pool, last_artist.as_deref(), true) {
            (t, false)
        } else if let Some(t) = pop_next_track(&mut explore_pool, last_artist.as_deref(), true) {
            (t, true)
        } else if let Some(t) = pop_next_track(&mut familiar_pool, None, false) {
            (t, false)
        } else {
            (pop_next_track(&mut explore_pool, None, false).unwrap(), true)
        };

        if from_explore {
            explore_picked += 1;
        }
        out.push(chosen);
    }

    out
}

const RADIO_MIN_DURATION_SEC: u32 = 75;
const RADIO_MAX_DURATION_SEC: u32 = 600;

const RADIO_JUNK_TERMS: &[&str] = &[
    "karaoke",
    "instrumental",
    "nonstop",
    "lien khuc",
    "tuyen tap",
    "1 hour",
    "2 hour",
    "10 hour",
    "1 gio",
    "2 gio",
    "podcast",
    "reaction",
    "interview",
    "phong van",
    "teaser",
    "trailer",
    "behind the scenes",
    "making of",
    "audiobook",
    "full album",
    "beat chuan",
    "beat goc",
    "beat hat",
    "shorts",
];

const RADIO_ALT_STYLE_TERMS: &[&str] = &[
    "speed up",
    "sped up",
    "slowed",
    "reverb",
    "nightcore",
    "8d audio",
    "bass boosted",
    "chipmunk",
];

fn fold_ascii(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars().flat_map(|c| c.to_lowercase()) {
        let mapped = match ch {
            'à' | 'á' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ằ' | 'ắ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ầ' | 'ấ' | 'ẩ' | 'ẫ' | 'ậ' => 'a',
            'đ' => 'd',
            'è' | 'é' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ề' | 'ế' | 'ể' | 'ễ' | 'ệ' => 'e',
            'ì' | 'í' | 'ỉ' | 'ĩ' | 'ị' => 'i',
            'ò' | 'ó' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ồ' | 'ố' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ờ' | 'ớ' | 'ở' | 'ỡ' | 'ợ' => 'o',
            'ù' | 'ú' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ừ' | 'ứ' | 'ử' | 'ữ' | 'ự' => 'u',
            'ỳ' | 'ý' | 'ỷ' | 'ỹ' | 'ỵ' => 'y',
            other => other,
        };
        out.push(mapped);
    }
    out
}

pub fn normalize_radio_title_key(title: &str) -> String {
    let base = title.split(['|', '｜']).next().unwrap_or(title);
    let mut out = String::with_capacity(base.len());
    let mut depth = 0u32;
    for ch in base.chars() {
        match ch {
            '(' | '[' | '【' => {
                depth = depth.saturating_add(1);
                out.push(' ');
            }
            ')' | ']' | '】' => {
                depth = depth.saturating_sub(1);
                out.push(' ');
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let folded = fold_ascii(&out);
    folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|tok| {
            !tok.is_empty()
                && !matches!(
                    *tok,
                    "official" | "mv" | "music" | "video" | "lyrics" | "lyric" | "audio" | "hd" | "4k" | "hq" | "vietsub" | "engsub"
                )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn is_junk_radio_track(track: &Track, seed_title: &str, seed_duration: u32) -> bool {
    let trimmed = track.title.trim();
    if trimmed.is_empty() {
        return true;
    }
    let ft = fold_ascii(trimmed);
    let fs = fold_ascii(seed_title);
    if RADIO_JUNK_TERMS.iter().any(|t| ft.contains(t) && !fs.contains(t)) {
        return true;
    }
    if RADIO_ALT_STYLE_TERMS.iter().any(|t| ft.contains(t) && !fs.contains(t)) {
        return true;
    }
    if track.duration > 0 {
        if track.duration < RADIO_MIN_DURATION_SEC {
            return true;
        }
        let max_dur = if seed_duration > 540 {
            RADIO_MAX_DURATION_SEC.max(seed_duration.saturating_mul(14) / 10)
        } else {
            RADIO_MAX_DURATION_SEC
        };
        if track.duration > max_dur {
            return true;
        }
    }
    false
}

/// Filters junk/extreme-duration tracks, removes duplicate normalized titles,
/// caps tracks per artist, avoids known-bad IDs, and deprioritizes early-skipped tracks.
pub fn filter_and_rank_radio(
    candidates: Vec<Track>,
    seed_id: &str,
    seed_title: &str,
    seed_artist: &str,
    seed_duration: u32,
    excluded_ids: &HashSet<String>,
    early_skipped_ids: &HashSet<String>,
    bad_ids: &HashSet<String>,
    max_per_artist: usize,
    limit: usize,
) -> Vec<Track> {
    let seed_key = normalize_radio_title_key(seed_title);
    let seed_art_key = primary_artist_key(seed_artist);
    let mut seen_ids: HashSet<String> = excluded_ids.clone();
    seen_ids.insert(seed_id.to_owned());
    for bid in bad_ids {
        seen_ids.insert(bid.clone());
    }
    let mut seen_titles: HashSet<String> = HashSet::new();
    if !seed_key.is_empty() {
        seen_titles.insert(seed_key.clone());
    }
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    let mut preferred: Vec<Track> = Vec::new();
    let mut deprioritized: Vec<Track> = Vec::new();

    for tr in candidates {
        let tid = tr.id.trim();
        if tid.is_empty() || seen_ids.contains(tid) {
            continue;
        }
        if is_junk_radio_track(&tr, seed_title, seed_duration) {
            continue;
        }
        let tk = normalize_radio_title_key(&tr.title);
        if !tk.is_empty() && seen_titles.contains(&tk) {
            continue;
        }
        let ak = primary_artist_key(&tr.artist);
        let cap = if !seed_art_key.is_empty() && ak == seed_art_key {
            max_per_artist.max(3)
        } else {
            max_per_artist
        };
        if !ak.is_empty() && ak != "unknown" && cap > 0 {
            let cnt = artist_counts.get(&ak).copied().unwrap_or(0);
            if cnt >= cap {
                continue;
            }
            artist_counts.insert(ak, cnt + 1);
        }
        seen_ids.insert(tid.to_owned());
        if !tk.is_empty() {
            seen_titles.insert(tk);
        }
        if early_skipped_ids.contains(tid) {
            deprioritized.push(tr);
        } else {
            preferred.push(tr);
        }
    }

    preferred.truncate(limit);
    if preferred.len() < limit {
        let need = limit - preferred.len();
        preferred.extend(deprioritized.into_iter().take(need));
    }
    preferred
}

pub fn select_jam_radio_tracks(
    seed_track: Option<&Track>,
    taste: &TasteProfile,
    history: &History,
    radio_tracks: &[Track],
    search_tracks: &[Track],
    liked_tracks: &[Track],
    recent_tracks: &[Track],
    catalog_tracks: &[Track],
    excluded_ids: &HashSet<String>,
    count: usize,
) -> Vec<Track> {
    let clamped_count = count.clamp(5, 10);
    let explore_frac = f64::from(taste.explore_ratio.min(100)) / 100.0;
    let seed_artist = seed_track
        .map(|t| primary_artist_key(&t.artist))
        .filter(|a| !a.is_empty() && a != "unknown");

    let mut excluded = excluded_ids.clone();
    if let Some(st) = seed_track {
        if !st.id.trim().is_empty() {
            excluded.insert(st.id.clone());
        }
    }

    let liked_ids: HashSet<&str> = liked_tracks.iter().map(|t| t.id.as_str()).collect();
    let mut artist_affinity: HashMap<String, f64> = HashMap::new();
    let mut early_skipped_ids: HashSet<String> = HashSet::new();
    for sess in history.sessions() {
        let sec = sess.milliseconds as f64 / 1000.0;
        let pa = primary_artist_key(&sess.track.artist);
        if sec >= 45.0 {
            if !pa.is_empty() && pa != "unknown" {
                *artist_affinity.entry(pa).or_insert(0.0) += if sec >= 120.0 { 1.2 } else { 0.6 };
            }
        } else if sec > 0.0 && sess.milliseconds < EARLY_SKIP_THRESHOLD_MS {
            early_skipped_ids.insert(sess.track.id.clone());
        }
    }

    let genre_kw_sets: Vec<&'static [&'static str]> = taste
        .selected_genres
        .iter()
        .filter_map(|gid| GenreId::parse(gid))
        .map(|g| g.affinity_tokens())
        .collect();

    let mut pool: HashMap<String, (Track, u8, usize)> = HashMap::new();
    let seed_title_ref = seed_track.map(|t| t.title.as_str()).unwrap_or("");
    let seed_dur_ref = seed_track.map(|t| t.duration).unwrap_or(0);
    let mut seen_title_keys: HashSet<String> = HashSet::new();
    if !seed_title_ref.is_empty() {
        let sk = normalize_radio_title_key(seed_title_ref);
        if !sk.is_empty() {
            seen_title_keys.insert(sk);
        }
    }
    let mut insert_group = |items: &[Track], src_kind: u8| {
        for (idx, tr) in items.iter().enumerate() {
            let tid = tr.id.trim();
            if tid.is_empty()
                || tid.starts_with("local::")
                || tr.source == "local"
                || excluded.contains(tid)
                || is_junk_radio_track(tr, seed_title_ref, seed_dur_ref)
            {
                continue;
            }
            let tk = normalize_radio_title_key(&tr.title);
            if !tk.is_empty() && !pool.contains_key(tid) && !seen_title_keys.insert(tk) {
                continue;
            }
            pool.entry(tid.to_owned())
                .or_insert_with(|| (tr.clone(), src_kind, idx));
        }
    };
    insert_group(radio_tracks, 0);
    insert_group(search_tracks, 1);
    insert_group(liked_tracks, 2);
    insert_group(recent_tracks, 2);
    insert_group(catalog_tracks, 2);

    let mut scored: Vec<(f64, usize, Track)> = Vec::with_capacity(pool.len());
    for (order_idx, (tid, (tr, src_kind, src_idx))) in pool.into_iter().enumerate() {
        let pa = primary_artist_key(&tr.artist);
        let hay = format!("{} {} {}", tr.title, tr.artist, tr.album).to_lowercase();
        let mut score = match src_kind {
            0 => 4.2 + 2.2 * explore_frac - (src_idx as f64 * 0.08).min(1.5),
            1 => 3.0 + 2.0 * explore_frac - (src_idx as f64 * 0.08).min(1.2),
            _ => 3.8 * (1.0 - 0.65 * explore_frac),
        };
        let genre_hits = genre_kw_sets
            .iter()
            .filter(|kws| kws.iter().any(|kw| hay.contains(kw)))
            .count();
        if genre_hits > 0 {
            score += ((genre_hits as f64) * 3.2).min(6.0);
        }
        if let Some(&aff) = artist_affinity.get(&pa) {
            if aff > 0.0 {
                score += (aff * 0.9).min(4.5);
            }
        }
        if liked_ids.contains(tid.as_str()) {
            score += 1.6 * (1.0 - 0.4 * explore_frac);
        }
        if let Some(ref sa) = seed_artist {
            if &pa == sa {
                score += 1.0;
            }
        }
        if early_skipped_ids.contains(&tid) {
            score -= 4.5;
        }
        scored.push((score, order_idx, tr));
    }

    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });

    let mut selected = Vec::with_capacity(clamped_count);
    let mut overflow = Vec::new();
    let mut artist_counts: HashMap<String, usize> = HashMap::new();
    for (_, _, tr) in scored {
        let pa = primary_artist_key(&tr.artist);
        let cnt = artist_counts.get(&pa).copied().unwrap_or(0);
        if !pa.is_empty() && pa != "unknown" && cnt >= 2 {
            overflow.push(tr);
            continue;
        }
        *artist_counts.entry(pa).or_insert(0) += 1;
        selected.push(tr);
        if selected.len() >= clamped_count {
            break;
        }
    }
    if selected.len() < clamped_count {
        for tr in overflow {
            selected.push(tr);
            if selected.len() >= clamped_count {
                break;
            }
        }
    }
    selected
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listening::Session;
    use chrono::TimeDelta;

    fn make_track(id: &str, title: &str, artist: &str) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: String::new(),
            duration: 200,
            thumbnail: String::new(),
            source: "ytm-direct".into(),
            path: None,
            lyrics: None,
        }
    }

    #[test]
    fn filters_junk_radio_tracks_dedups_titles_and_deprioritizes_skips() {
        let seed = make_track("seed", "Lạc Trôi", "Sơn Tùng M-TP");
        let mut cands = vec![
            make_track("dup", "Lạc Trôi (Official MV)", "Sơn Tùng M-TP"),
            make_track("karaoke", "Em Của Ngày Hôm Qua Karaoke", "Various"),
            make_track("speed", "Bài Hát (Speed Up)", "Artist X"),
            make_track("short", "Teaser Clip", "Artist Y"),
            make_track("bad", "Broken Stream", "Artist B"),
            make_track("skip", "Skipped Early", "Artist S"),
            make_track("a1", "Từng Quen", "Wren Evans"),
            make_track("a1_dup", "Từng Quen (Lyrics Video)", "Wren Evans"),
            make_track("a2", "Cứ Chill Thôi", "Chillies"),
        ];
        cands[3].duration = 25;
        let excl = HashSet::new();
        let skipped = HashSet::from(["skip".to_owned()]);
        let bad = HashSet::from(["bad".to_owned()]);
        let out = filter_and_rank_radio(
            cands,
            &seed.id,
            &seed.title,
            &seed.artist,
            seed.duration,
            &excl,
            &skipped,
            &bad,
            2,
            5,
        );
        let ids: Vec<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["a1", "a2", "skip"]);
    }

    #[test]
    fn covers_all_six_moods_and_deep_sleep_auto_timer() {
        let all = presets();
        assert_eq!(all.len(), 6);
        assert_eq!(MoodId::NightDrive.label(), "Chạy xe đêm");
        assert_eq!(MoodId::DeepFocus.label(), "Code tập trung");
        assert_eq!(MoodId::RainyChill.label(), "Mưa buồn nhẹ");
        assert_eq!(MoodId::EnergyBoost.label(), "Tăng năng lượng");
        assert_eq!(MoodId::DeepSleep.label(), "Ngủ sâu");
        assert_eq!(MoodId::DeepSleep.auto_sleep_minutes(), Some(30));
        assert_eq!(MoodId::DailyMix.label(), "Gu của bạn");
        assert_eq!(MoodId::NightDrive.auto_sleep_minutes(), None);

        assert_eq!(ALL_GENRES.len(), 9);
        assert_eq!(
            sanitize_genre_ids(&[
                "VPOP".into(),
                "unknown".into(),
                "vpop".into(),
                "jpop_anime".into(),
                "bolero".into()
            ]),
            vec!["vpop", "jpop_anime", "bolero"]
        );
    }

    #[test]
    fn penalizes_early_skips_and_applies_two_hour_cooldown() {
        let now = Local::now();
        let mut history = History::default();
        let loved = make_track("loved_lofi", "Lofi Focus Piano", "Calm Artist");
        let skipped = make_track("skip_me", "Lofi Focus Beat", "Skip Artist");
        let recent_play = make_track("cooldown", "Lofi Focus Rain", "Recent Artist");

        // Record loved plays (> 25s) older than 2h cooldown.
        for i in 0..3 {
            history.record(Session {
                id: format!("l_{i}"),
                track: loved.clone(),
                timestamp: (now - TimeDelta::hours(5 + i)).timestamp(),
                milliseconds: 120_000,
            });
        }
        // Record early skips (8..25s, above MIN_LISTENED_MS=8s).
        for i in 0..3 {
            history.record(Session {
                id: format!("s_{i}"),
                track: skipped.clone(),
                timestamp: (now - TimeDelta::hours(6 + i)).timestamp(),
                milliseconds: 12_000,
            });
        }
        // Played 20 minutes ago -> triggers 2h repeat cooldown.
        history.record(Session {
            id: "c_0".into(),
            track: recent_play.clone(),
            timestamp: (now - TimeDelta::minutes(20)).timestamp(),
            milliseconds: 150_000,
        });

        let profile = TasteProfile {
            selected_genres: vec!["lofi".into()],
            explore_ratio: 40,
        };
        let plan = build_mood_plan(
            MoodId::DeepFocus,
            &profile,
            &history,
            &[loved.clone(), skipped.clone(), recent_play.clone()],
            &[],
            &[],
            now,
            24,
        );
        assert_eq!(plan.familiar_ranked[0].id, "loved_lofi");
        assert!(plan.seeds.iter().any(|s| s.id == "loved_lofi"));
        assert!(!plan.discovery_queries.is_empty());

        // Low explore ratio suppresses discovery queries.
        let low_explore = TasteProfile {
            selected_genres: vec!["lofi".into()],
            explore_ratio: 15,
        };
        let low_plan = build_mood_plan(
            MoodId::DeepSleep,
            &low_explore,
            &history,
            &[loved],
            &[],
            &[],
            now,
            10, // clamped to >= 20
        );
        assert!(low_plan.discovery_queries.is_empty());
        assert_eq!(low_plan.auto_sleep_minutes, Some(30));
        assert_eq!(low_plan.target_size, 20);
    }

    #[test]
    fn interleaves_ratio_dedups_and_avoids_back_to_back_same_artist() {
        let familiar: Vec<Track> = (0..12)
            .map(|i| {
                let artist = if i < 2 { "Artist A" } else { &format!("Fam {i}") };
                make_track(&format!("f_{i}"), &format!("Fam Song {i}"), artist)
            })
            .collect();
        let radio: Vec<Track> = (0..8)
            .map(|i| make_track(&format!("r_{i}"), &format!("Radio {i}"), &format!("Rad {i}")))
            .collect();
        let mut discovery: Vec<Track> = (0..8)
            .map(|i| make_track(&format!("d_{i}"), &format!("Disc {i}"), &format!("DiscArt {i}")))
            .collect();
        // Duplicate track id should be dropped.
        discovery.push(make_track("f_0", "Dup", "Artist A"));

        let out = interleave_mood_queue(&familiar, &radio, &discovery, 40, 20);
        assert_eq!(out.len(), 20);

        let ids: HashSet<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids.len(), 20);

        let explore_count = out
            .iter()
            .filter(|t| t.id.starts_with("r_") || t.id.starts_with("d_"))
            .count();
        assert!(
            (6..=10).contains(&explore_count),
            "expected ~40% explore (8 of 20), got {explore_count}"
        );

        for pair in out.windows(2) {
            assert_ne!(
                primary_artist_key(&pair[0].artist),
                primary_artist_key(&pair[1].artist),
                "back-to-back same artist: {} vs {}",
                pair[0].artist,
                pair[1].artist
            );
        }
    }

    #[test]
    fn jam_radio_respects_caller_taste_count_clamp_and_excludes() {
        let mut history = History::default();
        for idx in 0..4 {
            history.record(Session {
                id: format!("h_{idx}"),
                track: make_track(&format!("hist_{idx}"), "Pref", "Ngot"),
                timestamp: 100 + idx,
                milliseconds: 150_000,
            });
        }
        history.record(Session {
            id: "skip_1".into(),
            track: make_track("skipped_id", "Bad", "Skip Artist"),
            timestamp: 200,
            milliseconds: 5_000,
        });
        let taste = TasteProfile {
            selected_genres: vec!["indie".into()],
            explore_ratio: 50,
        };
        let radio: Vec<Track> = (0..6)
            .map(|i| make_track(&format!("rad_{i}"), &format!("Indie Song {i}"), &format!("Art {i}")))
            .collect();
        let mut search = vec![
            make_track("ngot_hit", "Em Dạo Này", "Ngot"),
            make_track("skipped_id", "Bad", "Skip Artist"),
        ];
        search.push(Track {
            source: "local".into(),
            ..make_track("local::foo.mp3", "Local", "Local")
        });
        let liked = vec![make_track("like_1", "Lik", "Vu")];
        let seed = make_track("seed_0", "Seed", "Ngot");
        let mut excluded = HashSet::new();
        excluded.insert("rad_0".into());

        let picked = select_jam_radio_tracks(
            Some(&seed),
            &taste,
            &history,
            &radio,
            &search,
            &liked,
            &[],
            &[],
            &excluded,
            8,
        );
        assert!((5..=8).contains(&picked.len()), "got len {}", picked.len());
        assert!(picked.iter().all(|t| t.id != "seed_0" && t.id != "rad_0" && t.source != "local"));
        assert_eq!(picked[0].id, "ngot_hit");
    }
}
