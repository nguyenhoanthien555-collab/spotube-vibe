use sora_mobile_core::queue::{Next, Previous, Queue, QueueWriter, Repeat, Track};

fn tracks() -> Vec<Track> {
    serde_json::from_str(
        r#"[{"id":"a","title":"A"},{"id":"b","title":"B"},{"id":"c","title":"C"}]"#,
    )
    .unwrap()
}

#[test]
fn offline_navigation_skips_unavailable_tracks() {
    let mut queue = Queue::default();
    queue.replace(tracks(), 0);
    queue.set_modes(false, Repeat::All, true);
    let downloaded = |track: &Track| track.id != "b";
    assert_eq!(queue.next_available(true, 0, downloaded), Next::Play(2));
    queue.select(2);
    assert_eq!(queue.previous_available(0, downloaded), Previous::Play(0));
    assert_eq!(queue.next_available(false, 0, downloaded), Next::Play(0));
    queue.set_shuffle(true);
    assert_eq!(queue.next_available(true, 5, downloaded), Next::Play(0));
}

#[test]
fn restores_pc_queue_fields_and_clamps_the_index() {
    let encoded = r#"{
        "queue":[{"id":"local::example","title":"Example","source":"local","path":"E:/Music/example.flac"}],
        "currentIndex":42,"repeat":"one","shuffle":true,"endlessPlayback":false,"theme":"obsidian"
    }"#;
    let queue: Queue = serde_json::from_str(encoded).unwrap();
    assert_eq!(queue.current_index(), Some(0));
    assert_eq!(
        queue.current().unwrap().path.as_deref(),
        Some("E:/Music/example.flac")
    );
    let saved = serde_json::to_value(queue).unwrap();
    assert_eq!(saved["currentIndex"], 0);
    assert_eq!(saved["repeat"], "one");
    assert_eq!(saved["shuffle"], true);
    assert_eq!(saved["endlessPlayback"], false);
}

#[test]
fn repeat_radio_and_previous_follow_the_pc_transport() {
    let mut queue = Queue::default();
    assert_eq!(queue.next(false, 0), Next::Stop);
    assert_eq!(queue.previous(0), Previous::Stop);
    queue.replace(tracks(), 0);
    queue.set_modes(false, Repeat::One, true);
    assert_eq!(queue.next(false, 0), Next::Play(0));
    assert_eq!(queue.next(true, 0), Next::Play(1));
    assert_eq!(queue.previous(0), Previous::Restart);
    assert!(queue.select(2));
    queue.set_modes(false, Repeat::Off, true);
    assert_eq!(queue.next(false, 0), Next::ExtendRadio);
    assert_eq!(queue.previous(3500), Previous::Play(1));
    assert_eq!(queue.previous(3501), Previous::Restart);
    queue.set_modes(false, Repeat::Off, false);
    assert_eq!(queue.next(false, 0), Next::Stop);
    queue.set_modes(false, Repeat::All, true);
    assert_eq!(queue.next(false, 0), Next::Play(0));
    assert!(queue.select(0));
    assert_eq!(queue.previous(0), Previous::Play(2));
}

#[test]
fn shuffle_keeps_the_current_track_out_of_the_candidates() {
    let mut queue = Queue::default();
    queue.replace(tracks(), 1);
    queue.set_modes(true, Repeat::Off, true);
    assert_eq!(queue.next(false, 0), Next::Play(0));
    assert_eq!(queue.next(false, 1), Next::Play(2));
    assert_eq!(queue.next(false, 1), queue.next(true, 1));
}

#[test]
fn edits_upcoming_tracks_without_moving_the_active_track() {
    let mut queue = Queue::default();
    let mut input = tracks();
    let mut extra = input[0].clone();
    extra.id = "d".into();
    queue.replace(std::mem::take(&mut input), 0);
    queue.enqueue(extra, true);
    assert_eq!(queue.tracks()[1].id, "d");
    assert!(queue.move_upcoming(1, 3));
    assert!(queue.move_upcoming(3, 1));
    assert!(!queue.move_upcoming(0, 2));
    assert!(queue.remove_upcoming(0).is_none());
    assert_eq!(queue.remove_upcoming(1).unwrap().id, "d");
    assert_eq!(queue.current().unwrap().id, "a");
}

#[test]
fn appends_radio_once_after_manually_queued_tracks() {
    let mut queue = Queue::default();
    let input = tracks();
    queue.replace(vec![input[0].clone()], 0);
    queue.enqueue(input[1].clone(), true);
    let mut recommendations = input.clone();
    recommendations.push(input[2].clone());
    assert!(queue.append_recommendations(recommendations.clone()));
    assert!(!queue.append_recommendations(recommendations));
    assert_eq!(queue.current_index(), Some(0));
    assert_eq!(queue.tracks(), input);
    assert_eq!(queue.next(true, 0), Next::Play(1));
}

#[test]
fn persists_queue_selection_reorder_and_modes_between_sessions() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("queue.json");
    let mut queue = Queue::read(&path).unwrap();
    assert!(queue.tracks().is_empty());
    queue.replace(tracks(), 0);
    queue.save(&path).unwrap();
    assert!(queue.move_upcoming(2, 1));
    assert!(queue.select(1));
    queue.set_shuffle(true);
    queue.set_repeat(Repeat::All);
    queue.save(&path).unwrap();
    let restored = Queue::read(&path).unwrap();
    assert_eq!(restored.current().unwrap().id, "c");
    assert_eq!(restored.tracks()[2].id, "b");
    assert!(restored.shuffle());
    assert_eq!(restored.repeat(), Repeat::All);
}

#[test]
fn queued_writes_flush_the_latest_state_when_the_app_closes() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("queue.json");
    let writer =
        QueueWriter::start(path.clone(), |error| panic!("queue save failed: {error}")).unwrap();
    let mut queue = Queue::default();
    queue.replace(tracks(), 0);
    assert!(writer.enqueue(&queue));
    assert!(queue.move_upcoming(2, 1));
    assert!(writer.enqueue(&queue));
    assert!(queue.select(1));
    queue.set_repeat(Repeat::One);
    assert!(writer.enqueue(&queue));
    writer.close().unwrap();

    let saved = Queue::read(&path).unwrap();
    assert_eq!(saved.current().unwrap().id, "c");
    assert_eq!(saved.tracks()[2].id, "b");
    assert_eq!(saved.repeat(), Repeat::One);
}

#[test]
fn recent_tracks_survive_restart_and_keep_one_entry_per_played_track() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("queue.json");
    let mut queue = Queue::default();
    let example = &tracks()[0];
    let library: Vec<_> = (0..51)
        .map(|index| Track {
            id: format!("song-{index}"),
            ..example.clone()
        })
        .collect();
    queue.replace(library, 0);
    for index in 0..51 {
        assert!(queue.select(index));
        assert!(queue.record_current_playback());
    }
    assert!(queue.select(40));
    assert!(queue.record_current_playback());
    assert!(!queue.record_current_playback());
    queue.save(&path).unwrap();

    let mut saved = Queue::read(&path).unwrap();
    assert_eq!(saved.recent().len(), 50);
    assert_eq!(saved.recent()[0].id, "song-40");
    assert_eq!(saved.recent()[1].id, "song-50");
    assert_eq!(saved.recent()[49].id, "song-1");
    saved.clear_recent();
    saved.save(&path).unwrap();
    assert!(Queue::read(&path).unwrap().recent().is_empty());
}
