use crate::lyrics::TranslationMode;
use serde::{Deserialize, Serialize};
use std::{fs::File, io, path::Path};

pub const MAX_SEARCH_HISTORY: usize = 12;

fn default_theme() -> String {
    "obsidian".into()
}

fn default_volume() -> u8 {
    85
}

fn default_speed() -> u16 {
    100
}

fn default_eq_preset() -> String {
    "flat".into()
}

fn default_visualizer_mode() -> String {
    "off".into()
}

fn default_true() -> bool {
    true
}

pub(crate) fn default_taste_explore() -> u8 {
    35
}

pub fn preset_bands(preset: &str) -> Option<[i8; 10]> {
    match preset {
        "flat" => Some([0, 0, 0, 0, 0, 0, 0, 0, 0, 0]),
        "bass" => Some([7, 6, 5, 2, 0, 0, 1, 1, 2, 2]),
        "pop" => Some([-1, 2, 4, 4, 2, 0, -1, 2, 3, 3]),
        "vocal" => Some([-3, -2, 0, 3, 5, 5, 4, 2, 0, -1]),
        "acoustic" => Some([3, 2, 1, 1, 2, 2, 3, 3, 3, 2]),
        "lofi" => Some([3, 4, 3, 1, -1, -2, -4, -5, -7, -8]),
        _ => None,
    }
}

pub const MAX_PROFILE_AVATAR_CHARS: usize = 24_576;

pub fn validate_profile_avatar(raw: &str, max_chars: usize) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > max_chars {
        return Err(format!("Ảnh đại diện vượt quá giới hạn dung lượng ({max_chars} ký tự)."));
    }
    let payload = trimmed
        .strip_prefix("data:image/jpeg;base64,")
        .or_else(|| trimmed.strip_prefix("data:image/png;base64,"))
        .or_else(|| trimmed.strip_prefix("data:image/webp;base64,"))
        .ok_or_else(|| "Ảnh đại diện phải là data URI base64 định dạng JPEG, PNG hoặc WebP.".to_owned())?;
    if payload.is_empty()
        || !payload
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
    {
        return Err("Ảnh đại diện không đúng mã base64 hợp lệ.".to_owned());
    }
    Ok(trimmed.to_owned())
}

pub fn sanitize_profile_avatar(raw: &str, max_chars: usize) -> String {
    validate_profile_avatar(raw, max_chars).unwrap_or_default()
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_volume")]
    pub volume: u8,
    #[serde(default = "default_speed")]
    pub speed: u16,
    pub offline: bool,
    pub desktop_url: String,
    pub lyrics_translation: TranslationMode,
    #[serde(default = "default_eq_preset")]
    pub eq_preset: String,
    pub eq_bands: [i8; 10],
    pub bass_boost: u8,
    pub reverb: u8,
    pub crossfade_sec: u8,
    pub normalize: bool,
    #[serde(default = "default_visualizer_mode")]
    pub visualizer_mode: String,
    pub anime_wallpaper: String,
    #[serde(default = "default_true")]
    pub auto_check_updates: bool,
    pub search_history: Vec<String>,
    #[serde(default)]
    pub taste_genres: Vec<String>,
    #[serde(default = "default_taste_explore")]
    pub taste_explore: u8,
    #[serde(default)]
    pub profile_avatar: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            volume: default_volume(),
            speed: default_speed(),
            offline: false,
            desktop_url: String::new(),
            lyrics_translation: TranslationMode::Off,
            eq_preset: default_eq_preset(),
            eq_bands: [0; 10],
            bass_boost: 0,
            reverb: 0,
            crossfade_sec: 0,
            normalize: false,
            visualizer_mode: default_visualizer_mode(),
            anime_wallpaper: String::new(),
            auto_check_updates: true,
            search_history: Vec::new(),
            taste_genres: Vec::new(),
            taste_explore: default_taste_explore(),
            profile_avatar: String::new(),
        }
    }
}

impl Settings {
    pub fn clamp(&mut self) {
        self.volume = self.volume.min(100);
        self.speed = self.speed.clamp(50, 200);
        for band in &mut self.eq_bands {
            *band = (*band).clamp(-12, 12);
        }
        self.bass_boost = self.bass_boost.min(100);
        self.reverb = self.reverb.min(100);
        self.crossfade_sec = self.crossfade_sec.min(12);
        if self.eq_preset.trim().is_empty() {
            self.eq_preset = default_eq_preset();
        }
        if !matches!(self.visualizer_mode.as_str(), "bars" | "wave" | "off") {
            self.visualizer_mode = default_visualizer_mode();
        }
        self.search_history.retain(|item| !item.trim().is_empty());
        self.search_history.truncate(MAX_SEARCH_HISTORY);
        self.taste_explore = self.taste_explore.min(100);
        self.taste_genres = crate::mood_flow::sanitize_genre_ids(&self.taste_genres);
        self.profile_avatar = sanitize_profile_avatar(&self.profile_avatar, MAX_PROFILE_AVATAR_CHARS);
    }

