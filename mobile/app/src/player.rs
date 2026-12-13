use sora_mobile_core::sleep::SleepDeadline;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DspConfig {
    pub eq_bands: [i8; 10],
    pub bass_boost: u8,
    pub reverb: u8,
    pub normalize: bool,
    pub crossfade_sec: u8,
}

pub enum Media {
    Online(String),
    OnlineWithHeaders(String, #[cfg_attr(not(target_os = "android"), allow(dead_code))] Option<String>),
    File(PathBuf),
}

pub enum Command {
    Load(u64, Media, f32, f32, DspConfig),
    Stop(u64),
    Toggle,
    Pause,
    Seek(u32),
    SetVolume(f32),
    SetSpeed(f32),
    SetDsp(DspConfig),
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
            let pending: Vec<Command> = self.input.try_iter().collect();
            for command in coalesce_commands(pending) {
                reports.push(self.player.report(command));
            }
            self.player.tick_crossfade();
            reports.extend(self.player.update_sleep());
            reports
        }
    }
}

fn coalesce_commands(mut pending: Vec<Command>) -> Vec<Command> {
    if pending.len() <= 1 {
        return pending;
    }
    let last_reset = pending
        .iter()
        .rposition(|cmd| matches!(cmd, Command::Load(..) | Command::Stop(..)));
    if let Some(reset_idx) = last_reset {
        let mut kept = Vec::new();
        for cmd in pending.drain(..reset_idx) {
            match cmd {
                Command::SetVolume(_) | Command::SetSpeed(_) | Command::SetDsp(_) | Command::SetSleep(_) => {
                    kept.push(cmd);
                }
                _ => {}
            }
        }
        kept.extend(pending);
        pending = kept;
    }
    let mut inspect_seen = false;
    let mut out = Vec::with_capacity(pending.len());
    for cmd in pending.into_iter().rev() {
        if matches!(cmd, Command::Inspect) {
            if inspect_seen {
                continue;
            }
            inspect_seen = true;
        }
        out.push(cmd);
    }
    out.reverse();
    out
}

