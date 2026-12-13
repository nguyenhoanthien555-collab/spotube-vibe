use sora_mobile_core::sleep::SleepDeadline;
use std::{path::PathBuf, sync::mpsc, time::Instant};

pub enum Media {
    Online(String),
    File(PathBuf),
}

pub enum Command {
    Load(u64, Media, f32, f32),
    Stop(u64),
    Toggle,
    Pause,
    Seek(u32),
    SetVolume(f32),
    SetSpeed(f32),
    SetSleep(Option<(u64, SleepDeadline)>),
    Inspect,
}

pub enum Update {
    Playing(bool),
    Paused,
    Position {
        elapsed: u32,
        duration: u32,
        playing: bool,
    },
    SleepElapsed { request: u64, reopen: bool },
    Unchanged,
}

pub struct Events {
    #[cfg(not(target_os = "ios"))]
    states: mpsc::Receiver<PlaybackReport>,
    #[cfg(target_os = "ios")]
    input: mpsc::Receiver<Command>,
    #[cfg(target_os = "ios")]
    player: Playback,
}

pub type PlaybackReport = (u64, Result<Update, String>);

impl Events {
    pub fn drain(&mut self) -> Vec<PlaybackReport> {
        #[cfg(not(target_os = "ios"))]
        return self.states.try_iter().collect();

        #[cfg(target_os = "ios")]
        {
            let mut reports = Vec::new();
            for command in self.input.try_iter() {
                reports.push(self.player.report(command));
            }
            reports.extend(self.player.update_sleep());
            reports
        }
    }
}

#[derive(Default)]
struct Playback {
    player: Option<PlatformPlayer>,
    generation: u64,
    volume: f32,
    sleep: Option<(u64, SleepDeadline)>,
}

impl Playback {
    fn report(&mut self, command: Command) -> PlaybackReport {
        if let Command::Load(next, ..) | Command::Stop(next) = &command {
            self.generation = *next;
        }
        (self.generation, self.dispatch(command))
    }

    fn effective_volume(&self) -> f32 {
        self.volume * self.sleep.map_or(1.0, |(_, deadline)| deadline.volume_ratio(Instant::now()))
    }

    fn apply_volume(&mut self) -> Result<Update, String> {
        let volume = self.effective_volume();
        if let Some(player) = self.player.as_mut() {
            player.set_volume(volume)?;
        }
        Ok(Update::Unchanged)
    }

    fn update_sleep(&mut self) -> Option<PlaybackReport> {
        let (request, deadline) = self.sleep?;
        let now = Instant::now();
        if !deadline.remaining(now).is_zero() {
            if deadline.volume_ratio(now) < 1.0 {
                let _ = self.apply_volume();
            }
            return None;
        }
        self.sleep = None;
        let reopen = self.player.as_mut().is_some_and(|player| player.pause().is_err());
        if reopen {
            self.player.take();
        }
        let _ = self.apply_volume();
        Some((self.generation, Ok(Update::SleepElapsed { request, reopen })))
    }

    fn dispatch(&mut self, command: Command) -> Result<Update, String> {
        match command {
            Command::Load(_, media, volume, speed) => {
                self.player.take();
                self.volume = volume;
                self.player = Some(PlatformPlayer::open(media, self.effective_volume(), speed)?);
                Ok(Update::Playing(true))
            }
            Command::Stop(_) => {
                self.player.take();
                Ok(Update::Unchanged)
            }
            Command::Toggle => self.player.as_mut().map_or(Ok(Update::Unchanged), |player| {
                player.toggle().map(Update::Playing)
            }),
            Command::Pause => {
                if let Some(player) = self.player.as_mut() {
                    player.pause()?;
                }
                Ok(Update::Paused)
            }
            Command::Seek(elapsed) => {
                if let Some(player) = self.player.as_mut() {
                    player.seek(elapsed)?;
                }
                Ok(Update::Unchanged)
            }
            Command::SetVolume(volume) => {
                self.volume = volume;
                self.apply_volume()
            }
            Command::SetSpeed(speed) => {
                if let Some(player) = self.player.as_mut() {
                    player.set_speed(speed)?;
                }
                Ok(Update::Unchanged)
            }
            Command::SetSleep(sleep) => {
                self.sleep = sleep;
                self.apply_volume()
            }
            Command::Inspect => self.player
                .as_mut()
                .map_or(Ok(Update::Unchanged), PlatformPlayer::position),
        }
    }
}