    pub fn push_search_history(&mut self, query: &str) -> bool {
        let trimmed = query.trim();
        if trimmed.is_empty() || trimmed.len() > 160 {
            return false;
        }
        self.search_history
            .retain(|existing| !existing.eq_ignore_ascii_case(trimmed));
        self.search_history.insert(0, trimmed.to_owned());
        self.search_history.truncate(MAX_SEARCH_HISTORY);
        true
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut saved: Self = serde_json::from_reader(file)?;
        saved.clamp();
        Ok(saved)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let directory = path.parent().filter(|path| !path.as_os_str().is_empty());
        let mut file = tempfile::NamedTempFile::new_in(directory.unwrap_or(Path::new(".")))?;
        serde_json::to_writer(file.as_file_mut(), self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_preferences_and_defaults_for_an_existing_install() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        assert_eq!(Settings::read(&path).unwrap(), Settings::default());
        let settings = Settings {
            theme: "tokyo-night".into(),
            volume: 30,
            speed: 150,
            offline: true,
            desktop_url: "https://sora.example/".into(),
            lyrics_translation: TranslationMode::Vi,
            eq_preset: "bass".into(),
            eq_bands: [7, 6, 5, 2, 0, 0, 1, 1, 2, 2],
            bass_boost: 45,
            reverb: 30,
            crossfade_sec: 6,
            normalize: true,
            visualizer_mode: "wave".into(),
            anime_wallpaper: "sakura_sunset".into(),
            auto_check_updates: false,
            search_history: vec!["TV Girl".into()],
            taste_genres: vec!["indie".into(), "jpop_anime".into()],
            taste_explore: 55,
            profile_avatar: "data:image/jpeg;base64,/9j/4AAQ".into(),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::read(&path).unwrap(), settings);
        assert!(validate_profile_avatar("data:image/svg+xml;base64,PHN2Zz4=", MAX_PROFILE_AVATAR_CHARS).is_err());
        assert!(validate_profile_avatar("https://example.com/a.jpg", MAX_PROFILE_AVATAR_CHARS).is_err());
    }

    #[test]
    fn reads_legacy_settings_json_and_clamps_out_of_range_values() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        std::fs::write(
            &path,
            r#"{
                "theme": "liquid-glass",
                "volume": 250,
                "speed": 999,
                "offline": true,
                "eq_bands": [-99, 25, 0, 0, 0, 0, 0, 0, 0, 0],
                "bass_boost": 200,
                "reverb": 200,
                "crossfade_sec": 99,
                "visualizer_mode": "unknown"
            }"#,
        )
        .unwrap();
        let mut settings = Settings::read(&path).unwrap();
        assert_eq!(settings.theme, "liquid-glass");
        assert_eq!(settings.volume, 100);
        assert_eq!(settings.speed, 200);
        assert!(settings.offline);
        assert_eq!(settings.eq_preset, "flat");
        assert_eq!(settings.eq_bands[0], -12);
        assert_eq!(settings.eq_bands[1], 12);
        assert_eq!(settings.bass_boost, 100);
        assert_eq!(settings.reverb, 100);
        assert_eq!(settings.crossfade_sec, 12);
        assert_eq!(settings.visualizer_mode, "off");
        assert!(settings.auto_check_updates);
        assert!(settings.taste_genres.is_empty());
        assert_eq!(settings.taste_explore, 35);

        settings.taste_genres = vec!["VPOP".into(), "bad".into(), "vpop".into(), "lofi".into()];
        settings.taste_explore = 140;
        settings.clamp();
        assert_eq!(settings.taste_genres, vec!["vpop", "lofi"]);
        assert_eq!(settings.taste_explore, 100);

        for index in 0..16 {
            assert!(settings.push_search_history(&format!("query {index}")));
        }
        assert_eq!(settings.search_history.len(), MAX_SEARCH_HISTORY);
        assert_eq!(settings.search_history[0], "query 15");
    }
}
