use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, Mutex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceOutboundSignal {
    pub to_uid: String,
    pub session_id: String,
    pub kind: String,
    pub sdp: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VoiceEngineEvent {
    pub active: bool,
    pub speaking: bool,
    pub remote_speaking: bool,
    pub status: String,
}

static OUTBOUND_SIGNALS: LazyLock<Mutex<VecDeque<VoiceOutboundSignal>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static ENGINE_EVENTS: LazyLock<Mutex<VecDeque<VoiceEngineEvent>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));
static WAKE_CALLBACK: LazyLock<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>> =
    LazyLock::new(|| Mutex::new(None));

pub fn set_wake_callback(cb: impl Fn() + Send + Sync + 'static) {
    if let Ok(mut guard) = WAKE_CALLBACK.lock() {
        *guard = Some(Arc::new(cb));
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn wake_ui() {
    if let Ok(guard) = WAKE_CALLBACK.lock()
        && let Some(cb) = guard.as_ref().cloned()
    {
        drop(guard);
        cb();
    }
}

pub fn take_outbound_signals() -> Vec<VoiceOutboundSignal> {
    let Ok(mut guard) = OUTBOUND_SIGNALS.lock() else {
        return Vec::new();
    };
    guard.drain(..).collect()
}

pub fn take_engine_events() -> Vec<VoiceEngineEvent> {
    let Ok(mut guard) = ENGINE_EVENTS.lock() else {
        return Vec::new();
    };
    guard.drain(..).collect()
}

#[cfg(target_os = "android")]
mod imp {
    use jni::{
        JNIEnv, JavaVM,
        objects::{JClass, JObject},
        sys::jboolean,
    };

    fn load_voice_class<'a>(env: &mut JNIEnv<'a>) -> jni::errors::Result<JClass<'a>> {
        let ctx = unsafe { JObject::from_raw(ndk_context::android_context().context().cast()) };
        let loader = env
            .call_method(&ctx, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
            .l()?;
        let jname = env.new_string("app.soravibe.mobile.SoraVoiceEngine")?;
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

    fn with_env(f: impl FnOnce(&mut JNIEnv<'_>, JClass<'_>, JObject<'_>) -> jni::errors::Result<()>) {
        let android_ctx = ndk_context::android_context();
        let Ok(vm) = (unsafe { JavaVM::from_raw(android_ctx.vm().cast()) }) else {
            return;
        };
        let Ok(mut env) = vm.attach_current_thread() else {
            return;
        };
        let Ok(cls) = load_voice_class(&mut env) else {
            return;
        };
        let ctx = unsafe { JObject::from_raw(android_ctx.context().cast()) };
        let _ = f(&mut env, cls, ctx);
    }

    pub fn join(my_uid: &str, session_id: &str, muted: bool, deafened: bool, voice_volume: f32) {
        with_env(|env, cls, ctx| {
            let j_uid = env.new_string(my_uid)?;
            let j_sid = env.new_string(session_id)?;
            env.call_static_method(
                cls,
                "join",
                "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;ZZF)V",
                &[
                    (&ctx).into(),
                    (&j_uid).into(),
                    (&j_sid).into(),
                    jboolean::from(muted).into(),
                    jboolean::from(deafened).into(),
                    voice_volume.into(),
                ],
            )?;
            Ok(())
        });
    }

    pub fn leave() {
        with_env(|env, cls, ctx| {
            env.call_static_method(cls, "leave", "(Landroid/content/Context;)V", &[(&ctx).into()])?;
            Ok(())
        });
    }

    pub fn set_muted(muted: bool) {
        with_env(|env, cls, _ctx| {
            env.call_static_method(cls, "setMuted", "(Z)V", &[jboolean::from(muted).into()])?;
            Ok(())
        });
    }

    pub fn set_deafened(deafened: bool) {
        with_env(|env, cls, _ctx| {
            env.call_static_method(
                cls,
                "setDeafened",
                "(Z)V",
                &[jboolean::from(deafened).into()],
            )?;
            Ok(())
        });
    }

    #[allow(dead_code)]
    pub fn set_voice_volume(volume: f32) {
        with_env(|env, cls, _ctx| {
            env.call_static_method(cls, "setVoiceVolume", "(F)V", &[volume.into()])?;
            Ok(())
        });
    }

    pub fn sync_peers_and_signals(peers_json: &str, signals_json: &str) {
        with_env(|env, cls, _ctx| {
            let j_peers = env.new_string(peers_json)?;
            let j_sigs = env.new_string(signals_json)?;
            env.call_static_method(
                cls,
                "syncPeersAndSignals",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[(&j_peers).into(), (&j_sigs).into()],
            )?;
            Ok(())
        });
    }

    pub fn open_app_settings() {
        with_env(|env, cls, ctx| {
            env.call_static_method(
                cls,
                "openAppSettings",
                "(Landroid/content/Context;)V",
                &[(&ctx).into()],
            )?;
            Ok(())
        });
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    #[allow(dead_code)]
    pub fn join(_my_uid: &str, _session_id: &str, _muted: bool, _deafened: bool, _voice_volume: f32) {}
    #[allow(dead_code)]
    pub fn leave() {}
    #[allow(dead_code)]
    pub fn set_muted(_muted: bool) {}
    #[allow(dead_code)]
    pub fn set_deafened(_deafened: bool) {}
    #[allow(dead_code)]
    pub fn set_voice_volume(_volume: f32) {}
    #[allow(dead_code)]
    pub fn sync_peers_and_signals(_peers_json: &str, _signals_json: &str) {}
    #[allow(dead_code)]
    pub fn open_app_settings() {
        #[cfg(target_os = "windows")]
        {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", "ms-settings:privacy-microphone"])
                .spawn();
        }
    }
}

pub use imp::{join, leave, open_app_settings, set_deafened, set_muted, sync_peers_and_signals};

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_SoraVoiceEngine_onNativeSignal(
    mut env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    to_uid: jni::objects::JString<'_>,
    session_id: jni::objects::JString<'_>,
    kind: jni::objects::JString<'_>,
    sdp: jni::objects::JString<'_>,
) {
    let get = |env: &mut jni::JNIEnv<'_>, s: jni::objects::JString<'_>| -> String {
        env.get_string(&s).map(|js| js.into()).unwrap_or_default()
    };
    let sig = VoiceOutboundSignal {
        to_uid: get(&mut env, to_uid),
        session_id: get(&mut env, session_id),
        kind: get(&mut env, kind),
        sdp: get(&mut env, sdp),
    };
    if !sig.to_uid.is_empty() && !sig.sdp.is_empty()
        && let Ok(mut guard) = OUTBOUND_SIGNALS.lock()
    {
        guard.push_back(sig);
        drop(guard);
        wake_ui();
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_SoraVoiceEngine_onNativeVoiceState(
    mut env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    active: jni::sys::jboolean,
    speaking: jni::sys::jboolean,
    remote_speaking: jni::sys::jboolean,
    status_msg: jni::objects::JString<'_>,
) {
    let status: String = env
        .get_string(&status_msg)
        .map(|js| js.into())
        .unwrap_or_default();
    if let Ok(mut guard) = ENGINE_EVENTS.lock() {
        guard.push_back(VoiceEngineEvent {
            active: active != 0,
            speaking: speaking != 0,
            remote_speaking: remote_speaking != 0,
            status,
        });
        drop(guard);
        wake_ui();
    }
}
