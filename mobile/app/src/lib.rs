mod catalog;
mod player;

use catalog::Song;
use player::{Command, Media, Update};
use slint::{ComponentHandle, ModelRc, Timer, TimerMode, VecModel};
use sora_mobile_core::{
    downloads::{DownloadedTrack, Downloads},
    queue::{Next, Previous, Queue, Track},
};
use std::{
    cell::RefCell,
    collections::HashSet,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    time::Duration,
};

slint::include_modules!();

#[derive(Default)]
struct State {
    catalog: Vec<Song>,
    visible: Vec<Song>,
    downloaded: Vec<DownloadedTrack>,
    downloading: HashSet<String>,
    queue: Queue,
    catalog_generation: u64,
}

enum Event {
    Catalog(u64, String, Result<Vec<Song>, String>),
    DownloadFinished(String, Result<(), String>),
}

fn row(track: &Track, download_label: &str, can_download: bool) -> SongRow {
    SongRow {
        title: track.title.as_str().into(),
        artist: track.artist.as_str().into(),
        download_label: download_label.into(),
        can_download,
    }
}

fn render_downloads(ui: &SoraWindow, state: &mut State) {
    state
        .downloaded
        .sort_by(|left, right| left.track.title.cmp(&right.track.title));
    ui.set_downloaded(ModelRc::new(VecModel::from(
        state
            .downloaded
            .iter()
            .map(|entry| row(&entry.track, "", false))
            .collect::<Vec<_>>(),
    )));
}

fn render_catalog(ui: &SoraWindow, state: &mut State, query: &str) {
    let query = query.trim().to_lowercase();
    state.visible = state
        .catalog
        .iter()
        .filter(|song| {
            query.is_empty()
                || song.track.title.to_lowercase().contains(&query)
                || song.track.artist.to_lowercase().contains(&query)
        })
        .cloned()
        .collect();
    ui.set_songs(ModelRc::new(VecModel::from(
        state
            .visible
            .iter()
            .map(|song| {
                if state
                    .downloaded
                    .iter()
                    .any(|entry| entry.track.id == song.track.id)
                {
                    row(&song.track, "Đã tải", false)
                } else if state.downloading.contains(&song.track.id) {
                    row(&song.track, "Đang tải", false)
                } else if song.download_url.is_some() {
                    row(&song.track, "Tải", true)
                } else {
                    row(&song.track, "", false)
                }
            })
            .collect::<Vec<_>>(),
    )));
}

fn play(ui: &SoraWindow, state: &State, downloads: &Downloads, controls: &mpsc::Sender<Command>) {
    let Some(track) = state.queue.current() else {
        return;
    };
    let media = downloads
        .audio_path(&track.id)
        .map(Media::File)
        .or_else(|| {
            state
                .catalog
                .iter()
                .find(|song| song.track.id == track.id)
                .map(|song| Media::Online(song.stream_url.to_string()))
        });
    let Some(media) = media else {
        ui.set_status("Bài hát này chưa sẵn sàng để phát".into());
        return;
    };
    ui.set_playing_title(track.title.as_str().into());
    ui.set_playing_artist(track.artist.as_str().into());
    ui.set_elapsed(0.0);
    ui.set_duration(0.0);
    ui.set_playing(false);
    ui.set_status("Đang mở bài hát…".into());
    let _ = controls.send(Command::Load(media));
}

fn transfer(downloads: &Downloads, song: Song) -> Result<(), Box<dyn std::error::Error>> {
    let address = song
        .download_url
        .as_ref()
        .ok_or("Nguồn nhạc không cấp URL tải")?;
    let mut response = catalog::agent().get(address.as_str()).call()?;
    if response.status() != 200 {
        return Err("Nguồn nhạc không trả về tệp đầy đủ".into());
    }
    let size = response
        .headers()
        .get("content-length")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse().ok());
    downloads.save(
        song.track,
        song.format,
        response.body_mut().as_reader(),
        size,
    )?;
    Ok(())
}

