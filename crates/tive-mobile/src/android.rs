//! The door as Kotlin sees it: `app.tive.Native`.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use jni::JNIEnv;
use jni::objects::{JClass, JObject, JString, JValue};
use jni::sys::jstring;

use crate::App;

static APP: OnceLock<Arc<App>> = OnceLock::new();

/// Starts the core. `listener` has `onUpdates(String)`, called on any thread.
#[unsafe(no_mangle)]
pub extern "system" fn Java_app_tive_Native_start<'a>(
    mut env: JNIEnv<'a>,
    _: JClass<'a>,
    context: JObject<'a>,
    folder: JString<'a>,
    name: JString<'a>,
    listener: JObject<'a>,
) {
    let started = (|| -> jni::errors::Result<()> {
        if APP.get().is_some() {
            return Ok(());
        }
        let folder: String = env.get_string(&folder)?.into();
        let name: String = env.get_string(&name)?.into();
        let vm = env.get_java_vm()?;
        let context = env.new_global_ref(context)?;
        // SAFETY: Both pointers are what the function asks for, and the context
        // is never released: it lives as long as the process.
        unsafe {
            iroh_dns::install_android_jni_context(
                vm.get_java_vm_pointer().cast::<c_void>(),
                context.as_obj().as_raw().cast::<c_void>(),
            );
        }
        std::mem::forget(context);
        let listener = env.new_global_ref(listener)?;
        let app = App::start(PathBuf::from(folder), name, move |updates| {
            let Ok(mut env) = vm.attach_current_thread_permanently() else { return };
            // This thread never returns to Java, which would free the strings.
            let told = env.with_local_frame(4, |env| -> jni::errors::Result<()> {
                let updates = env.new_string(updates)?;
                env.call_method(&listener, "onUpdates", "(Ljava/lang/String;)V", &[JValue::Object(&updates)])?;
                Ok(())
            });
            if told.is_err() {
                env.exception_describe().ok();
                env.exception_clear().ok();
            }
        });
        APP.set(app).ok();
        Ok(())
    })();
    if let Err(error) = started {
        env.throw_new("java/lang/IllegalStateException", error.to_string()).ok();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_app_tive_Native_call<'a>(mut env: JNIEnv<'a>, _: JClass<'a>, call: JString<'a>) -> jstring {
    let call = env.get_string(&call).map(String::from).unwrap_or_default();
    let answer = APP.get().map_or_else(|| "null".into(), |app| app.call(&call));
    env.new_string(answer).map_or(std::ptr::null_mut(), |answer| answer.into_raw())
}
