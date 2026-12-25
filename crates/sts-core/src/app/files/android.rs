//! Android hides the files of other apps, a downloaded cutting file included, until the user allows it.
//! There is no question on the screen for "all files": the user switches it on in the settings of the phone.

use crate::android::{call, with_app};
use jni::objects::{JObject, JValue};
use jni::{Env, jni_sig, jni_str};
use std::io;

/// Android 11, the first one with "all files".
const ALL_FILES: i32 = 30;

fn version(env: &mut Env) -> jni::errors::Result<i32> {
    env.get_static_field(jni_str!("android/os/Build$VERSION"), jni_str!("SDK_INT"), jni_sig!("I"))?.i()
}

pub fn allowed() -> bool {
    let answer = with_app(|env, app| {
        if version(env)? >= ALL_FILES {
            return env.call_static_method(jni_str!("android/os/Environment"), jni_str!("isExternalStorageManager"), jni_sig!("()Z"), &[])?.z();
        }
        let name = env.new_string("android.permission.READ_EXTERNAL_STORAGE")?;
        Ok(call!(env, app, "checkSelfPermission", "(Ljava/lang/String;)I", &name)?.i()? == 0)
    });
    answer.unwrap_or_else(|e| {
        log::warn!("file access: {e}");
        true // unknown: the list shows what it can read
    })
}

/// Opens this app's page in the settings of the phone; the answer shows in `allowed`.
pub fn ask() -> io::Result<()> {
    with_app(|env, app| {
        let page = if version(env)? >= ALL_FILES { "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION" } else { "android.settings.APPLICATION_DETAILS_SETTINGS" };
        let package = call!(env, app, "getPackageName", "()Ljava/lang/String;")?.l()?;
        let (page, scheme) = (env.new_string(page)?, env.new_string("package")?);
        let sig = jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Landroid/net/Uri;");
        let fragment = JObject::null();
        let args = [JValue::from(&scheme), JValue::from(&package), JValue::from(&fragment)];
        let uri = env.call_static_method(jni_str!("android/net/Uri"), jni_str!("fromParts"), sig, &args)?.l()?;
        let intent = env.new_object(jni_str!("android/content/Intent"), jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"), &[JValue::from(&page), JValue::from(&uri)])?;
        const FLAG_ACTIVITY_NEW_TASK: i32 = 0x1000_0000;
        call!(env, &intent, "addFlags", "(I)Landroid/content/Intent;", FLAG_ACTIVITY_NEW_TASK)?;
        call!(env, app, "startActivity", "(Landroid/content/Intent;)V", &intent)?;
        Ok(())
    })
}
