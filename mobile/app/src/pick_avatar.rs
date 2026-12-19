use std::sync::{Arc, LazyLock, Mutex};

type AvatarPickedCallback = Arc<dyn Fn(String) + Send + Sync>;

static ON_PICKED: LazyLock<Mutex<Option<AvatarPickedCallback>>> =
    LazyLock::new(|| Mutex::new(None));

pub fn set_callback(cb: impl Fn(String) + Send + Sync + 'static) {
    if let Ok(mut guard) = ON_PICKED.lock() {
        *guard = Some(Arc::new(cb));
    }
}

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn deliver(data_uri: String) {
    let cb = ON_PICKED
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned());
    if let Some(cb) = cb {
        cb(data_uri);
    }
}

#[cfg(target_os = "android")]
mod imp {
    use jni::{
        JavaVM,
        objects::{JClass, JObject, JString, JValue},
    };
    use std::io;

    pub fn open() -> io::Result<()> {
        let context = ndk_context::android_context();
        let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.map_err(io::Error::other)?;
        let mut env = vm.attach_current_thread().map_err(io::Error::other)?;
        let application = unsafe { JObject::from_raw(context.context().cast()) };
        let result = (|| -> jni::errors::Result<()> {
            let intent = env.new_object("android/content/Intent", "()V", &[])?;
            let package = env.new_string("app.soravibe.mobile")?;
            let target = env.new_string("app.soravibe.mobile.PickAvatarActivity")?;
            env.call_method(
                &intent,
                "setClassName",
                "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                &[JValue::Object(&package), JValue::Object(&target)],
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

    #[unsafe(no_mangle)]
    pub extern "system" fn Java_app_soravibe_mobile_PickAvatarActivity_nativeOnAvatarPicked(
        mut env: jni::JNIEnv<'_>,
        _class: JClass<'_>,
        data_uri: JString<'_>,
    ) {
        let value: String = if data_uri.is_null() {
            String::new()
        } else {
            env.get_string(&data_uri).map(|s| s.into()).unwrap_or_default()
        };
        super::deliver(value);
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::io;
    use std::process::Command;

    pub fn open() -> io::Result<()> {
        // Desktop fallback using built-in Windows Forms + System.Drawing (zero extra crates).
        std::thread::spawn(|| {
            let ps_script = r#"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$dlg = New-Object System.Windows.Forms.OpenFileDialog
$dlg.Filter = "Images|*.png;*.jpg;*.jpeg;*.webp;*.bmp"
if ($dlg.ShowDialog() -ne [System.Windows.Forms.DialogResult]::OK) { exit 0 }
$src = [System.Drawing.Image]::FromFile($dlg.FileName)
try {
  $side = [Math]::Min($src.Width, $src.Height)
  $x = [int](($src.Width - $side) / 2)
  $y = [int](($src.Height - $side) / 2)
  $bmp = New-Object System.Drawing.Bitmap 128, 128
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
  $g.DrawImage($src, (New-Object System.Drawing.Rectangle 0,0,128,128), (New-Object System.Drawing.Rectangle $x,$y,$side,$side), [System.Drawing.GraphicsUnit]::Pixel)
  $g.Dispose()
  $codec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' } | Select-Object -First 1
  foreach ($q in @(82, 68, 55, 42)) {
    $ep = New-Object System.Drawing.Imaging.EncoderParameters 1
    $ep.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, [long]$q)
    $ms = New-Object System.IO.MemoryStream
    $bmp.Save($ms, $codec, $ep)
    $uri = "data:image/jpeg;base64," + [Convert]::ToBase64String($ms.ToArray())
    $ms.Dispose()
    if ($uri.Length -le 15500) { Write-Output $uri; break }
  }
  $bmp.Dispose()
} finally {
  $src.Dispose()
}
"#;
            let output = Command::new("powershell")
                .args(["-NoProfile", "-STA", "-Command", ps_script])
                .output();
            let picked = output
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
                .unwrap_or_default();
            if picked.starts_with("data:image/jpeg;base64,") {
                super::deliver(picked);
            }
        });
        Ok(())
    }
}

#[cfg(not(any(target_os = "android", target_os = "windows")))]
mod imp {
    use std::io;
    pub fn open() -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Avatar picker not implemented on this platform",
        ))
    }
}

pub use imp::open;
