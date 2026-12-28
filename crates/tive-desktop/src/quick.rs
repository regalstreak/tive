//! The quick window: a small Tive over whatever app is in front, brought and
//! put away by one key that works everywhere. The system itself listens for that
//! key (`RegisterEventHotKey`), which needs no permission and hears no other.

use gpui::{App, Bounds, Global, Keystroke, WindowHandle, WindowKind, point, px, size};

use crate::prefs::Prefs;
use crate::workspace::Workspace;

const WIDTH: f32 = 760.;
const HEIGHT: f32 = 560.;

#[derive(Default)]
pub struct Quick {
    window: Option<WindowHandle<Workspace>>,
}

impl Global for Quick {}

/// Registers the key of the settings, instead of the one before. Says if it cannot be had.
pub fn listen(cx: &mut App) -> Result<(), String> {
    if !cx.has_global::<Quick>() {
        cx.set_global(Quick::default());
        #[cfg(mac)]
        {
            let (send, mut pressed) = futures::channel::mpsc::unbounded();
            system::on_press(move || drop(send.unbounded_send(())));
            cx.spawn(async move |cx| {
                use futures::StreamExt as _;
                while pressed.next().await.is_some() {
                    cx.update(toggle);
                }
            })
            .detach();
        }
    }
    let keys = cx.global::<Prefs>().quick_key.clone();
    #[cfg(mac)]
    {
        if keys.is_empty() {
            system::forget();
            return Ok(());
        }
        let keystroke = Keystroke::parse_with_os(&keys, crate::keys::HERE).map_err(|_| "that is no key".to_owned())?;
        system::register(&keystroke)
    }
    #[cfg(not(mac))]
    {
        let _ = keys;
        Ok(())
    }
}

/// Whether there is such a window here.
pub const IS_THERE: bool = cfg!(mac);

/// Takes a key for it. Without ⌘, ⌃ or ⌥ it would be gone in every other app.
pub fn assign(keystroke: &Keystroke, cx: &mut App) -> Result<(), String> {
    let held = keystroke.modifiers;
    if !(held.platform || held.control || held.alt) {
        return Err("Use ⌘, ⌃ or ⌥ with a key".into());
    }
    let before = cx.global::<Prefs>().quick_key.clone();
    let keys = keystroke.unparse(crate::keys::HERE);
    Prefs::change(cx, |prefs| prefs.quick_key = keys);
    listen(cx).inspect_err(|_| {
        Prefs::change(cx, |prefs| prefs.quick_key = before);
        listen(cx).ok();
    })
}

pub fn clear(cx: &mut App) {
    Prefs::change(cx, |prefs| prefs.quick_key.clear());
    listen(cx).ok();
}

/// Brings it, or puts it away if it is in front.
pub fn toggle(cx: &mut App) {
    let known = cx.global::<Quick>().window;
    let in_front = known.and_then(|handle| handle.update(cx, |_, window, _| window.is_window_active()).ok());
    match (known, in_front) {
        (Some(handle), Some(true)) => {
            handle.update(cx, |_, window, _| window.remove_window()).ok();
            cx.global_mut::<Quick>().window = None;
            // The app that was in front before gets the keyboard back.
            if cx
                .windows()
                .iter()
                .all(|window| window.update(cx, |_, window, _| !window.is_window_active()).unwrap_or(true))
            {
                cx.hide();
            }
        }
        (Some(handle), Some(false)) => {
            cx.activate(true);
            handle.update(cx, |_, window, _| window.activate_window()).ok();
        }
        _ => open(cx),
    }
}

fn open(cx: &mut App) {
    let screen = cx.primary_display().map(|display| display.bounds());
    let mut bounds = Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx);
    if let Some(screen) = screen {
        // A little above the middle, where one looks first.
        bounds.origin = point(bounds.origin.x, screen.origin.y + (screen.size.height - px(HEIGHT)) * 0.3);
    }
    cx.activate(true);
    crate::open_window_as(None, None, Some((bounds, WindowKind::PopUp)), cx, |handle, cx| {
        cx.global_mut::<Quick>().window = Some(handle);
    });
}

#[cfg(mac)]
mod system {
    use std::cell::RefCell;
    use std::ffi::c_void;

    use gpui::Keystroke;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Id {
        signature: u32,
        id: u32,
    }

    #[repr(C)]
    struct Kind {
        class: u32,
        kind: u32,
    }

