use sora_mobile_core::{lyrics::{Lyrics, TranslationMode}, queue::Queue};

#[test]
fn keeps_translations_aligned_with_timestamps_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let mut queue = Queue::default();
    let track = serde_json::from_str(r#"{"id":"song","title":"Track"}"#).unwrap();
    queue.replace(vec![track], 0);
    let lyrics = Lyrics::from_lrc("[00:05.00] First\n[00:14.00] Second", String::new(), "QA".into());
    assert!(queue.save_current_lyrics("song", lyrics));
    assert!(!queue.save_current_translation(TranslationMode::Vi, vec!["Thiếu dòng".into()]));
    assert!(queue.save_current_translation(TranslationMode::Vi, vec!["Dòng đầu".into(), "Dòng hai".into()]));
    queue.save(&path).unwrap();
    let restored = Queue::read(&path).unwrap();
    let lyrics = restored.current().unwrap().lyrics.as_ref().unwrap();
    assert_eq!(lyrics.translation(TranslationMode::Vi).unwrap(), ["Dòng đầu", "Dòng hai"]);
    assert!(lyrics.translation(TranslationMode::Off).is_none());
    assert_eq!(lyrics.seek_position(1), Some(14.0));
}

#[test]
fn saves_lyrics_for_the_selected_track_and_restores_them_offline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("queue.json");
    let song = serde_json::from_str(r#"{"id":"current","title":"Selected"}"#).unwrap();
    let lyrics = Lyrics::from_lrc("[00:07.50] Example", String::new(), "Fixture".into());
    let mut queue = Queue::default();
    queue.replace(vec![song], 0);
    assert!(!queue.save_current_lyrics("previous", lyrics.clone()));
    assert!(queue.current().unwrap().lyrics.is_none());
    assert!(queue.save_current_lyrics("current", lyrics.clone()));
    queue.save(&path).unwrap();
    assert_eq!(
        Queue::read(&path).unwrap().current().unwrap().lyrics,
        Some(lyrics)
    );
}

#[test]
fn reads_lrclib_timestamps_and_repeats_in_playback_order() {
    let lyrics = Lyrics::from_lrc(
        "[ar:An artist]\n[00:45.500][00:08.25] A repeated line\n[00:99.20] Invalid\n[00:12:50] Another line\n",
        String::new(),
        "LRCLIB".into(),
    );
    let times: Vec<f64> = lyrics.synced.iter().map(|line| line.time).collect();
    assert_eq!(times, [8.25, 12.5, 45.5]);
    assert_eq!(lyrics.synced[0].text, lyrics.synced[2].text);
}

#[test]
fn uses_pc_highlight_lead_and_track_offset() {
    let lyrics: Lyrics = serde_json::from_str(
        r#"{
            "synced":[{"time":1.0,"text":"First"},{"time":2.0,"text":"Second"}],
            "source":"Test fixture", "offset":0.5
        }"#,
    )
    .unwrap();
    assert_eq!(lyrics.active_line(0.34), None);
    assert_eq!(lyrics.active_line(0.35), Some(0));
    assert_eq!(lyrics.active_line(1.35), Some(1));
    assert_eq!(lyrics.seek_position(1), Some(1.5));
    assert_eq!(lyrics.seek_position(2), None);
}

#[test]
fn supports_plain_lyrics_and_clamps_seek_to_track_start() {
    let mut lyrics: Lyrics = serde_json::from_str(r#"{"plain":"First"}"#).unwrap();
    assert_eq!(lyrics.active_line(5.0), None);
    assert_eq!(lyrics.plain, "First");
    lyrics
        .synced
        .push(serde_json::from_str(r#"{"time":0.1,"text":"First"}"#).unwrap());
    lyrics.offset = 0.5;
    assert_eq!(lyrics.seek_position(0), Some(0.0));
}
