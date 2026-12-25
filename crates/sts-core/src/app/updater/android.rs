//! Android installs an app only by itself: it shows the user its own question. `Update.java` hands the file over.

use crate::t;
use std::path::Path;

#[cfg(not(target_os = "android"))]
pub fn install(_: &Path) -> Result<(), String> {
    Err(t!("This package is for another system.").into())
}

#[cfg(target_os = "android")]
pub fn install(file: &Path) -> Result<(), String> {
    use crate::android::{class, with_app};
    use jni::objects::{JString, JValue};
    use jni::{jni_sig, jni_str};
    let name = crate::desk::file_name(file);
    // Not the page: this is another thread than the one that may use it
    let answer = with_app(|env, app| {
        let ours = class(env, app, jni_str!("com.steelscontrol.sts.Update"))?;
        let name = env.new_string(&name)?;
        let sig = jni_sig!("(Landroid/content/Context;Ljava/lang/String;)Ljava/lang/String;");
        let said = env.call_static_method(&ours, jni_str!("install"), sig, &[JValue::from(app), (&name).into()])?.l()?;
        env.cast_local::<JString>(said)?.try_to_string(env)
    });
    match answer.as_deref() {
        Ok("") => Ok(()),
        Ok("signature") => {
            Err(t!("The new version is signed with another key than this one, so Android refuses it. Remove the app once and install the new one by hand; its settings are lost with it.").into())
        }
        Ok(why) => Err(t!("Android did not take the file: {}", why)),
        Err(e) => Err(t!("Android did not take the file: {}", e)),
    }
}
