use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io,
    path::Path,
    sync::{LazyLock, Mutex, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};

const YTM_ORIGIN: &str = "https://music.youtube.com";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct YtmSession {
    pub cookies: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub handle: String,
}

impl YtmSession {
    pub fn read(path: &Path) -> io::Result<Option<Self>> {
        match File::open(path) {
            Ok(file) => Ok(serde_json::from_reader(file)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(path: &Path, session: Option<&Self>) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        serde_json::to_writer(file.as_file_mut(), &session)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub enum LoginReturn {
    Cookies(String),
    Invalid,
    Cancelled,
}

static ACTIVE_SESSION: LazyLock<RwLock<Option<YtmSession>>> = LazyLock::new(|| RwLock::new(None));
static LOGIN_RETURN: Mutex<Option<LoginReturn>> = Mutex::new(None);

pub fn set_active(session: Option<YtmSession>) {
    if let Ok(mut guard) = ACTIVE_SESSION.write() {
        *guard = session.filter(|s| extract_sapisid(&s.cookies).is_some());
    }
}

pub fn active() -> Option<YtmSession> {
    ACTIVE_SESSION.read().ok().and_then(|guard| guard.clone())
}

pub fn is_authenticated() -> bool {
    ACTIVE_SESSION
        .read()
        .ok()
        .is_some_and(|guard| guard.as_ref().is_some_and(|s| extract_sapisid(&s.cookies).is_some()))
}

pub fn auth_headers() -> Option<(String, String)> {
    let session = active()?;
    let sapisid = extract_sapisid(&session.cookies)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let auth = sapisid_hash(&sapisid, ts, YTM_ORIGIN);
    Some((session.cookies, auth))
}

pub fn take_login_return() -> Option<LoginReturn> {
    LOGIN_RETURN.lock().ok()?.take()
}

pub fn extract_sapisid(cookie_header: &str) -> Option<String> {
    let mut fallback = None;
    for part in cookie_header.split(';') {
        let trimmed = part.trim();
        let Some((name, value)) = trimmed.split_once('=') else {
            continue;
        };
        let key = name.trim();
        let val = value.trim();
        if val.is_empty() {
            continue;
        }
        if key == "__Secure-3PAPISID" {
            return Some(val.to_owned());
        }
        if key == "SAPISID" {
            fallback = Some(val.to_owned());
        }
    }
    fallback
}

/// Accepts raw cookie string, HTTP `Cookie:` header, `cURL` command (`-H 'cookie: ...'` or `-b '...'`),
/// or `ytmusic_session.json` (`{"cookies":"..."}` / `{"cookie":"..."}`) and extracts a clean cookie header.
pub fn parse_session_input(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('\u{feff}');
    if trimmed.is_empty() {
        return None;
    }

    // 1. JSON format (e.g. Sora PC's data/ytmusic_session.json or {"cookie": "..."})
    if trimmed.starts_with('{')
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed)
    {
        for key in ["cookies", "cookie", "Cookie"] {
            if let Some(s) = val.get(key).and_then(serde_json::Value::as_str)
                && let Some(clean) = finalize_cookie_candidate(s)
            {
                return Some(clean);
            }
        }
    }

    // Normalize line continuations used in DevTools "Copy as cURL" (bash `\` and cmd `^`)
    let normalized = trimmed
        .replace("\\\r\n", " ")
        .replace("\\\n", " ")
        .replace("^\r\n", " ")
        .replace("^\n", " ");

    // 2. Scan quoted cURL arguments or header lines for `-b` / `--cookie` or `cookie:`
    if let Some(found) = extract_from_curl_or_headers(&normalized) {
        return Some(found);
    }

    // 3. Single-line `Cookie: ...` prefix or plain cookie string
    finalize_cookie_candidate(trimmed)
}

fn extract_from_curl_or_headers(text: &str) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    for needle in ["cookie:", "cookie :"] {
        let mut search_from = 0;
        while let Some(pos) = lower[search_from..].find(needle) {
            let abs = search_from + pos + needle.len();
            let rest = text[abs..].trim_start();
            // Bound either to the closing quote (if cURL `-H 'cookie: ...'`) or end of line.
            let candidate = take_until_header_end(text, abs);
            if let Some(clean) = finalize_cookie_candidate(candidate) {
                return Some(clean);
            }
            if rest.is_empty() || abs >= text.len() {
                break;
            }
            search_from = abs;
        }
    }

    for flag in [" -b ", "\t-b ", "--cookie "] {
        if let Some(pos) = text.find(flag) {
            let after = text[pos + flag.len()..].trim_start();
            if let Some(clean) = extract_quoted_or_line(after).and_then(finalize_cookie_candidate) {
                return Some(clean);
            }
        }
    }
    None
}

fn take_until_header_end(full: &str, value_start: usize) -> &str {
    // Check character immediately before `cookie:` to see if wrapped in single/double quotes (cURL `-H '...'`)
    let prefix = full[..value_start].trim_end();
    let quote_char = prefix
        .rfind(|c: char| matches!(c, '\'' | '"'))
        .and_then(|q_idx| {
            let between = &prefix[q_idx + 1..];
            between.to_ascii_lowercase().starts_with("cookie").then(|| prefix.as_bytes()[q_idx] as char)
        });
    let rest = &full[value_start..];
    if let Some(q) = quote_char {
        rest.split(q).next().unwrap_or(rest)
    } else {
        rest.lines().next().unwrap_or(rest)
    }
}

fn extract_quoted_or_line(s: &str) -> Option<&str> {
    let s = s.trim_start();
    if let Some(inner) = s.strip_prefix('\'') {
        return Some(inner.split('\'').next().unwrap_or(inner));
    }
    if let Some(inner) = s.strip_prefix('"') {
        return Some(inner.split('"').next().unwrap_or(inner));
    }
    s.lines().next()
}

fn finalize_cookie_candidate(raw: &str) -> Option<String> {
    let mut cleaned = raw.trim().replace(['\r', '\n'], "");
    loop {
        let trimmed = cleaned.trim();
        let next = if trimmed.len() >= 2
            && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
                || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
        {
            trimmed[1..trimmed.len() - 1].to_owned()
        } else if let Some((k, v)) = trimmed.split_once(':')
            && k.trim().eq_ignore_ascii_case("cookie")
        {
            v.trim().to_owned()
        } else {
            break;
        };
        cleaned = next;
    }
    let cleaned = cleaned.trim().to_owned();
    if cleaned.len() > 64 * 1024 || extract_sapisid(&cleaned).is_none() {
        return None;
    }
    Some(cleaned)
}

pub fn sapisid_hash(sapisid: &str, timestamp: u64, origin: &str) -> String {
    let payload = format!("{timestamp} {sapisid} {origin}");
    let digest = sha1_hex(payload.as_bytes());
    format!("SAPISIDHASH {timestamp}_{digest}")
}

/// Pure-Rust RFC 3174 SHA-1 hex digest (40 lowercase hex chars) avoiding new crate dependencies.
pub fn sha1_hex(input: &[u8]) -> String {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(input.len() + 72);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    format!("{h0:08x}{h1:08x}{h2:08x}{h3:08x}{h4:08x}")
}

#[cfg(target_os = "android")]
pub fn open_login() -> io::Result<()> {
    use jni::{
        JavaVM,
        objects::{JObject, JValue},
    };
    let _ = take_login_return();
    let context = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.map_err(io::Error::other)?;
    let mut env = vm.attach_current_thread().map_err(io::Error::other)?;
    let application = unsafe { JObject::from_raw(context.context().cast()) };
    let result = (|| -> jni::errors::Result<()> {
        let intent = env.new_object("android/content/Intent", "()V", &[])?;
        let package = env.new_string("app.soravibe.mobile")?;
        let activity = env.new_string("app.soravibe.mobile.ImportSessionActivity")?;
        env.call_method(
            &intent,
            "setClassName",
            "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&package), JValue::Object(&activity)],
        )?;
        let flag = env
            .get_static_field("android/content/Intent", "FLAG_ACTIVITY_NEW_TASK", "I")?
            .i()?;
        env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[JValue::Int(flag)],
        )?;
        env.call_method(
            application,
            "startActivity",
            "(Landroid/content/Intent;)V",
            &[JValue::Object(&intent)],
        )?;
        Ok(())
    })();
    if result.is_err() {
        let _ = env.exception_clear();
    }
    result.map_err(io::Error::other)
}

#[cfg(not(target_os = "android"))]
pub fn open_login() -> io::Result<()> {
    let _ = take_login_return();
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Chọn tệp hỗ trợ trên Android; hãy dùng mục Dán cookie",
    ))
}

