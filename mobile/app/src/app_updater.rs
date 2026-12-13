use serde_json::Value;
use sora_mobile_core::updater::{
    Sha256Hasher, UpdateManifest, is_allowed_update_url, is_newer_version,
};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    sync::LazyLock,
    time::Duration,
};

const MOBILE_VERSION_URLS: &[&str] = &[
    "https://raw.githubusercontent.com/nguyenhoanthien555-collab/Spotube_released/main/mobile_version.json",
    "https://raw.githubusercontent.com/nguyenhoanthien555-collab/spotube-vibe/main/mobile_version.json",
];
const RELEASE_API_URL: &str =
    "https://api.github.com/repos/nguyenhoanthien555-collab/Spotube_released/releases/latest";

#[derive(Clone, Debug)]
pub struct UpdateCheckResult {
    #[allow(dead_code)]
    pub local_version: String,
    pub remote_version: String,
    pub has_update: bool,
    pub changelog: String,
    pub apk_url: String,
    pub ios_url: String,
    pub sha256: String,
    pub note: String,
}

fn agent() -> &'static ureq::Agent {
    static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
        ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(12)))
            .max_redirects(4)
            .build()
            .into()
    });
    &AGENT
}

pub fn local_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn check_for_updates() -> Result<UpdateCheckResult, String> {
    let current = local_version();

    for url in MOBILE_VERSION_URLS {
        let Ok(mut resp) = agent()
            .get(*url)
            .header("Cache-Control", "no-cache")
            .header("User-Agent", concat!("Sora-Mobile/", env!("CARGO_PKG_VERSION")))
            .call()
        else {
            continue;
        };
        if resp.status() != 200 {
            continue;
        }
        if let Ok(manifest) = resp.body_mut().with_config().limit(256 * 1024).read_json::<UpdateManifest>()
            && !manifest.version.trim().is_empty()
        {
            let has_update = is_newer_version(&manifest.version, current);
            return Ok(UpdateCheckResult {
                local_version: current.to_owned(),
                remote_version: manifest.version,
                has_update,
                changelog: manifest.changelog,
                apk_url: manifest.apk_url,
                ios_url: manifest.ios_url,
                sha256: manifest.sha256,
                note: if has_update {
                    "Đã có bản cập nhật mới từ GitHub.".into()
                } else {
                    format!("Bạn đang dùng bản Sora Mobile mới nhất (v{current}).")
                },
            });
        }
    }

    // Fallback: inspect latest GitHub Release on Spotube_released for an .apk asset
    match agent()
        .get(RELEASE_API_URL)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", concat!("Sora-Mobile/", env!("CARGO_PKG_VERSION")))
        .call()
    {
        Ok(mut resp) if resp.status() == 200 => {
            if let Ok(data) = resp.body_mut().with_config().limit(512 * 1024).read_json::<Value>() {
                let tag = data["tag_name"].as_str().unwrap_or("");
                let apk_url = data["assets"]
                    .as_array()
                    .and_then(|arr| {
                        arr.iter().find_map(|a| {
                            let name = a["name"].as_str()?.to_ascii_lowercase();
                            if name.ends_with(".apk") {
                                a["browser_download_url"].as_str().map(str::to_owned)
                            } else {
                                None
                            }
                        })
                    })
                    .unwrap_or_default();
                if !tag.is_empty() && !apk_url.is_empty() {
                    let has_update = is_newer_version(tag, current);
                    return Ok(UpdateCheckResult {
                        local_version: current.to_owned(),
                        remote_version: tag.trim_start_matches(['v', 'V']).to_owned(),
                        has_update,
                        changelog: data["body"].as_str().unwrap_or("").to_owned(),
                        apk_url,
                        ios_url: data["html_url"].as_str().unwrap_or("").to_owned(),
                        sha256: String::new(),
                        note: if has_update {
                            "Đã có bản cập nhật mới từ GitHub Releases.".into()
                        } else {
                            format!("Bạn đang dùng bản Sora Mobile mới nhất (v{current}).")
                        },
                    });
                }
            }
        }
        Err(ureq::Error::StatusCode(404)) | Ok(_) => {}
        Err(error) => return Err(format!("Không kiểm tra được cập nhật: {error}")),
    }

    Ok(UpdateCheckResult {
        local_version: current.to_owned(),
        remote_version: current.to_owned(),
        has_update: false,
        changelog: String::new(),
        apk_url: String::new(),
        ios_url: String::new(),
        sha256: String::new(),
        note: format!("Bạn đang dùng bản Sora Mobile mới nhất (v{current})."),
    })
}

