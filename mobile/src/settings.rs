use serde::{Deserialize, Serialize};
use std::{fs::File, io, path::Path};

#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub volume: u8,
    pub speed: u16,
    pub offline: bool,
    pub desktop_url: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "obsidian".into(),
            volume: 85,
            speed: 100,
            offline: false,
            desktop_url: String::new(),
        }
    }
}

impl Settings {
    pub fn read(path: &Path) -> io::Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut saved: Self = serde_json::from_reader(file)?;
        saved.volume = saved.volume.min(100);
        if !matches!(saved.speed, 75 | 100 | 125 | 150 | 200) {
            saved.speed = 100;
        }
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
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::read(&path).unwrap(), settings);
    }
}
