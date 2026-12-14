use sora_mobile_core::sleep::SleepDeadline;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum RemoteCommand {
    Toggle,
    Next,
    Prev,
    Pause,
    Play,
    Seek(u32),
}

static REMOTE_COMMANDS: LazyLock<Mutex<VecDeque<RemoteCommand>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static WAKE_CALLBACK: LazyLock<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>> =
    LazyLock::new(|| Mutex::new(None));
static JAVA_WAKE_PENDING: AtomicBool = AtomicBool::new(false);

pub fn set_wake_callback(cb: Arc<dyn Fn() + Send + Sync>) {
    if let Ok(mut guard) = WAKE_CALLBACK.lock() {
        *guard = Some(cb);
    }
}

pub fn take_remote_commands() -> Vec<RemoteCommand> {
    let Ok(mut guard) = REMOTE_COMMANDS.lock() else {
        return Vec::new();
    };
    guard.drain(..).collect()
}

pub fn take_java_wake() -> bool {
    JAVA_WAKE_PENDING.swap(false, Ordering::AcqRel)
}

fn wake_ui() {
    if let Ok(guard) = WAKE_CALLBACK.lock()
        && let Some(cb) = guard.as_ref().cloned()
    {
        drop(guard);
        cb();
    }
}

#[cfg(target_os = "android")]
fn load_app_class<'a>(
    env: &mut jni::JNIEnv<'a>,
    dot_name: &str,
) -> jni::errors::Result<jni::objects::JClass<'a>> {
    let ctx = unsafe { jni::objects::JObject::from_raw(ndk_context::android_context().context().cast()) };
    let loader = env
        .call_method(&ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
        .l()?;
    let jname = env.new_string(dot_name)?;
    let cls_obj = env
        .call_method(
            &loader,
            "loadClass",
            "(Ljava/lang/String;)Ljava/lang/Class;",
            &[(&jname).into()],
        )?
        .l()?;
    Ok(cls_obj.into())
}

#[cfg(target_os = "android")]
enum JniTask {
    UpdateMetadataRich {
        title: String,
        artist: String,
        cover_path: String,
        duration_ms: u32,
        position_ms: u32,
    },
    UpdateProgress {
        position_ms: u32,
        duration_ms: u32,
    },
    PerformHaptic(i32),
    PrepareNext {
        url: String,
        user_agent: Option<String>,
    },
    ClearStandby,
    StopService,
}