pub fn run(data_directory: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    let ui = SoraWindow::new()?;
    let downloads = Arc::new(Downloads::open(data_directory.join("downloads"))?);
    let (downloaded, new_downloads) = downloads.subscribe();
    let state = Rc::new(RefCell::new(State {
        downloaded,
        ..State::default()
    }));
    let (events, updates) = mpsc::channel();
    let (controls, playback) = player::spawn();
    let playback = RefCell::new(playback);
    render_downloads(&ui, &mut state.borrow_mut());
    let configuration = data_directory.join("catalog.txt");

    {
        let (state, ui, events) = (state.clone(), ui.as_weak(), events.clone());
        ui.unwrap().on_connect(move |address| {
            let address = address.to_string();
            let events = events.clone();
            let generation = {
                let mut state = state.borrow_mut();
                state.catalog_generation += 1;
                state.catalog_generation
            };
            ui.unwrap().set_status("Đang tải danh mục…".into());
            std::thread::spawn(move || {
                let result = catalog::get(&address).map_err(|error| error.to_string());
                let _ = events.send(Event::Catalog(generation, address, result));
            });
        });
    }
    {
        let (state, ui) = (state.clone(), ui.as_weak());
        ui.unwrap().on_search(move |query| {
            render_catalog(&ui.unwrap(), &mut state.borrow_mut(), query.as_str())
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_play_catalog(move |index| {
            let mut state = state.borrow_mut();
            let tracks = state
                .visible
                .iter()
                .map(|song| song.track.clone())
                .collect::<Vec<_>>();
            if (index as usize) < tracks.len() {
                state.queue.replace(tracks, index as usize);
                play(&ui.unwrap(), &state, &downloads, &controls);
            }
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_play_download(move |index| {
            let mut state = state.borrow_mut();
            let tracks = state
                .downloaded
                .iter()
                .map(|song| song.track.clone())
                .collect::<Vec<_>>();
            if (index as usize) < tracks.len() {
                state.queue.replace(tracks, index as usize);
                play(&ui.unwrap(), &state, &downloads, &controls);
            }
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_next(move || {
            let mut state = state.borrow_mut();
            if let Next::Play(index) = state.queue.next(true, 0) {
                state.queue.select(index);
                play(&ui.unwrap(), &state, &downloads, &controls);
            }
        });
    }
    {
        let (state, ui, downloads, controls) = (
            state.clone(),
            ui.as_weak(),
            downloads.clone(),
            controls.clone(),
        );
        ui.unwrap().on_previous(move || {
            let ui = ui.unwrap();
            let mut state = state.borrow_mut();
            match state.queue.previous(ui.get_elapsed() as u64) {
                Previous::Play(index) => {
                    state.queue.select(index);
                    play(&ui, &state, &downloads, &controls);
                }
                Previous::Restart => {
                    let _ = controls.send(Command::Seek(0));
                }
                Previous::Stop => {}
            }
        });
    }
    {
        let controls = controls.clone();
        ui.on_toggle_play(move || {
            let _ = controls.send(Command::Toggle);
        });
    }
    {
        let controls = controls.clone();
        ui.on_seek(move |elapsed| {
            let _ = controls.send(Command::Seek(elapsed as u32));
        });
    }
    let progress = Timer::default();
    {
        let (controls, ui) = (controls.clone(), ui.as_weak());
        progress.start(TimerMode::Repeated, Duration::from_millis(300), move || {
            if ui
                .upgrade()
                .is_some_and(|ui| !ui.get_playing_title().is_empty())
            {
                let _ = controls.send(Command::Inspect);
            }
        });
    }
    {
        let (state, ui, downloads) = (state.clone(), ui.as_weak(), downloads.clone());
        ui.unwrap().on_download(move |index| {
            let mut state = state.borrow_mut();
            let Some(song) = state.visible.get(index as usize).cloned() else {
                return;
            };
            if !state.downloading.insert(song.track.id.clone()) {
                return;
            }
            let ui = ui.unwrap();
            ui.set_status(format!("Đang tải {}…", song.track.title).into());
            let query = ui.get_query();
            render_catalog(
                &ui,
                &mut state,
                if ui.get_page() == 1 {
                    query.as_str()
                } else {
                    ""
                },
            );
            let (events, downloads) = (events.clone(), downloads.clone());
            std::thread::spawn(move || {
                let id = song.track.id.clone();
                let result = transfer(&downloads, song).map_err(|error| error.to_string());
                let _ = events.send(Event::DownloadFinished(id, result));
            });
        });
    }

    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(80), move || {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        let mut state = state.borrow_mut();
        let mut catalog_changed = false;
        for event in updates.try_iter() {
            match event {
                Event::Catalog(generation, address, result)
                    if generation == state.catalog_generation =>
                {
                    match result {
                        Ok(songs) => {
                            let _ = std::fs::write(&configuration, address);
                            state.catalog = songs;
                            catalog_changed = true;
                            ui.set_status("".into());
                            if ui.get_page() == 3 {
                                ui.set_page(0);
                            }
                        }
                        Err(error) => {
                            ui.set_status(format!("Không kết nối được nguồn nhạc: {error}").into())
                        }
                    }
                }
                Event::Catalog(..) => {}
                Event::DownloadFinished(id, result) => {
                    state.downloading.remove(&id);
                    catalog_changed = true;
                    match result {
                        Ok(()) => ui.set_status("Đã lưu vào mục Đã tải".into()),
                        Err(error) => ui.set_status(format!("Tải chưa xong: {error}").into()),
                    }
                }
            }
        }
        let count = state.downloaded.len();
        state.downloaded.extend(new_downloads.try_iter());
        if state.downloaded.len() != count {
            render_downloads(&ui, &mut state);
            catalog_changed = true;
        }
        if catalog_changed {
            let query = ui.get_query();
            render_catalog(
                &ui,
                &mut state,
                if ui.get_page() == 1 {
                    query.as_str()
                } else {
                    ""
                },
            );
        }
        for status in playback.borrow_mut().drain() {
            match status {
                Ok(Update::Playing(playing)) => {
                    ui.set_playing(playing);
                    ui.set_status("".into());
                }
                Ok(Update::Position {
                    elapsed,
                    duration,
                    playing,
                }) => {
                    ui.set_elapsed(elapsed.min(duration) as f32);
                    ui.set_duration(duration as f32);
                    if !playing
                        && ui.get_playing()
                        && duration > 0
                        && elapsed >= duration.saturating_sub(300)
                    {
                        ui.set_playing(false);
                        if let Next::Play(index) = state.queue.next(false, 0) {
                            state.queue.select(index);
                            play(&ui, &state, &downloads, &controls);
                        }
                    }
                }
                Ok(Update::Unchanged) => {}
                Err(error) => {
                    ui.set_playing(false);
                    ui.set_status(format!("Không phát được: {error}").into());
                }
            }
        }
    });

    if let Ok(address) = std::fs::read_to_string(data_directory.join("catalog.txt")) {
        ui.set_catalog_url(address.as_str().into());
        ui.invoke_connect(address.into());
    }
    ui.run()?;
    Ok(())
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    let data_directory = app.internal_data_path().expect("app sandbox directory");
    slint::android::init(app).expect("initialize Slint Android backend");
    run(data_directory).expect("run Sora Mobile");
}