pub fn download_apk_and_verify(
    data_dir: &Path,
    apk_url: &str,
    expected_sha256: &str,
    mut on_progress: impl FnMut(u8),
) -> Result<std::path::PathBuf, String> {
    if !is_allowed_update_url(apk_url) {
        return Err("Địa chỉ gói cập nhật không thuộc máy chủ GitHub chính thức".into());
    }
    let updates_dir = data_dir.join("updates");
    fs::create_dir_all(&updates_dir).map_err(|e| format!("Không tạo được thư mục cập nhật: {e}"))?;
    let tmp_path = updates_dir.join("Sora-update.apk.part");
    let final_path = updates_dir.join("Sora-update.apk");

    let dl_agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_recv_body(Some(Duration::from_secs(12 * 60)))
        .max_redirects(6)
        .build()
        .into();

    let mut response = dl_agent
        .get(apk_url)
        .header("User-Agent", concat!("Sora-Mobile/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("Lỗi tải gói cập nhật: {e}"))?;
    if response.status() != 200 {
        return Err(format!("Máy chủ trả mã lỗi {}", response.status()));
    }
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);

    let mut file = File::create(&tmp_path).map_err(|e| format!("Không tạo được tệp APK: {e}"))?;
    let mut reader = response.body_mut().as_reader();
    let mut buf = [0u8; 32768];
    let mut downloaded = 0u64;
    let mut hasher = Sha256Hasher::new();
    let mut magic = [0u8; 4];
    let mut magic_len = 0usize;
    let mut last_pct = 0u8;

    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Tải cập nhật bị gián đoạn: {e}"))?;
        if n == 0 {
            break;
        }
        if magic_len < 4 {
            let take = (4 - magic_len).min(n);
            magic[magic_len..magic_len + take].copy_from_slice(&buf[..take]);
            magic_len += take;
        }
        hasher.update(&buf[..n]);
        file.write_all(&buf[..n])
            .map_err(|e| format!("Lỗi ghi gói APK: {e}"))?;
        downloaded += n as u64;
        if let Some(pct_u64) = (downloaded * 100).checked_div(total) {
            let pct = pct_u64.min(100) as u8;
            if pct != last_pct {
                last_pct = pct;
                on_progress(pct);
            }
        }
    }
    file.sync_all().map_err(|e| format!("Lỗi đồng bộ tệp APK: {e}"))?;
    drop(file);

    if magic_len < 4 || &magic != b"PK\x03\x04" || downloaded < 100_000 {
        let _ = fs::remove_file(&tmp_path);
        return Err("Tệp tải về không phải gói APK hợp lệ".into());
    }

    if !hasher.matches_hex(expected_sha256) {
        let _ = fs::remove_file(&tmp_path);
        return Err("Mã kiểm tra toàn vẹn SHA-256 không khớp".into());
    }

    fs::rename(&tmp_path, &final_path).map_err(|e| format!("Không lưu được gói cập nhật: {e}"))?;
    on_progress(100);
    Ok(final_path)
}

#[cfg(target_os = "android")]
pub fn launch_installer(_apk_path: &Path) -> Result<(), String> {
    use jni::{JavaVM, objects::JObject};
    let context = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.map_err(|e| e.to_string())?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let app = unsafe { JObject::from_raw(context.context().cast()) };

    let result = (|| -> jni::errors::Result<()> {
        let uri_str = env.new_string("content://app.soravibe.mobile.updateprovider/apk")?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[(&uri_str).into()],
            )?
            .l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let mime = env.new_string("application/vnd.android.package-archive")?;
        let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])?;
        env.call_method(
            &intent,
            "setDataAndType",
            "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;",
            &[(&uri).into(), (&mime).into()],
        )?;
        let flag_grant = env
            .get_static_field("android/content/Intent", "FLAG_GRANT_READ_URI_PERMISSION", "I")?
            .i()?;
        let flag_task = env
            .get_static_field("android/content/Intent", "FLAG_ACTIVITY_NEW_TASK", "I")?
            .i()?;
        env.call_method(
            &intent,
            "addFlags",
            "(I)Landroid/content/Intent;",
            &[(flag_grant | flag_task).into()],
        )?;
        env.call_method(&app, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])?;
        Ok(())
    })();
    if result.is_err() {
        let _ = env.exception_clear();
    }
    result.map_err(|e| format!("Không mở được trình cài đặt APK: {e}"))
}

#[cfg(not(target_os = "android"))]
pub fn launch_installer(url_or_path: &Path) -> Result<(), String> {
    let _ = url_or_path;
    Err("Trình cài đặt APK trực tiếp chỉ chạy trên Android".into())
}