#[cfg(target_os = "android")]
static JNI_WORKER: LazyLock<mpsc::Sender<JniTask>> = LazyLock::new(|| {
    let (tx, rx) = mpsc::channel::<JniTask>();
    let _ = std::thread::Builder::new()
        .name("sora-jni-worker".into())
        .spawn(move || {
            let Ok(vm) = (unsafe { jni::JavaVM::from_raw(ndk_context::android_context().vm().cast()) })
            else {
                return;
            };
            let Ok(mut env) = vm.attach_current_thread_permanently() else {
                return;
            };
            let mut service_cls: Option<jni::objects::GlobalRef> = None;
            let mut player_cls: Option<jni::objects::GlobalRef> = None;

            let get_cached_cls = |env: &mut jni::JNIEnv<'_>,
                                  slot: &mut Option<jni::objects::GlobalRef>,
                                  name: &str|
             -> jni::errors::Result<jni::objects::GlobalRef> {
                if let Some(g) = slot.as_ref() {
                    return Ok(g.clone());
                }
                let local = load_app_class(env, name)?;
                let global = env.new_global_ref(local)?;
                *slot = Some(global.clone());
                Ok(global)
            };

            for task in rx {
                let res = (|| -> jni::errors::Result<()> {
                    match task {
                        JniTask::UpdateMetadataRich {
                            title,
                            artist,
                            cover_path,
                            duration_ms,
                            position_ms,
                        } => {
                            let g = get_cached_cls(
                                &mut env,
                                &mut service_cls,
                                "app.soravibe.mobile.SoraPlaybackService",
                            )?;
                            let cls: jni::objects::JClass<'_> =
                                env.new_local_ref(g.as_obj())?.into();
                            let ctx = unsafe {
                                jni::objects::JObject::from_raw(
                                    ndk_context::android_context().context().cast(),
                                )
                            };
                            let jtitle = env.new_string(&title)?;
                            let jartist = env.new_string(&artist)?;
                            let jcover = env.new_string(&cover_path)?;
                            env.call_static_method(
                                &cls,
                                "updateMetadataRich",
                                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JJ)V",
                                &[
                                    (&ctx).into(),
                                    (&jtitle).into(),
                                    (&jartist).into(),
                                    (&jcover).into(),
                                    jni::objects::JValue::Long(i64::from(duration_ms)),
                                    jni::objects::JValue::Long(i64::from(position_ms)),
                                ],
                            )?;
                        }
                        JniTask::UpdateProgress { position_ms, duration_ms } => {
                            let g = get_cached_cls(
                                &mut env,
                                &mut service_cls,
                                "app.soravibe.mobile.SoraPlaybackService",
                            )?;
                            let cls: jni::objects::JClass<'_> =
                                env.new_local_ref(g.as_obj())?.into();
                            env.call_static_method(
                                &cls,
                                "updateProgress",
                                "(JJ)V",
                                &[
                                    jni::objects::JValue::Long(i64::from(position_ms)),
                                    jni::objects::JValue::Long(i64::from(duration_ms)),
                                ],
                            )?;
                        }
                        JniTask::PerformHaptic(kind) => {
                            let g = get_cached_cls(
                                &mut env,
                                &mut service_cls,
                                "app.soravibe.mobile.SoraPlaybackService",
                            )?;
                            let cls: jni::objects::JClass<'_> =
                                env.new_local_ref(g.as_obj())?.into();
                            let ctx = unsafe {
                                jni::objects::JObject::from_raw(
                                    ndk_context::android_context().context().cast(),
                                )
                            };
                            env.call_static_method(
                                &cls,
                                "performHaptic",
                                "(Landroid/content/Context;I)V",
                                &[(&ctx).into(), jni::objects::JValue::Int(kind)],
                            )?;
                        }
                        JniTask::PrepareNext { url, user_agent } => {
                            let g = get_cached_cls(
                                &mut env,
                                &mut player_cls,
                                "app.soravibe.mobile.SoraAudioPlayer",
                            )?;
                            let cls: jni::objects::JClass<'_> =
                                env.new_local_ref(g.as_obj())?.into();
                            let ctx = unsafe {
                                jni::objects::JObject::from_raw(
                                    ndk_context::android_context().context().cast(),
                                )
                            };
                            let jurl = env.new_string(&url)?;
                            let jua = match user_agent.as_deref() {
                                Some(ua) => env.new_string(ua)?.into(),
                                None => jni::objects::JObject::null(),
                            };
                            env.call_static_method(
                                &cls,
                                "prepareNext",
                                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)V",
                                &[(&ctx).into(), (&jurl).into(), (&jua).into()],
                            )?;
                        }
                        JniTask::ClearStandby => {
                            let g = get_cached_cls(
                                &mut env,
                                &mut player_cls,
                                "app.soravibe.mobile.SoraAudioPlayer",
                            )?;
                            let cls: jni::objects::JClass<'_> =
                                env.new_local_ref(g.as_obj())?.into();
                            env.call_static_method(&cls, "clearStandby", "()V", &[])?;
                        }
                        JniTask::StopService => {
                            let g = get_cached_cls(
                                &mut env,
                                &mut service_cls,
                                "app.soravibe.mobile.SoraPlaybackService",
                            )?;
                            let cls: jni::objects::JClass<'_> =
                                env.new_local_ref(g.as_obj())?.into();
                            let ctx = unsafe {
                                jni::objects::JObject::from_raw(
                                    ndk_context::android_context().context().cast(),
                                )
                            };
                            env.call_static_method(
                                &cls,
                                "stopService",
                                "(Landroid/content/Context;)V",
                                &[(&ctx).into()],
                            )?;
                        }
                    }
                    Ok(())
                })();
                if res.is_err() {
                    let _ = env.exception_clear();
                }
            }
        });
    tx
});