pub fn spawn() -> (mpsc::Sender<Command>, Events) {
    let (commands, input) = mpsc::channel();

    #[cfg(target_os = "ios")]
    return (
        commands,
        Events {
            input,
            player: Playback::default(),
        },
    );

    #[cfg(not(target_os = "ios"))]
    {
        let (output, states) = mpsc::channel();
        std::thread::spawn(move || {
            let mut player = Playback::default();
            loop {
                if let Some(report) = player.update_sleep()
                    && output.send(report).is_err() {
                    break;
                }
                let command = if let Some((_, deadline)) = player.sleep {
                    match input.recv_timeout(deadline.next_check(Instant::now())) {
                        Ok(command) => command,
                        Err(mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                } else if let Ok(command) = input.recv() {
                    command
                } else {
                    break;
                };
                if output.send(player.report(command)).is_err() {
                    break;
                }
            }
        });
        (commands, Events { states })
    }
}

#[cfg(target_os = "android")]
struct PlatformPlayer {
    vm: jni::JavaVM,
    object: jni::objects::GlobalRef,
}

#[cfg(target_os = "android")]
impl PlatformPlayer {
    fn open(media: Media, volume: f32, speed: f32) -> Result<Self, String> {
        let source = match media {
            Media::Online(url) => url,
            Media::File(path) => path.to_str().ok_or("Tên tệp không hợp lệ")?.to_owned(),
        };
        // android-activity owns the JVM for the lifetime of the process.
        let vm = unsafe { jni::JavaVM::from_raw(ndk_context::android_context().vm().cast()) }
            .map_err(|error| error.to_string())?;
        let object = {
            let mut env = vm
                .attach_current_thread()
                .map_err(|error| error.to_string())?;
            let player = env
                .new_object("android/media/MediaPlayer", "()V", &[])
                .map_err(|error| error.to_string())?;
            let configure = (|| -> jni::errors::Result<()> {
                let source = env.new_string(source)?;
                env.call_method(
                    &player,
                    "setDataSource",
                    "(Ljava/lang/String;)V",
                    &[(&source).into()],
                )?;
                env.call_method(&player, "prepare", "()V", &[])?;
                env.call_method(
                    &player,
                    "setVolume",
                    "(FF)V",
                    &[volume.into(), volume.into()],
                )?;
                env.call_method(&player, "start", "()V", &[])?;
                Ok(())
            })();
            if let Err(error) = configure {
                let _ = env.exception_clear();
                let _ = env.call_method(&player, "release", "()V", &[]);
                return Err(error.to_string());
            }
            env.new_global_ref(player)
                .map_err(|error| error.to_string())?
        };
        let mut player = Self { vm, object };
        if speed != 1.0 {
            player.set_speed(speed)?;
        }
        Ok(player)
    }

    fn set_volume(&mut self, volume: f32) -> Result<(), String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        env.call_method(
            &self.object,
            "setVolume",
            "(FF)V",
            &[volume.into(), volume.into()],
        )
        .map(|_| ())
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    }

    fn set_speed(&mut self, speed: f32) -> Result<(), String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        let result = (|| -> jni::errors::Result<()> {
            let playing = env
                .call_method(&self.object, "isPlaying", "()Z", &[])?
                .z()?;
            let params = env
                .call_method(
                    &self.object,
                    "getPlaybackParams",
                    "()Landroid/media/PlaybackParams;",
                    &[],
                )?
                .l()?;
            env.call_method(
                &params,
                "setSpeed",
                "(F)Landroid/media/PlaybackParams;",
                &[speed.into()],
            )?;
            env.call_method(
                &self.object,
                "setPlaybackParams",
                "(Landroid/media/PlaybackParams;)V",
                &[(&params).into()],
            )?;
            // Nonzero PlaybackParams start the player, even if the user paused it.
            if !playing {
                env.call_method(&self.object, "pause", "()V", &[])?;
            }
            Ok(())
        })();
        result.map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    }

    fn toggle(&mut self) -> Result<bool, String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        let result = (|| -> jni::errors::Result<bool> {
            let playing = env
                .call_method(&self.object, "isPlaying", "()Z", &[])?
                .z()?;
            env.call_method(
                &self.object,
                if playing { "pause" } else { "start" },
                "()V",
                &[],
            )?;
            Ok(!playing)
        })();
        result.map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    }

    fn pause(&mut self) -> Result<(), String> {
        let mut env = self.vm.attach_current_thread().map_err(|error| error.to_string())?;
        env.call_method(&self.object, "pause", "()V", &[])
            .map(|_| ())
            .map_err(|error| {
                let _ = env.exception_clear();
                error.to_string()
            })
    }

    fn seek(&mut self, elapsed: u32) -> Result<(), String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        env.call_method(
            &self.object,
            "seekTo",
            "(I)V",
            &[jni::objects::JValue::Int(
                elapsed.min(i32::MAX as u32) as i32
            )],
        )
        .map(|_| ())
        .map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    }

    fn position(&mut self) -> Result<Update, String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        let position = (|| -> jni::errors::Result<Update> {
            let elapsed = env
                .call_method(&self.object, "getCurrentPosition", "()I", &[])?
                .i()?
                .max(0) as u32;
            let duration = env
                .call_method(&self.object, "getDuration", "()I", &[])?
                .i()?
                .max(0) as u32;
            let playing = env
                .call_method(&self.object, "isPlaying", "()Z", &[])?
                .z()?;
            Ok(Update::Position {
                elapsed,
                duration,
                playing,
            })
        })();
        position.map_err(|error| {
            let _ = env.exception_clear();
            error.to_string()
        })
    }
}

