//! The door as Swift sees it: `apps/ios/Core/tive.h`.

use std::ffi::{CStr, CString, c_char};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use crate::App;

static APP: OnceLock<Arc<App>> = OnceLock::new();

/// # Safety
/// `text` is null, or ends with a zero byte.
unsafe fn read(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: Up to whoever calls.
    unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

/// Starts the core. `told` gets a JSON array of what changed, on any thread, and
/// may keep it only for as long as the call lasts.
///
/// # Safety
/// Both texts end with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tive_start(folder: *const c_char, name: *const c_char, told: extern "C" fn(*const c_char)) {
    // SAFETY: Up to whoever calls.
    let (folder, name) = unsafe { (PathBuf::from(read(folder)), read(name)) };
    APP.get_or_init(|| {
        App::start(folder, name, move |updates| {
            // JSON has no zero bytes in it.
            if let Ok(updates) = CString::new(updates) {
                told(updates.as_ptr());
            }
        })
    });
}

/// What the user did. The answer goes back to [`tive_free`].
///
/// # Safety
/// `call` ends with a zero byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tive_call(call: *const c_char) -> *mut c_char {
    // SAFETY: Up to whoever calls.
    let call = unsafe { read(call) };
    let answer = APP.get().map_or_else(|| "null".into(), |app| app.call(&call));
    CString::new(answer).unwrap_or_default().into_raw()
}

/// # Safety
/// `answer` is one of [`tive_call`], and not freed before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tive_free(answer: *mut c_char) {
    if !answer.is_null() {
        // SAFETY: It was made by `into_raw`, above.
        drop(unsafe { CString::from_raw(answer) });
    }
}