pub fn clear_webview_cookies() {}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_ImportSessionActivity_onSessionText(
    mut env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    content: jni::objects::JString<'_>,
) {
    if let Ok(text) = env.get_string(&content) {
        let raw: String = text.into();
        let next = match parse_session_input(&raw) {
            Some(cookies) => LoginReturn::Cookies(cookies),
            None => LoginReturn::Invalid,
        };
        if let Ok(mut guard) = LOGIN_RETURN.lock() {
            *guard = Some(next);
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_ImportSessionActivity_onCancelled(
    _env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
) {
    if let Ok(mut guard) = LOGIN_RETURN.lock() {
        *guard = Some(LoginReturn::Cancelled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_rfc3174_vectors() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn extracts_sapisid_and_builds_hash_header() {
        let cookies = "VISITOR_INFO1_LIVE=xyz; SAPISID=old_val; __Secure-3PAPISID=secret_sapi; PREF=tz=Asia.Ho_Chi_Minh";
        assert_eq!(extract_sapisid(cookies).as_deref(), Some("secret_sapi"));

        let fallback_only = "SAPISID=only_sapi; SID=123";
        assert_eq!(extract_sapisid(fallback_only).as_deref(), Some("only_sapi"));
        assert_eq!(extract_sapisid("SID=123; PREF=1"), None);

        let header = sapisid_hash("secret_sapi", 1_700_000_000, YTM_ORIGIN);
        assert!(header.starts_with("SAPISIDHASH 1700000000_"));
        assert_eq!(header.len(), "SAPISIDHASH 1700000000_".len() + 40);
    }

    #[test]
    fn parses_json_curl_header_and_raw_cookies() {
        let json_input = r#"{"cookies":"SID=abc; __Secure-3PAPISID=sapi_json","savedAt":1700000000}"#;
        assert_eq!(
            parse_session_input(json_input).as_deref(),
            Some("SID=abc; __Secure-3PAPISID=sapi_json")
        );

        let curl_bash = "curl 'https://music.youtube.com/' \\\n  -H 'accept: */*' \\\n  -H 'cookie: PREF=tz=Asia; SAPISID=sapi_curl; SID=xyz'";
        assert_eq!(
            parse_session_input(curl_bash).as_deref(),
            Some("PREF=tz=Asia; SAPISID=sapi_curl; SID=xyz")
        );

        let curl_b = "curl https://music.youtube.com/ -b \"__Secure-3PAPISID=sapi_flag; SID=1\"";
        assert_eq!(
            parse_session_input(curl_b).as_deref(),
            Some("__Secure-3PAPISID=sapi_flag; SID=1")
        );

        let header_line = "Cookie: SID=123; SAPISID=sapi_hdr\n";
        assert_eq!(
            parse_session_input(header_line).as_deref(),
            Some("SID=123; SAPISID=sapi_hdr")
        );

        let plain = "  SAPISID=plain_sapi; VISITOR_INFO1_LIVE=v  ";
        assert_eq!(
            parse_session_input(plain).as_deref(),
            Some("SAPISID=plain_sapi; VISITOR_INFO1_LIVE=v")
        );

        assert_eq!(parse_session_input("{\"cookies\":\"SID=no_sapi\"}"), None);
        assert_eq!(parse_session_input("hello world"), None);
    }
}