#[cfg(target_os = "android")]
impl Drop for PlatformPlayer {
    fn drop(&mut self) {
        if let Ok(mut env) = self.vm.attach_current_thread() {
            let _ = env.call_method(&self.object, "release", "()V", &[]);
        }
    }
}

#[cfg(target_os = "ios")]
struct PlatformPlayer {
    object: objc2::rc::Retained<objc2_av_foundation::AVPlayer>,
    speed: f32,
}

#[cfg(target_os = "ios")]
impl PlatformPlayer {
    fn open(media: Media, volume: f32, speed: f32) -> Result<Self, String> {
        use objc2_av_foundation::AVPlayer;
        use objc2_foundation::{NSString, NSURL};
        objc2::rc::autoreleasepool(|_| {
            let url = match media {
                Media::Online(address) => NSURL::URLWithString(&NSString::from_str(&address))
                    .ok_or("Địa chỉ phát không hợp lệ")?,
                Media::File(path) => NSURL::fileURLWithPath(&NSString::from_str(
                    path.to_str().ok_or("Tên tệp không hợp lệ")?,
                )),
            };
            let main_thread =
                objc2::MainThreadMarker::new().ok_or("Trình phát cần chạy trên luồng chính")?;
            Self::activate_session()?;
            let player = unsafe { AVPlayer::playerWithURL(&url, main_thread) };
            unsafe {
                player.setVolume(volume);
                player.setRate(speed);
            }
            Ok(Self {
                object: player,
                speed,
            })
        })
    }

