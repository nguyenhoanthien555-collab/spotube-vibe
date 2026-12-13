use super::{SelectedAudio, Selection, finish, publish};
use jni::{
    JNIEnv, JavaVM,
    objects::{JClass, JObject, JString, JValue},
};
use std::{fs::File, io, os::fd::FromRawFd};

pub(super) fn open() -> io::Result<()> {
    let context = ndk_context::android_context();
    // android-activity provides the application context for the lifetime of the running app.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) }.map_err(io::Error::other)?;
    let mut env = vm.attach_current_thread().map_err(io::Error::other)?;
    let application = unsafe { JObject::from_raw(context.context().cast()) };
    let result = (|| -> jni::errors::Result<()> {
        let intent = env.new_object("android/content/Intent", "()V", &[])?;
        let package = env.new_string("app.soravibe.mobile")?;
        let importer = env.new_string("app.soravibe.mobile.ImportAudioActivity")?;
        env.call_method(
            &intent,
            "setClassName",
            "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
            &[JValue::Object(&package), JValue::Object(&importer)],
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
pub extern "system" fn Java_app_soravibe_mobile_ImportAudioActivity_receive(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    descriptor: i32,
    name: JString<'_>,
    mime: JString<'_>,
    title: JString<'_>,
    artist: JString<'_>,
    album: JString<'_>,
    milliseconds: i64,
    bytes: i64,
) {
    if descriptor < 0 {
        publish(Selection::Unreadable);
        return;
    }
    // Java detached the descriptor from its ParcelFileDescriptor and transferred ownership.
    let file = unsafe { File::from_raw_fd(descriptor) };
    let mut string = |value: JString<'_>| {
        if value.is_null() {
            String::new()
        } else {
            env.get_string(&value)
                .map(|value| value.into())
                .unwrap_or_default()
        }
    };
    publish(Selection::File(SelectedAudio {
        file,
        name: string(name),
        mime: string(mime),
        title: string(title),
        artist: string(artist),
        album: string(album),
        duration: u32::try_from(milliseconds / 1000).unwrap_or(0),
        size: (bytes > 0).then_some(bytes as u64),
    }));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_soravibe_mobile_ImportAudioActivity_complete(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) {
    finish();
}
