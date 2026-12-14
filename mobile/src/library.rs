use crate::queue::Track;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::File, io, path::Path};

const MAX_PLAYLIST_TITLE_CHARS: usize = 120;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct LocalPlaylist {
    pub id: String,
    pub title: String,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct SavedCollection {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub thumbnail: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct OnDeviceLibrary {
    pub liked: Vec<Track>,
    pub playlists: Vec<LocalPlaylist>,
    pub saved_albums: Vec<SavedCollection>,
    pub saved_artists: Vec<SavedCollection>,
    pub home_picks: Vec<Track>,
    pub home_featured: Vec<SavedCollection>,
    pub home_updated_at: i64,
    next_seq: u64,
}

impl OnDeviceLibrary {
    pub fn read(path: &Path) -> io::Result<Self> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        Ok(serde_json::from_reader(file)?)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let directory = path.parent().filter(|p| !p.as_os_str().is_empty());
        let mut file = tempfile::NamedTempFile::new_in(directory.unwrap_or(Path::new(".")))?;
        serde_json::to_writer(file.as_file_mut(), self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub fn is_liked(&self, track_id: &str) -> bool {
        self.liked.iter().any(|track| track.id == track_id)
    }

    pub fn toggle_like(&mut self, track: Track) -> bool {
        if let Some(pos) = self.liked.iter().position(|entry| entry.id == track.id) {
            self.liked.remove(pos);
            false
        } else if !track.id.is_empty() {
            self.liked.insert(0, track);
            true
        } else {
            false
        }
    }

    pub fn playlist(&self, id: &str) -> Option<&LocalPlaylist> {
        self.playlists.iter().find(|pl| pl.id == id)
    }

    pub fn create_playlist(&mut self, title: &str) -> Option<&LocalPlaylist> {
        let clean = title.trim();
        if clean.is_empty() || clean.chars().count() > MAX_PLAYLIST_TITLE_CHARS {
            return None;
        }
        self.next_seq = self.next_seq.saturating_add(1);
        let mut hasher = Sha256::new();
        hasher.update(clean.as_bytes());
        hasher.update(self.next_seq.to_le_bytes());
        let digest = hasher.finalize();
        let hex: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
        let id = format!("mobpl_{hex}");
        self.playlists.insert(
            0,
            LocalPlaylist {
                id,
                title: clean.to_owned(),
                tracks: Vec::new(),
            },
        );
        self.playlists.first()
    }

    pub fn rename_playlist(&mut self, id: &str, new_title: &str) -> bool {
        let clean = new_title.trim();
        if clean.is_empty() || clean.chars().count() > MAX_PLAYLIST_TITLE_CHARS {
            return false;
        }
        let Some(pl) = self.playlists.iter_mut().find(|pl| pl.id == id) else {
            return false;
        };
        pl.title = clean.to_owned();
        true
    }

    pub fn delete_playlist(&mut self, id: &str) -> bool {
        let before = self.playlists.len();
        self.playlists.retain(|pl| pl.id != id);
        self.playlists.len() != before
    }

    pub fn add_to_playlist(&mut self, id: &str, track: Track) -> bool {
        if track.id.is_empty() {
            return false;
        }
        let Some(pl) = self.playlists.iter_mut().find(|pl| pl.id == id) else {
            return false;
        };
        if pl.tracks.iter().any(|existing| existing.id == track.id) {
            return false;
        }
        pl.tracks.push(track);
        true
    }

    pub fn remove_from_playlist(&mut self, id: &str, track_id: &str) -> bool {
        let Some(pl) = self.playlists.iter_mut().find(|pl| pl.id == id) else {
            return false;
        };
        let before = pl.tracks.len();
        pl.tracks.retain(|track| track.id != track_id);
        pl.tracks.len() != before
    }

    pub fn is_album_saved(&self, id: &str) -> bool {
        self.saved_albums.iter().any(|item| item.id == id)
    }

    pub fn toggle_saved_album(&mut self, item: SavedCollection) -> bool {
        toggle_collection(&mut self.saved_albums, item)
    }

    pub fn is_artist_saved(&self, id: &str) -> bool {
        self.saved_artists.iter().any(|item| item.id == id)
    }

    pub fn toggle_saved_artist(&mut self, item: SavedCollection) -> bool {
        toggle_collection(&mut self.saved_artists, item)
    }
}

fn toggle_collection(list: &mut Vec<SavedCollection>, item: SavedCollection) -> bool {
    if item.id.trim().is_empty() {
        return false;
    }
    if let Some(pos) = list.iter().position(|existing| existing.id == item.id) {
        list.remove(pos);
        false
    } else {
        list.insert(0, item);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_track(id: &str, title: &str) -> Track {
        Track {
            id: id.into(),
            title: title.into(),
            artist: "TV Girl".into(),
            album: "Who Really Cares".into(),
            duration: 210,
            thumbnail: String::new(),
            source: "ytm-direct".into(),
            path: None,
            lyrics: None,
        }
    }

    #[test]
    fn likes_playlists_and_saved_collections_persist_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let mut lib = OnDeviceLibrary::read(&path).unwrap();

        let t1 = sample_track("abc12345678", "Lovers Rock");
        let t2 = sample_track("def12345678", "Cigarettes out the Window");
        assert!(lib.toggle_like(t1.clone()));
        assert!(lib.is_liked(&t1.id));
        assert!(!lib.toggle_like(t1.clone()));
        assert!(!lib.is_liked(&t1.id));
        assert!(lib.toggle_like(t1.clone()));

        let pl_id = lib.create_playlist("Night Vibes").unwrap().id.clone();
        assert!(pl_id.starts_with("mobpl_"));
        assert!(lib.add_to_playlist(&pl_id, t1.clone()));
        assert!(!lib.add_to_playlist(&pl_id, t1.clone())); // deduplicate
        assert!(lib.add_to_playlist(&pl_id, t2.clone()));
        assert!(lib.rename_playlist(&pl_id, "Late Night"));
        assert_eq!(lib.playlist(&pl_id).unwrap().title, "Late Night");
        assert_eq!(lib.playlist(&pl_id).unwrap().tracks.len(), 2);

        let album = SavedCollection {
            id: "MPREb_123".into(),
            title: "Who Really Cares".into(),
            subtitle: "TV Girl".into(),
            thumbnail: String::new(),
        };
        assert!(lib.toggle_saved_album(album.clone()));
        assert!(lib.is_album_saved("MPREb_123"));

        let artist = SavedCollection {
            id: "UC_tvgirl".into(),
            title: "TV Girl".into(),
            subtitle: "Artist".into(),
            thumbnail: String::new(),
        };
        assert!(lib.toggle_saved_artist(artist.clone()));
        assert!(lib.is_artist_saved("UC_tvgirl"));

        lib.save(&path).unwrap();
        let restored = OnDeviceLibrary::read(&path).unwrap();
        assert_eq!(restored, lib);

        assert!(lib.remove_from_playlist(&pl_id, &t1.id));
        assert_eq!(lib.playlist(&pl_id).unwrap().tracks.len(), 1);
        assert!(lib.delete_playlist(&pl_id));
        assert!(lib.playlist(&pl_id).is_none());
    }
}
