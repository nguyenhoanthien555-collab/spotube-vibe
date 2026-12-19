use std::sync::{Arc, LazyLock, Mutex};

type BackHandler = Arc<dyn Fn() -> bool + Send + Sync>;

static BACK_HANDLER: LazyLock<Mutex<Option<BackHandler>>> = LazyLock::new(|| Mutex::new(None));

pub fn set_back_handler(handler: impl Fn() -> bool + Send + Sync + 'static) {
    if let Ok(mut guard) = BACK_HANDLER.lock() {
        *guard = Some(Arc::new(handler));
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn dispatch_back() -> bool {
    let handler = BACK_HANDLER
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    match handler {
        Some(cb) => cb(),
        None => false,
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_SoraMainActivity_nativeOnBackPressed(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
) -> jni::sys::jboolean {
    if dispatch_back() { 1 } else { 0 }
}
