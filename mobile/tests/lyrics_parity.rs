use sora_mobile_core::lyrics::Lyrics;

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