pub fn update_service_metadata_rich(
    title: &str,
    artist: &str,
    cover_path: &str,
    duration_ms: u32,
    position_ms: u32,
) {
    #[cfg(target_os = "android")]
    {
        let _ = JNI_WORKER.send(JniTask::UpdateMetadataRich {
            title: title.to_owned(),
            artist: artist.to_owned(),
            cover_path: cover_path.to_owned(),
            duration_ms,
            position_ms,
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (title, artist, cover_path, duration_ms, position_ms);
    }
}

pub fn update_service_progress(position_ms: u32, duration_ms: u32) {
    #[cfg(target_os = "android")]
    {
        let _ = JNI_WORKER.send(JniTask::UpdateProgress {
            position_ms,
            duration_ms,
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (position_ms, duration_ms);
    }
}

pub fn perform_haptic(kind: i32) {
    #[cfg(target_os = "android")]
    {
        let _ = JNI_WORKER.send(JniTask::PerformHaptic(kind));
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = kind;
    }
}

pub fn prepare_next_stream(url: &str, user_agent: Option<&str>) {
    #[cfg(target_os = "android")]
    {
        let _ = JNI_WORKER.send(JniTask::PrepareNext {
            url: url.to_owned(),
            user_agent: user_agent.map(str::to_owned),
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (url, user_agent);
    }
}

pub fn clear_standby_stream() {
    #[cfg(target_os = "android")]
    {
        let _ = JNI_WORKER.send(JniTask::ClearStandby);
    }
}

pub fn stop_service() {
    #[cfg(target_os = "android")]
    {
        let _ = JNI_WORKER.send(JniTask::StopService);
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_SoraPlaybackService_onRemoteCommand(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    action: jni::sys::jint,
) {
    let cmd = match action {
        1 => Some(RemoteCommand::Toggle),
        2 => Some(RemoteCommand::Next),
        3 => Some(RemoteCommand::Prev),
        4 => Some(RemoteCommand::Pause),
        5 => Some(RemoteCommand::Play),
        _ => None,
    };
    if let Some(cmd) = cmd
        && let Ok(mut guard) = REMOTE_COMMANDS.lock()
    {
        guard.push_back(cmd);
        drop(guard);
        wake_ui();
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_SoraPlaybackService_onRemoteSeek(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    position_ms: jni::sys::jint,
) {
    if position_ms >= 0
        && let Ok(mut guard) = REMOTE_COMMANDS.lock()
    {
        guard.push_back(RemoteCommand::Seek(position_ms as u32));
        drop(guard);
        wake_ui();
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_SoraAudioPlayer_onNativePlaybackWake(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
) {
    JAVA_WAKE_PENDING.store(true, Ordering::Release);
    wake_ui();
}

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
    Load(u64, Media, f32, f32, DspConfig, u32),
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
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Preparing,
    Playing(bool),
    Paused,
    Position {
        elapsed: u32,
        duration: u32,
        playing: bool,
    },
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Completed {
        elapsed: u32,
        duration: u32,
    },
    NeedsReopen {
        resume_ms: u32,
    },
    SleepElapsed { request: u64, reopen: bool },
    Unchanged,
}

#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))]
enum ToggleOutcome {
    Playing(bool),
    NeedsReopen,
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

const STREAM_REFRESH_AFTER: Duration = Duration::from_secs(25 * 60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Player {
    pub paused_since: Option<Instant>,
    pub stream_resolved_at: Option<Instant>,
}

impl Player {
    pub fn mark_stream_resolved(&mut self) {
        self.stream_resolved_at = Some(Instant::now());
    }

    pub fn record_pause_state(&mut self, paused: bool) {
        if paused {
            self.paused_since.get_or_insert_with(Instant::now);
        } else {
            self.paused_since = None;
        }
    }

    pub fn needs_stream_refresh_on_resume(&self, now: Instant) -> bool {
        let paused_too_long = self
            .paused_since
            .is_some_and(|since| now.saturating_duration_since(since) >= STREAM_REFRESH_AFTER);
        let stream_too_old = self
            .stream_resolved_at
            .is_some_and(|at| now.saturating_duration_since(at) >= STREAM_REFRESH_AFTER);
        paused_too_long || stream_too_old
    }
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
    preparing: bool,
    dsp_applied: bool,
    terminal_reported: bool,
    is_online_media: bool,
    freshness: Player,
    last_known_playing: Option<bool>,
    last_poll_elapsed: Option<u32>,
}

impl Playback {
    fn has_active_player(&self) -> bool {
        self.player.is_some() && !self.terminal_reported
    }

    fn report(&mut self, command: Command) -> PlaybackReport {
        if let Command::Load(next, ..) | Command::Stop(next) = &command {
            self.generation = *next;
        }
        (self.generation, self.dispatch(command))
    }

    fn poll_background(&mut self) -> Option<PlaybackReport> {
        if !self.has_active_player() {
            return None;
        }
        let outcome = self.poll_player();
        match &outcome {
            Ok(Update::Preparing | Update::Unchanged) => None,
            Ok(Update::Completed { .. }) | Err(_) => {
                self.terminal_reported = true;
                self.preparing = false;
                self.last_known_playing = Some(false);
                wake_ui();
                Some((self.generation, outcome))
            }
            Ok(Update::NeedsReopen { .. }) => {
                self.terminal_reported = true;
                self.preparing = false;
                wake_ui();
                Some((self.generation, outcome))
            }
            Ok(Update::Position { elapsed, playing, .. }) => {
                let was_preparing = self.preparing;
                let playing_changed = self.last_known_playing != Some(*playing);
                let elapsed_changed = self.last_poll_elapsed != Some(*elapsed);
                self.preparing = false;
                self.last_known_playing = Some(*playing);
                self.freshness.record_pause_state(!*playing);
                if playing_changed || was_preparing {
                    self.last_poll_elapsed = Some(*elapsed);
                    wake_ui();
                    Some((self.generation, outcome))
                } else if *playing && elapsed_changed {
                    self.last_poll_elapsed = Some(*elapsed);
                    Some((self.generation, outcome))
                } else {
                    None
                }
            }
            Ok(Update::Playing(playing)) => {
                self.preparing = false;
                self.last_known_playing = Some(*playing);
                self.freshness.record_pause_state(!*playing);
                wake_ui();
                Some((self.generation, outcome))
            }
            Ok(Update::Paused) => {
                self.preparing = false;
                self.last_known_playing = Some(false);
                self.freshness.record_pause_state(true);
                wake_ui();
                Some((self.generation, outcome))
            }
            Ok(Update::SleepElapsed { .. }) => Some((self.generation, outcome)),
        }
    }

    fn poll_player(&mut self) -> Result<Update, String> {
        let Some(player) = self.player.as_mut() else {
            return Ok(Update::Unchanged);
        };
        let update = player.position()?;
        if let Update::Position { .. } = &update
            && !self.dsp_applied
        {
            player.apply_dsp(&self.dsp);
            self.dsp_applied = true;
        }
        Ok(update)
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
            Command::Load(_, media, volume, speed, dsp, start_at_ms) => {
                self.volume = volume;
                self.dsp = dsp.clone();
                let fade_secs = self.dsp.crossfade_sec.min(12);
                let prev = self.player.take();
                if fade_secs > 0
                    && start_at_ms == 0
                    && !self.terminal_reported
                    && !self.preparing
                    && let Some(prev_player) = prev
                {
                    let dur = Duration::from_secs(u64::from(fade_secs));
                    self.outgoing = Some((prev_player, Instant::now(), dur, self.effective_volume()));
                    self.fade_in = Some((Instant::now(), dur));
                } else {
                    self.outgoing.take();
                    self.fade_in = None;
                }
                self.terminal_reported = false;
                self.dsp_applied = false;
                self.last_poll_elapsed = None;
                self.is_online_media = matches!(&media, Media::Online(_) | Media::OnlineWithHeaders(..));
                self.freshness.mark_stream_resolved();
                self.freshness.record_pause_state(false);
                let initial_vol = self.effective_volume();
                let mut new_player = PlatformPlayer::open(media, initial_vol, speed, start_at_ms)?;
                if new_player.is_async_prepare() {
                    self.preparing = true;
                    self.last_known_playing = Some(false);
                    self.player = Some(new_player);
                    Ok(Update::Preparing)
                } else {
                    new_player.apply_dsp(&self.dsp);
                    self.dsp_applied = true;
                    self.preparing = false;
                    self.last_known_playing = Some(true);
                    self.player = Some(new_player);
                    Ok(Update::Playing(true))
                }
            }
            Command::Stop(_) => {
                self.player.take();
                self.outgoing.take();
                self.fade_in = None;
                self.preparing = false;
                self.dsp_applied = false;
                self.terminal_reported = false;
                self.is_online_media = false;
                self.freshness.stream_resolved_at = None;
                self.freshness.record_pause_state(false);
                self.last_known_playing = None;
                self.last_poll_elapsed = None;
                Ok(Update::Unchanged)
            }
            Command::Toggle => match self.player.as_mut() {
                Some(player) => {
                    if self.last_known_playing == Some(false)
                        && self.is_online_media
                        && self.freshness.needs_stream_refresh_on_resume(Instant::now())
                    {
                        let resume_ms = player.last_position_ms();
                        self.player.take();
                        self.terminal_reported = true;
                        self.preparing = false;
                        return Ok(Update::NeedsReopen { resume_ms });
                    }
                    match player.toggle()? {
                        ToggleOutcome::Playing(playing) => {
                            self.terminal_reported = false;
                            self.last_known_playing = Some(playing);
                            self.freshness.record_pause_state(!playing);
                            Ok(Update::Playing(playing))
                        }
                        ToggleOutcome::NeedsReopen => {
                            let resume_ms = player.last_position_ms();
                            self.player.take();
                            self.terminal_reported = true;
                            self.preparing = false;
                            Ok(Update::NeedsReopen { resume_ms })
                        }
                    }
                }
                None => Ok(Update::NeedsReopen { resume_ms: 0 }),
            },
            Command::Pause => {
                self.outgoing.take();
                self.fade_in = None;
                self.last_known_playing = Some(false);
                self.freshness.record_pause_state(true);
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
                if let Some(player) = self.player.as_mut()
                    && !self.preparing
                {
                    player.apply_dsp(&self.dsp);
                    self.dsp_applied = true;
                }
                Ok(Update::Unchanged)
            }
            Command::SetSleep(sleep) => {
                self.sleep = sleep;
                self.apply_volume()
            }
            Command::Inspect => {
                if self.terminal_reported {
                    return Ok(Update::Unchanged);
                }
                let was_preparing = self.preparing;
                let prev_playing = self.last_known_playing;
                let res = self.poll_player();
                match &res {
                    Ok(Update::Completed { .. }) | Err(_) => {
                        self.terminal_reported = true;
                        self.preparing = false;
                        self.last_known_playing = Some(false);
                        wake_ui();
                    }
                    Ok(Update::Position { elapsed, playing, .. }) => {
                        self.preparing = false;
                        self.last_known_playing = Some(*playing);
                        self.freshness.record_pause_state(!*playing);
                        self.last_poll_elapsed = Some(*elapsed);
                        if was_preparing || prev_playing != Some(*playing) {
                            wake_ui();
                        }
                    }
                    Ok(Update::Preparing) => {
                        self.preparing = true;
                    }
                    _ => {}
                }
                res
            }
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
                            let bg_poll = if player.has_active_player() {
                                Some(Duration::from_millis(if player.preparing { 120 } else { 400 }))
                            } else {
                                None
                            };
                            let sleep_wait = player.sleep.map(|(_, deadline)| deadline.next_check(Instant::now()));
                            match (bg_poll, sleep_wait) {
                                (Some(a), Some(b)) => Some(a.min(b)),
                                (Some(a), None) | (None, Some(a)) => Some(a),
                                (None, None) => None,
                            }
                        };
                        let first = if let Some(timeout) = wait {
                            match input.recv_timeout(timeout) {
                                Ok(cmd) => cmd,
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    if let Some(bg_report) = player.poll_background()
                                        && output.send(bg_report).is_err()
                                    {
                                        break;
                                    }
                                    continue;
                                }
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
    proxy_url: Option<String>,
    last_pos_ms: u32,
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
    fn open(media: Media, volume: f32, speed: f32, start_at_ms: u32) -> Result<Self, String> {
        let vm = unsafe { jni::JavaVM::from_raw(ndk_context::android_context().vm().cast()) }
            .map_err(|error| error.to_string())?;
        let (url, user_agent, proxy_url) = match media {
            Media::OnlineWithHeaders(url, ua) => (url, ua, None),
            Media::Online(url) => {
                let proxy = url.starts_with("http://127.0.0.1:").then(|| url.clone());
                (url, None, proxy)
            }
            Media::File(path) => (
                path.to_str().unwrap_or("").to_owned(),
                None,
                None,
            ),
        };
        let object = {
            let mut env = vm
                .attach_current_thread()
                .map_err(|error| error.to_string())?;
            let create_res = (|| -> Result<jni::objects::GlobalRef, String> {
                let cls = load_app_class(&mut env, "app.soravibe.mobile.SoraAudioPlayer")
                    .map_err(|e| describe_jni_error(&mut env, e))?;
                let ctx = unsafe {
                    jni::objects::JObject::from_raw(ndk_context::android_context().context().cast())
                };
                let jurl = env.new_string(&url).map_err(|e| describe_jni_error(&mut env, e))?;
                let jua = match &user_agent {
                    Some(ua) => env.new_string(ua).map_err(|e| describe_jni_error(&mut env, e))?.into(),
                    None => jni::objects::JObject::null(),
                };
                let start_i = start_at_ms.min(i32::MAX as u32) as i32;
                let obj = env
                    .call_static_method(
                        &cls,
                        "create",
                        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;FFI)Lapp/soravibe/mobile/SoraAudioPlayer;",
                        &[
                            (&ctx).into(),
                            (&jurl).into(),
                            (&jua).into(),
                            volume.into(),
                            speed.into(),
                            jni::objects::JValue::Int(start_i),
                        ],
                    )
                    .and_then(|v| v.l())
                    .map_err(|e| describe_jni_error(&mut env, e))?;
                env.new_global_ref(obj)
                    .map_err(|e| describe_jni_error(&mut env, e))
            })();
            match create_res {
                Ok(obj) => obj,
                Err(err) => {
                    if let Some(purl) = &proxy_url {
                        crate::stream_proxy::cancel_url(purl);
                    }
                    return Err(err);
                }
            }
        };
        let mut player = Self {
            vm,
            object,
            proxy_url,
            last_pos_ms: start_at_ms,
            eq: None,
            bass: None,
            reverb: None,
            loudness: None,
        };
        if let Err(err) = player.check_immediate_setup_error() {
            return Err(err);
        }
        Ok(player)
    }

    fn is_async_prepare(&self) -> bool {
        true
    }

    fn last_position_ms(&self) -> u32 {
        self.last_pos_ms
    }

    fn check_immediate_setup_error(&mut self) -> Result<(), String> {
        let Ok(mut env) = self.vm.attach_current_thread() else {
            return Ok(());
        };
        let Ok(arr_obj) = env
            .call_method(&self.object, "pollSnapshot", "()[I", &[])
            .and_then(|v| v.l())
        else {
            let _ = env.exception_clear();
            return Ok(());
        };
        let arr: jni::objects::JIntArray = arr_obj.into();
        let mut vals = [0i32; 3];
        if env.get_int_array_region(&arr, 0, &mut vals).is_err() {
            let _ = env.exception_clear();
            return Ok(());
        }
        if vals[0] == 5 {
            return Err(self.read_java_error(&mut env));
        }
        Ok(())
    }

    fn read_java_error(&self, env: &mut jni::JNIEnv<'_>) -> String {
        if let Ok(obj) = env
            .call_method(&self.object, "getLastError", "()Ljava/lang/String;", &[])
            .and_then(|v| v.l())
        {
            let jstr: jni::objects::JString = obj.into();
            if let Ok(msg) = env.get_string(&jstr) {
                let text = msg.to_string_lossy().into_owned();
                if !text.trim().is_empty() {
                    return text;
                }
            }
        }
        let _ = env.exception_clear();
        "Trình phát gặp lỗi khi phát nhạc".into()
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
        env.call_method(&self.object, "setVolume", "(F)V", &[volume.into()])
            .map(|_| ())
            .map_err(|error| describe_jni_error(&mut env, error))
    }

    fn set_speed(&mut self, speed: f32) -> Result<(), String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        if env
            .call_method(&self.object, "setSpeed", "(F)V", &[speed.into()])
            .is_err()
        {
            let _ = env.exception_clear();
        }
        Ok(())
    }

    fn toggle(&mut self) -> Result<ToggleOutcome, String> {
        let mut env = self
            .vm
            .attach_current_thread()
            .map_err(|error| error.to_string())?;
        let code = env
            .call_method(&self.object, "toggle", "()I", &[])
            .and_then(|v| v.i())
            .map_err(|error| describe_jni_error(&mut env, error))?;
        match code {
            1 => Ok(ToggleOutcome::Playing(true)),
            0 => Ok(ToggleOutcome::Playing(false)),
            _ => Ok(ToggleOutcome::NeedsReopen),
        }
    }

    fn pause(&mut self) -> Result<(), String> {
        let mut env = self.vm.attach_current_thread().map_err(|error| error.to_string())?;
        env.call_method(&self.object, "pause", "()V", &[])
            .map(|_| ())
            .map_err(|error| describe_jni_error(&mut env, error))
    }

    fn seek(&mut self, elapsed: u32) -> Result<(), String> {
        self.last_pos_ms = elapsed;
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
        let arr_obj = match env
            .call_method(&self.object, "pollSnapshot", "()[I", &[])
            .and_then(|v| v.l())
        {
            Ok(obj) => obj,
            Err(_) => {
                let _ = env.exception_clear();
                return Ok(Update::Unchanged);
            }
        };
        let arr: jni::objects::JIntArray = arr_obj.into();
        let mut vals = [0i32; 3];
        if env.get_int_array_region(&arr, 0, &mut vals).is_err() {
            let _ = env.exception_clear();
            return Ok(Update::Unchanged);
        }
        let state = vals[0];
        let elapsed = vals[1].max(0) as u32;
        let duration = vals[2].max(0) as u32;
        if elapsed > 0 {
            self.last_pos_ms = elapsed;
        }
        match state {
            1 => Ok(Update::Preparing),
            2 => Ok(Update::Position {
                elapsed,
                duration,
                playing: true,
            }),
            3 => Ok(Update::Position {
                elapsed,
                duration,
                playing: false,
            }),
            4 => Ok(Update::Completed { elapsed, duration }),
            5 => Err(self.read_java_error(&mut env)),
            _ => Ok(Update::Unchanged),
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
        if let Some(purl) = &self.proxy_url {
            crate::stream_proxy::cancel_url(purl);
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
    fn open(media: Media, volume: f32, speed: f32, start_at_ms: u32) -> Result<Self, String> {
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
                if start_at_ms > 0 {
                    player.seekToTime(objc2_core_media::CMTime::with_seconds(
                        f64::from(start_at_ms) / 1000.0,
                        1000,
                    ));
                }
                player.setRate(speed);
            }
            Ok(Self {
                object: player,
                speed,
            })
        })
    }

    fn is_async_prepare(&self) -> bool {
        false
    }

    fn last_position_ms(&self) -> u32 {
        0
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

    fn toggle(&mut self) -> Result<ToggleOutcome, String> {
        unsafe {
            if self.playing() {
                self.object.pause();
                Ok(ToggleOutcome::Playing(false))
            } else {
                Self::activate_session()?;
                self.object.setRate(self.speed);
                Ok(ToggleOutcome::Playing(true))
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
    fn open(media: Media, _volume: f32, _speed: f32, _start_at_ms: u32) -> Result<Self, String> {
        let source = match media {
            Media::Online(address) | Media::OnlineWithHeaders(address, _) => address,
            Media::File(path) => path.display().to_string(),
        };
        Err(format!("Hãy thử phát trên Android hoặc iOS ({source})"))
    }

    fn is_async_prepare(&self) -> bool {
        false
    }

    fn last_position_ms(&self) -> u32 {
        0
    }

    fn apply_dsp(&mut self, _dsp: &DspConfig) {}

    fn toggle(&mut self) -> Result<ToggleOutcome, String> {
        Ok(ToggleOutcome::NeedsReopen)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesce_commands_preserves_settings_and_drops_stale_toggle_before_load() {
        let cmds = vec![
            Command::Toggle,
            Command::SetVolume(0.75),
            Command::Inspect,
            Command::Inspect,
            Command::Load(2, Media::Online("http://127.0.0.1/a.m4a".into()), 0.8, 1.0, DspConfig::default(), 1500),
            Command::Inspect,
            Command::Inspect,
        ];
        let out = coalesce_commands(cmds);
        assert_eq!(out.len(), 3);
        assert!(matches!(out[0], Command::SetVolume(_)));
        assert!(matches!(out[1], Command::Load(2, _, _, _, _, 1500)));
        assert!(matches!(out[2], Command::Inspect));
    }

    #[test]
    fn remote_command_queue_roundtrips_in_order() {
        let _ = take_remote_commands();
        if let Ok(mut guard) = REMOTE_COMMANDS.lock() {
            guard.push_back(RemoteCommand::Pause);
            guard.push_back(RemoteCommand::Next);
        }
        assert_eq!(
            take_remote_commands(),
            vec![RemoteCommand::Pause, RemoteCommand::Next]
        );
        assert!(take_remote_commands().is_empty());
    }

    #[test]
    fn player_tracks_pause_and_stream_age_for_resume_refresh() {
        let mut tracker = Player::default();
        let now = Instant::now();
        assert!(!tracker.needs_stream_refresh_on_resume(now));

        tracker.mark_stream_resolved();
        tracker.record_pause_state(true);
        assert!(!tracker.needs_stream_refresh_on_resume(now));
        let first_pause = tracker.paused_since;
        // Repeated pause notifications preserve the original pause timestamp.
        tracker.record_pause_state(true);
        assert_eq!(tracker.paused_since, first_pause);

        let after_25m = now + Duration::from_secs(25 * 60 + 1);
        assert!(tracker.needs_stream_refresh_on_resume(after_25m));

        // Unpausing clears paused_since; fresh stream no longer needs refresh.
        tracker.record_pause_state(false);
        assert!(tracker.paused_since.is_none());
        assert!(!tracker.needs_stream_refresh_on_resume(now));
        assert!(tracker.needs_stream_refresh_on_resume(after_25m));
    }
}
