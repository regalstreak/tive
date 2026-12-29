//! What macOS lets this program do, and with it all agents and what runs in
//! terminals, as macOS asks about whoever started them. Looking asks nobody anything.

use serde_json::{Value, json};

/// Each with whether it is allowed; nothing if nobody was asked yet. Empty elsewhere than on a Mac.
pub fn all() -> Vec<(&'static str, Option<bool>)> {
    #[cfg(target_os = "macos")]
    return mac::all();
    #[cfg(not(target_os = "macos"))]
    Vec::new()
}

pub fn wire(id: &Value) -> Value {
    let all: Vec<_> = all().into_iter().map(|(what, allowed)| json!({"what": what, "allowed": allowed})).collect();
    json!({"type": "permits", "id": id, "permits": all})
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CStr, c_void};

    use objc2::runtime::AnyClass;
    use objc2_foundation::NSString;

    pub fn all() -> Vec<(&'static str, Option<bool>)> {
        // Each is Some(false) if refused, and if nobody asked: macOS does not tell which it was.
        let is = |framework: &CStr, name: &CStr| {
            let function = find(framework, name)?;
            // SAFETY: both functions that are asked for below take nothing and return a C bool.
            Some(unsafe { std::mem::transmute::<*mut c_void, extern "C" fn() -> bool>(function) }())
        };
        let accessibility = is(APPLICATION_SERVICES, c"AXIsProcessTrusted");
        let screen = is(CORE_GRAPHICS, c"CGPreflightScreenCaptureAccess");
        vec![
            ("files", crate::servers::may_read_all()),
            ("accessibility", accessibility),
            ("screen", screen),
            ("microphone", media("soun")),
            ("camera", media("vide")),
        ]
    }

    const APPLICATION_SERVICES: &CStr = c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices";
    const CORE_GRAPHICS: &CStr = c"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics";
    const AV_FOUNDATION: &CStr = c"/System/Library/Frameworks/AVFoundation.framework/AVFoundation";

    /// Loaded only when somebody looks, as the bridge needs none of them otherwise.
    fn load(framework: &CStr) -> Option<*mut c_void> {
        // SAFETY: a path of the system's own, which ends in a zero.
        let library = unsafe { libc::dlopen(framework.as_ptr(), libc::RTLD_LAZY) };
        (!library.is_null()).then_some(library)
    }

    fn find(framework: &CStr, name: &CStr) -> Option<*mut c_void> {
        // SAFETY: the library was just loaded and is never let go of.
        let function = unsafe { libc::dlsym(load(framework)?, name.as_ptr()) };
        (!function.is_null()).then_some(function)
    }

    fn media(kind: &str) -> Option<bool> {
        load(AV_FOUNDATION)?;
        let devices = AnyClass::get(c"AVCaptureDevice")?;
        let kind = NSString::from_str(kind);
        // SAFETY: a method of that class which takes a string and returns an NSInteger.
        let status: isize = unsafe { objc2::msg_send![devices, authorizationStatusForMediaType: &*kind] };
        match status {
            0 => None,
            status => Some(status == 3),
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn all_are_known_without_asking() {
        let all = super::all();
        assert_eq!(all.len(), 5);
        assert!(all.iter().take(3).all(|(_, allowed)| allowed.is_some()), "{all:?}");
    }
}