    type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn GetApplicationEventTarget() -> *mut c_void;
        fn InstallEventHandler(
            target: *mut c_void,
            handler: Handler,
            count: usize,
            kinds: *const Kind,
            data: *mut c_void,
            made: *mut *mut c_void,
        ) -> i32;
        fn RegisterEventHotKey(
            key: u32,
            held: u32,
            id: Id,
            target: *mut c_void,
            options: u32,
            made: *mut *mut c_void,
        ) -> i32;
        fn UnregisterEventHotKey(key: *mut c_void) -> i32;
    }

    thread_local! {
        static PRESSED: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
        static KEY: RefCell<Option<*mut c_void>> = const { RefCell::new(None) };
    }

    extern "C" fn pressed(_: *mut c_void, _: *mut c_void, _: *mut c_void) -> i32 {
        PRESSED.with_borrow(|pressed| pressed.iter().for_each(|pressed| pressed()));
        0
    }

    /// Once, on the main thread, which is where the system calls it.
    pub fn on_press(run: impl Fn() + 'static) {
        PRESSED.set(Some(Box::new(run)));
        // `keyb`, and that it was pressed.
        let kind = Kind { class: 0x6b65_7962, kind: 5 };
        // SAFETY: the handler is a function that stays, and gets no data of ours.
        unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                pressed,
                1,
                &kind,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
        }
    }

    pub fn forget() {
        if let Some(key) = KEY.take() {
            // SAFETY: it was made by `RegisterEventHotKey`, and is let go of once.
            unsafe { UnregisterEventHotKey(key) };
        }
    }

    pub fn register(keystroke: &Keystroke) -> Result<(), String> {
        forget();
        let key = code(&keystroke.key).ok_or_else(|| format!("“{}” does not work everywhere", keystroke.key))?;
        let held = keystroke.modifiers;
        let held = [(held.platform, 1 << 8), (held.shift, 1 << 9), (held.alt, 1 << 11), (held.control, 1 << 12)];
        let held = held.into_iter().filter(|(is_held, _)| *is_held).fold(0, |all, (_, bit)| all | bit);
        let mut made = std::ptr::null_mut();
        let id = Id { signature: 0x5469_7665, id: 1 };
        // SAFETY: `made` lives until it returns, and is only used if that went well.
        let failed = unsafe { RegisterEventHotKey(key, held, id, GetApplicationEventTarget(), 0, &mut made) };
        if failed != 0 || made.is_null() {
            return Err("Another app has that key already".into());
        }
        KEY.set(Some(made));
        Ok(())
    }

    /// Where a key is, as the system counts them. Those with letters are where a US keyboard has them.
    pub fn code(key: &str) -> Option<u32> {
        const KEYS: [(&str, u32); 66] = [
            ("a", 0),
            ("s", 1),
            ("d", 2),
            ("f", 3),
            ("h", 4),
            ("g", 5),
            ("z", 6),
            ("x", 7),
            ("c", 8),
            ("v", 9),
            ("b", 11),
            ("q", 12),
            ("w", 13),
            ("e", 14),
            ("r", 15),
            ("y", 16),
            ("t", 17),
            ("1", 18),
            ("2", 19),
            ("3", 20),
            ("4", 21),
            ("6", 22),
            ("5", 23),
            ("=", 24),
            ("9", 25),
            ("7", 26),
            ("-", 27),
            ("8", 28),
            ("0", 29),
            ("]", 30),
            ("o", 31),
            ("u", 32),
            ("[", 33),
            ("i", 34),
            ("p", 35),
            ("enter", 36),
            ("l", 37),
            ("j", 38),
            ("'", 39),
            ("k", 40),
            (";", 41),
            ("\\", 42),
            (",", 43),
            ("/", 44),
            ("n", 45),
            ("m", 46),
            (".", 47),
            ("tab", 48),
            ("space", 49),
            ("`", 50),
            ("f1", 122),
            ("f2", 120),
            ("f3", 99),
            ("f4", 118),
            ("f5", 96),
            ("f6", 97),
            ("f7", 98),
            ("f8", 100),
            ("f9", 101),
            ("f10", 109),
            ("f11", 103),
            ("f12", 111),
            ("left", 123),
            ("right", 124),
            ("down", 125),
            ("up", 126),
        ];
        KEYS.iter().find(|(name, _)| *name == key).map(|(_, code)| *code)
    }
}

#[cfg(all(test, mac))]
mod tests {
    #[test]
    fn keys_are_where_the_system_has_them() {
        assert_eq!(
            (super::system::code("space"), super::system::code("a"), super::system::code("f12")),
            (Some(49), Some(0), Some(111))
        );
        assert_eq!(super::system::code("no key"), None);
    }
}