#[derive(Default)]
struct Playback {
    player: Option<PlatformPlayer>,
    outgoing: Option<(PlatformPlayer, Instant, Duration, f32)>,
    fade_in: Option<(Instant, Duration)>,
    generation: u64,
    volume: f32,
    dsp: DspConfig,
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
        let sleep_ratio = self
            .sleep
            .map_or(1.0, |(_, deadline)| deadline.volume_ratio(Instant::now()));
        let fade_ratio = match self.fade_in {
            Some((started, dur)) if !dur.is_zero() => {
                (started.elapsed().as_secs_f32() / dur.as_secs_f32()).clamp(0.05, 1.0)
            }
            _ => 1.0,
        };
        (self.volume * sleep_ratio * fade_ratio).clamp(0.0, 1.0)
    }

    fn tick_crossfade(&mut self) -> bool {
        let mut active = false;
        if let Some((started, dur)) = self.fade_in {
            if started.elapsed() >= dur {
                self.fade_in = None;
            } else {
                active = true;
            }
            let _ = self.apply_volume();
        }
        if let Some((ref mut out_player, started, dur, start_vol)) = self.outgoing {
            let progress = if dur.is_zero() {
                1.0
            } else {
                (started.elapsed().as_secs_f32() / dur.as_secs_f32()).clamp(0.0, 1.0)
            };
            if progress >= 1.0 {
                self.outgoing.take();
            } else {
                let _ = out_player.set_volume((start_vol * (1.0 - progress)).clamp(0.0, 1.0));
                active = true;
            }
        }
        active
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
        self.outgoing.take();
        self.fade_in = None;
        let reopen = self.player.as_mut().is_some_and(|player| player.pause().is_err());
        if reopen {
            self.player.take();
        }
        let _ = self.apply_volume();
        Some((self.generation, Ok(Update::SleepElapsed { request, reopen })))
    }

    fn dispatch(&mut self, command: Command) -> Result<Update, String> {
        match command {
            Command::Load(_, media, volume, speed, dsp) => {
                self.volume = volume;
                self.dsp = dsp.clone();
                let fade_secs = self.dsp.crossfade_sec.min(12);
                let prev = self.player.take();
                if fade_secs > 0
                    && let Some(prev_player) = prev
                {
                    let dur = Duration::from_secs(u64::from(fade_secs));
                    self.outgoing = Some((prev_player, Instant::now(), dur, self.effective_volume()));
                    self.fade_in = Some((Instant::now(), dur));
                } else {
                    self.outgoing.take();
                    self.fade_in = None;
                }
                let initial_vol = self.effective_volume();
                let mut new_player = PlatformPlayer::open(media, initial_vol, speed)?;
                new_player.apply_dsp(&self.dsp);
                self.player = Some(new_player);
                Ok(Update::Playing(true))
            }
            Command::Stop(_) => {
                self.player.take();
                self.outgoing.take();
                self.fade_in = None;
                Ok(Update::Unchanged)
            }
            Command::Toggle => self.player.as_mut().map_or(Ok(Update::Unchanged), |player| {
                player.toggle().map(Update::Playing)
            }),
            Command::Pause => {
                self.outgoing.take();
                self.fade_in = None;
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
            Command::SetDsp(dsp) => {
                self.dsp = dsp;
                if let Some(player) = self.player.as_mut() {
                    player.apply_dsp(&self.dsp);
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
        std::thread::Builder::new()
            .name("sora-audio-player".into())
            .spawn(move || {
                let mut player = Playback::default();
                let mut backlog: VecDeque<Command> = VecDeque::new();
                loop {
                    let crossfading = player.tick_crossfade();
                    if let Some(report) = player.update_sleep()
                        && output.send(report).is_err()
                    {
                        break;
                    }
                    let next_cmd = if let Some(cmd) = backlog.pop_front() {
                        cmd
                    } else {
                        let wait = if crossfading {
                            Some(Duration::from_millis(60))
                        } else {
                            player.sleep.map(|(_, deadline)| deadline.next_check(Instant::now()))
                        };
                        let first = if let Some(timeout) = wait {
                            match input.recv_timeout(timeout) {
                                Ok(cmd) => cmd,
                                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                            }
                        } else if let Ok(cmd) = input.recv() {
                            cmd
                        } else {
                            break;
                        };
                        let mut batch = vec![first];
                        batch.extend(input.try_iter());
                        let coalesced = coalesce_commands(batch);
                        let mut iter = coalesced.into_iter();
                        let Some(first) = iter.next() else { continue };
                        backlog.extend(iter);
                        first
                    };
                    if output.send(player.report(next_cmd)).is_err() {
                        break;
                    }
                }
            })
            .expect("spawn audio worker");
        (commands, Events { states })
    }
}

#[cfg(target_os = "android")]
struct PlatformPlayer {
    vm: jni::JavaVM,
    object: jni::objects::GlobalRef,
    eq: Option<jni::objects::GlobalRef>,
    bass: Option<jni::objects::GlobalRef>,
    reverb: Option<jni::objects::GlobalRef>,
    loudness: Option<jni::objects::GlobalRef>,
}

#[cfg(target_os = "android")]
fn describe_jni_error(env: &mut jni::JNIEnv<'_>, error: jni::errors::Error) -> String {
    if matches!(env.exception_check(), Ok(true)) {
        if let Ok(throwable) = env.exception_occurred() {
            let _ = env.exception_clear();
            if let Ok(text_obj) = env
                .call_method(&throwable, "toString", "()Ljava/lang/String;", &[])
                .and_then(|v| v.l())
            {
                let jstr: jni::objects::JString = text_obj.into();
                if let Ok(msg) = env.get_string(&jstr) {
                    return msg.to_string_lossy().into_owned();
                }
            }
        }
        let _ = env.exception_clear();
    }
    error.to_string()
}

#[cfg(target_os = "android")]
impl PlatformPlayer {
    fn open(media: Media, volume: f32, speed: f32) -> Result<Self, String> {
        let vm = unsafe { jni::JavaVM::from_raw(ndk_context::android_context().vm().cast()) }
            .map_err(|error| error.to_string())?;
        let object = {
            let mut env = vm
                .attach_current_thread()
                .map_err(|error| error.to_string())?;
            let player = env
                .new_object("android/media/MediaPlayer", "()V", &[])
                .map_err(|error| error.to_string())?;
            let configure = (|| -> Result<(), String> {
                if let Ok(builder) = env.new_object("android/media/AudioAttributes$Builder", "()V", &[]) {
                    let _ = env.call_method(&builder, "setUsage", "(I)Landroid/media/AudioAttributes$Builder;", &[1i32.into()]);
                    let _ = env.call_method(&builder, "setContentType", "(I)Landroid/media/AudioAttributes$Builder;", &[2i32.into()]);
                    if let Ok(attrs) = env.call_method(&builder, "build", "()Landroid/media/AudioAttributes;", &[]).and_then(|v| v.l()) {
                        let _ = env.call_method(&player, "setAudioAttributes", "(Landroid/media/AudioAttributes;)V", &[(&attrs).into()]);
                    }
                }
                let _ = env.exception_clear();
                let ctx = unsafe { jni::objects::JObject::from_raw(ndk_context::android_context().context().cast()) };
                let _ = env.call_method(&player, "setWakeMode", "(Landroid/content/Context;I)V", &[(&ctx).into(), 1i32.into()]);
                let _ = env.exception_clear();
                match media {
                    Media::OnlineWithHeaders(url, Some(ua)) => {
                        let url_j = env.new_string(&url).map_err(|e| describe_jni_error(&mut env, e))?;
                        let uri = env.call_static_method(
                            "android/net/Uri",
                            "parse",
                            "(Ljava/lang/String;)Landroid/net/Uri;",
                            &[(&url_j).into()],
                        )
                        .and_then(|v| v.l())
                        .map_err(|e| describe_jni_error(&mut env, e))?;
                        let map = env.new_object("java/util/HashMap", "()V", &[])
                            .map_err(|e| describe_jni_error(&mut env, e))?;
                        let ua_key = env.new_string("User-Agent").map_err(|e| describe_jni_error(&mut env, e))?;
                        let ua_val = env.new_string(&ua).map_err(|e| describe_jni_error(&mut env, e))?;
                        env.call_method(&map, "put", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;", &[(&ua_key).into(), (&ua_val).into()])
                            .map_err(|e| describe_jni_error(&mut env, e))?;
                        if env.call_method(
                            &player,
                            "setDataSource",
                            "(Landroid/content/Context;Landroid/net/Uri;Ljava/util/Map;)V",
                            &[(&ctx).into(), (&uri).into(), (&map).into()],
                        ).is_err() {
                            let _ = env.exception_clear();
                            env.call_method(
                                &player,
                                "setDataSource",
                                "(Ljava/lang/String;)V",
                                &[(&url_j).into()],
                            )
                            .map_err(|e| describe_jni_error(&mut env, e))?;
                        }
                    }
                    Media::OnlineWithHeaders(url, None) | Media::Online(url) => {
                        let source = env.new_string(url).map_err(|e| describe_jni_error(&mut env, e))?;
                        env.call_method(
                            &player,
                            "setDataSource",
                            "(Ljava/lang/String;)V",
                            &[(&source).into()],
                        )
                        .map_err(|e| describe_jni_error(&mut env, e))?;
                    }
                    Media::File(path) => {
                        let text = path.to_str().unwrap_or("");
                        let source = env.new_string(text).map_err(|e| describe_jni_error(&mut env, e))?;
                        env.call_method(
                            &player,
                            "setDataSource",
                            "(Ljava/lang/String;)V",
                            &[(&source).into()],
                        )
                        .map_err(|e| describe_jni_error(&mut env, e))?;
                    }
                }
                env.call_method(&player, "prepare", "()V", &[])
                    .map_err(|e| describe_jni_error(&mut env, e))?;
                env.call_method(
                    &player,
                    "setVolume",
                    "(FF)V",
                    &[volume.into(), volume.into()],
                )
                .map_err(|e| describe_jni_error(&mut env, e))?;
                env.call_method(&player, "start", "()V", &[])
                    .map_err(|e| describe_jni_error(&mut env, e))?;
                Ok(())
            })();
            if let Err(error) = configure {
                let _ = env.exception_clear();
                let _ = env.call_method(&player, "release", "()V", &[]);
                let _ = env.exception_clear();
                return Err(error);
            }
            env.new_global_ref(player)
                .map_err(|error| error.to_string())?
        };
        let mut player = Self {
            vm,
            object,
            eq: None,
            bass: None,
            reverb: None,
            loudness: None,
        };
        if (speed - 1.0).abs() > 0.01 {
            let _ = player.set_speed(speed);
        }
        Ok(player)
    }

    fn ensure_audio_effects(&mut self) {
        if self.eq.is_some() || self.bass.is_some() || self.reverb.is_some() || self.loudness.is_some() {
            return;
        }
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        let Ok(session_id) = env
            .call_method(&self.object, "getAudioSessionId", "()I", &[])
            .and_then(|v| v.i())
        else {
            let _ = env.exception_clear();
            return;
        };
        if session_id <= 0 {
            return;
        }
        self.eq = env
            .new_object("android/media/audiofx/Equalizer", "(II)V", &[0i32.into(), session_id.into()])
            .ok()
            .and_then(|obj| env.new_global_ref(obj).ok());
        let _ = env.exception_clear();
        self.bass = env
            .new_object("android/media/audiofx/BassBoost", "(II)V", &[0i32.into(), session_id.into()])
            .ok()
            .and_then(|obj| env.new_global_ref(obj).ok());
        let _ = env.exception_clear();
        self.reverb = env
            .new_object("android/media/audiofx/PresetReverb", "(II)V", &[0i32.into(), session_id.into()])
            .ok()
            .and_then(|obj| env.new_global_ref(obj).ok());
        let _ = env.exception_clear();
        self.loudness = env
            .new_object("android/media/audiofx/LoudnessEnhancer", "(I)V", &[session_id.into()])
            .ok()
            .and_then(|obj| env.new_global_ref(obj).ok());
        let _ = env.exception_clear();
    }

    fn apply_dsp(&mut self, dsp: &DspConfig) {
        let needs_effects = dsp.eq_bands.iter().any(|&v| v != 0)
            || dsp.bass_boost > 0
            || dsp.reverb > 0
            || dsp.normalize;
        if !needs_effects && self.eq.is_none() && self.bass.is_none() && self.reverb.is_none() && self.loudness.is_none() {
            return;
        }
        self.ensure_audio_effects();
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return;
        };
        const EQ_FREQS_HZ: [f32; 10] = [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0];
        if let Some(eq) = &self.eq {
            let _ = (|| -> jni::errors::Result<()> {
                let active = dsp.eq_bands.iter().any(|&v| v != 0);
                env.call_method(eq, "setEnabled", "(Z)I", &[active.into()])?;
                if active {
                    let bands = env.call_method(eq, "getNumberOfBands", "()S", &[])?.s()?;
                    let range_obj = env.call_method(eq, "getBandLevelRange", "()[S", &[])?.l()?;
                    let range_arr: jni::objects::JShortArray = range_obj.into();
                    let mut range = [0i16; 2];
                    env.get_short_array_region(&range_arr, 0, &mut range)?;
                    let (min_mb, max_mb) = (range[0], range[1]);
                    for b in 0..bands {
                        let center_mhz = env.call_method(eq, "getCenterFreq", "(S)I", &[b.into()])?.i()?;
                        let center_hz = (center_mhz as f32 / 1000.0).max(20.0);
                        let nearest = EQ_FREQS_HZ
                            .iter()
                            .enumerate()
                            .min_by(|(_, a), (_, c)| {
                                ((*a).ln() - center_hz.ln())
                                    .abs()
                                    .total_cmp(&((*c).ln() - center_hz.ln()).abs())
                            })
                            .map_or(0, |(idx, _)| idx);
                        let mb = (i32::from(dsp.eq_bands[nearest]) * 100)
                            .clamp(i32::from(min_mb), i32::from(max_mb)) as i16;
                        env.call_method(eq, "setBandLevel", "(SS)V", &[b.into(), mb.into()])?;
                    }
                }
                Ok(())
            })();
            let _ = env.exception_clear();
        }
        if let Some(bass) = &self.bass {
            let _ = (|| -> jni::errors::Result<()> {
                let enabled = dsp.bass_boost > 0;
                env.call_method(bass, "setEnabled", "(Z)I", &[enabled.into()])?;
                if enabled {
                    let strength = (i32::from(dsp.bass_boost) * 10).clamp(0, 1000) as i16;
                    env.call_method(bass, "setStrength", "(S)V", &[strength.into()])?;
                }
                Ok(())
            })();
            let _ = env.exception_clear();
        }
        if let Some(reverb) = &self.reverb {
            let _ = (|| -> jni::errors::Result<()> {
                let preset: i16 = match dsp.reverb {
                    0 => 0,
                    1..=25 => 1,
                    26..=50 => 2,
                    51..=75 => 3,
                    _ => 5,
                };
                env.call_method(reverb, "setPreset", "(S)V", &[preset.into()])?;
                env.call_method(reverb, "setEnabled", "(Z)I", &[(preset > 0).into()])?;
                Ok(())
            })();
            let _ = env.exception_clear();
        }
        if let Some(loudness) = &self.loudness {
            let _ = (|| -> jni::errors::Result<()> {
                let gain_mb: i32 = if dsp.normalize { 350 } else { 0 };
                env.call_method(loudness, "setTargetGain", "(I)V", &[gain_mb.into()])?;
                env.call_method(loudness, "setEnabled", "(Z)I", &[dsp.normalize.into()])?;
                Ok(())
            })();
            let _ = env.exception_clear();
        }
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
        .map_err(|error| describe_jni_error(&mut env, error))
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
            if !playing {
                env.call_method(&self.object, "pause", "()V", &[])?;
            }
            Ok(())
        })();
        if let Err(_err) = result {
            // Some OEM codecs throw IllegalStateException/IllegalArgumentException for PlaybackParams;
            // clear the exception cleanly instead of halting active playback.
            let _ = env.exception_clear();
        }
        Ok(())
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
        result.map_err(|error| describe_jni_error(&mut env, error))
    }

    fn pause(&mut self) -> Result<(), String> {
        let mut env = self.vm.attach_current_thread().map_err(|error| error.to_string())?;
        env.call_method(&self.object, "pause", "()V", &[])
            .map(|_| ())
            .map_err(|error| describe_jni_error(&mut env, error))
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
        .map_err(|error| describe_jni_error(&mut env, error))
    }

    fn position(&mut self) -> Result<Update, String> {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return Ok(Update::Unchanged);
        };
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
        match position {
            Ok(update) => Ok(update),
            Err(_) => {
                // Transient IllegalStateException during MediaPlayer buffer transitions or end-of-stream
                // must never tear down playback.
                let _ = env.exception_clear();
                Ok(Update::Unchanged)
            }
        }
    }
}

#[cfg(target_os = "android")]
impl Drop for PlatformPlayer {
    fn drop(&mut self) {
        if let Ok(mut env) = self.vm.attach_current_thread() {
            for fx in [&self.eq, &self.bass, &self.reverb, &self.loudness] {
                if let Some(obj) = fx {
                    let _ = env.call_method(obj, "release", "()V", &[]);
                }
            }
            let _ = env.call_method(&self.object, "release", "()V", &[]);
            let _ = env.exception_clear();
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
                Media::Online(address) | Media::OnlineWithHeaders(address, _) => {
                    NSURL::URLWithString(&NSString::from_str(&address))
                        .ok_or("Địa chỉ phát không hợp lệ")?
                }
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

    fn apply_dsp(&mut self, _dsp: &DspConfig) {}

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
            Media::Online(address) | Media::OnlineWithHeaders(address, _) => address,
            Media::File(path) => path.display().to_string(),
        };
        Err(format!("Hãy thử phát trên Android hoặc iOS ({source})"))
    }

    fn apply_dsp(&mut self, _dsp: &DspConfig) {}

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