    fn activate_session() -> Result<(), String> {
        use objc2_avf_audio::{AVAudioSession, AVAudioSessionCategoryPlayback};

        objc2::rc::autoreleasepool(|_| unsafe {
            let session = AVAudioSession::sharedInstance();
            let category = AVAudioSessionCategoryPlayback
                .ok_or("Thiết bị chưa hỗ trợ chế độ phát nhạc")?;
            session.setCategory_error(category).map_err(|error| {
                format!("Không thiết lập được chế độ phát nhạc: {error}")
            })?;
            session.setActive_error(true).map_err(|error| {
                format!("Không mở được phiên âm thanh: {error}")
            })
        })
    }

    fn set_volume(&mut self, volume: f32) -> Result<(), String> {
        unsafe { self.object.setVolume(volume) };
        Ok(())
    }

    fn set_speed(&mut self, speed: f32) -> Result<(), String> {
        self.speed = speed;
        if self.playing() {
            unsafe { self.object.setRate(speed) };
        }
        Ok(())
    }

    fn playing(&self) -> bool {
        use objc2_av_foundation::AVPlayerTimeControlStatus;
        unsafe { self.object.timeControlStatus() != AVPlayerTimeControlStatus::Paused }
    }

    fn toggle(&mut self) -> Result<bool, String> {
        unsafe {
            if self.playing() {
                self.object.pause();
                Ok(false)
            } else {
                Self::activate_session()?;
                self.object.setRate(self.speed);
                Ok(true)
            }
        }
    }

    fn pause(&mut self) -> Result<(), String> {
        unsafe { self.object.pause() };
        Ok(())
    }

    fn seek(&mut self, elapsed: u32) -> Result<(), String> {
        unsafe {
            self.object
                .seekToTime(objc2_core_media::CMTime::with_seconds(
                    f64::from(elapsed) / 1000.0,
                    1000,
                ));
        }
        Ok(())
    }

    fn position(&mut self) -> Result<Update, String> {
        use objc2_av_foundation::{AVPlayerItemStatus, AVPlayerStatus};

        unsafe {
            let item = self.object.currentItem();
            if let Some(item) = &item
                && item.status() == AVPlayerItemStatus::Failed
            {
                return Err(item.error().map_or_else(
                    || "Không đọc được nguồn nhạc".to_owned(),
                    |error| error.localizedDescription().to_string(),
                ));
            }
            if self.object.status() == AVPlayerStatus::Failed {
                return Err(self.object.error().map_or_else(
                    || "Phiên phát nhạc gặp lỗi".to_owned(),
                    |error| error.localizedDescription().to_string(),
                ));
            }
            let elapsed = self.object.currentTime().seconds();
            let duration = item.map_or(0.0, |item| item.duration().seconds());
            Ok(Update::Position {
                elapsed: (elapsed * 1000.0) as u32,
                duration: (duration * 1000.0) as u32,
                playing: self.playing(),
            })
        }
    }
}

#[cfg(target_os = "ios")]
impl Drop for PlatformPlayer {
    fn drop(&mut self) {
        unsafe {
            self.object.pause();
        }
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
struct PlatformPlayer;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl PlatformPlayer {
    fn open(media: Media, _volume: f32, _speed: f32) -> Result<Self, String> {
        let source = match media {
            Media::Online(address) => address,
            Media::File(path) => path.display().to_string(),
        };
        Err(format!("Hãy thử phát trên Android hoặc iOS ({source})"))
    }

    fn toggle(&mut self) -> Result<bool, String> {
        Ok(false)
    }

    fn pause(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn set_volume(&mut self, _volume: f32) -> Result<(), String> {
        Ok(())
    }

    fn set_speed(&mut self, _speed: f32) -> Result<(), String> {
        Ok(())
    }

    fn seek(&mut self, _elapsed: u32) -> Result<(), String> {
        Ok(())
    }

    fn position(&mut self) -> Result<Update, String> {
        Ok(Update::Position {
            elapsed: 0,
            duration: 0,
            playing: false,
        })
    }
}
