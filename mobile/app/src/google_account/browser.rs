use std::{io, sync::Mutex};
use url::Url;

#[cfg(target_os = "ios")]
mod ios;

pub enum BrowserReturn {
    #[cfg(any(target_os = "android", target_os = "ios"))]
    Code(String),
    #[cfg(target_os = "ios")]
    Cancelled,
}

static RETURN: Mutex<Option<BrowserReturn>> = Mutex::new(None);

pub fn open_browser(url: &Url) -> io::Result<()> {
    let _ = take_browser_return();
    #[cfg(target_os = "ios")]
    return ios::open(url);

    #[cfg(not(target_os = "ios"))]
    webbrowser::open(url.as_str())
}

pub fn take_browser_return() -> Option<BrowserReturn> {
    RETURN.lock().ok()?.take()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn receive_url(raw_url: &str) {
    let Ok(url) = Url::parse(raw_url) else {
        return;
    };
    if url.scheme() != "app.soravibe.mobile"
        || url.host_str() != Some("google")
        || url.path() != "/return"
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return;
    }
    let mut query = url.query_pairs();
    if let Some((key, code)) = query.next()
        && key == "confirmation"
        && query.next().is_none()
        && code.len() == 12
        && code.bytes().all(|b| b.is_ascii_hexdigit())
        && let Ok(mut result) = RETURN.lock()
    {
        *result = Some(BrowserReturn::Code(code.into_owned()));
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_GoogleReturnActivity_receive(
    mut env: jni::JNIEnv<'_>,
    _activity: jni::objects::JClass<'_>,
    url: jni::objects::JString<'_>,
) {
    if let Ok(url) = env.get_string(&url) {
        receive_url(&url.to_string_lossy());
    }
}
