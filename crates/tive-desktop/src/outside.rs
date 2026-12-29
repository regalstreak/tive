//! Tive outside of its windows: links that begin with `tive://`, which is also how
//! Shortcuts and Siri reach it, the menu of the Dock, a mark in the menu bar, the
//! start at login, and chats in Spotlight.

use futures::StreamExt as _;
#[cfg(mac)]
use futures::channel::mpsc::UnboundedSender;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::{App, Context, MenuItem, Window, WindowHandle};
use tive_core::replica::SessionRow;

use crate::keys::{NewChat, NewWindow, NextWaiting, SeeAllTabs};
use crate::prefs::Prefs;
use crate::workspace::Workspace;

/// Something asked for from outside.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Brings the window.
    Show,
    /// Goes to a chat.
    Chat(String),
    /// A new chat with this in its message box, which is never sent by itself.
    New(String),
    /// The link of another computer.
    Pair(String),
    /// The quick window.
    #[cfg_attr(not(mac), allow(dead_code))]
    Quick,
    #[cfg_attr(not(mac), allow(dead_code))]
    Quit,
}

/// More than this is no message that someone typed.
const LONGEST: usize = 8000;

/// What a link asks for. Any page can have one, so nothing here does more than show something:
/// no command, no folder, and nothing is sent.
pub fn read_link(link: &str) -> Option<Ask> {
    let rest = link.strip_prefix("tive://")?;
    let (what, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (what, more) = what.trim_end_matches('/').split_once('/').unwrap_or((what.trim_end_matches('/'), ""));
    let said = |key: &str| {
        let value = query.split('&').find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))?;
        let value = value.replace('+', " ");
        Some(percent_encoding::percent_decode_str(&value).decode_utf8_lossy().into_owned())
    };
    match what {
        "" | "show" => Some(Ask::Show),
        "chat" => {
            let is_id =
                !more.is_empty() && more.len() < 80 && more.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
            is_id.then(|| Ask::Chat(more.to_owned()))
        }
        "new" => {
            let text = said("text").unwrap_or_default();
            let text = text.chars().filter(|c| !c.is_control() || *c == '\n').take(LONGEST).collect();
            Some(Ask::New(text))
        }
        "pair" => Some(Ask::Pair(link.to_owned())),
        _ => None,
    }
}

/// Before the app runs: the system may have a link for it from the start.
pub fn hear_links(app: &gpui::Application) -> UnboundedReceiver<Ask> {
    let (send, asked) = unbounded();
    let links = send.clone();
    app.on_open_urls(move |found| {
        found.iter().filter_map(|link| read_link(link)).for_each(|ask| drop(links.unbounded_send(ask)));
    });
    #[cfg(mac)]
    ASKS.set(Some(send));
    #[cfg(not(mac))]
    drop(send);
    asked
}

#[cfg(mac)]
thread_local! {
    static ASKS: std::cell::RefCell<Option<UnboundedSender<Ask>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(mac)]
fn ask(ask: Ask) {
    ASKS.with_borrow(|asks| asks.iter().for_each(|asks| drop(asks.unbounded_send(ask.clone()))));
}

pub fn follow(mut asked: UnboundedReceiver<Ask>, cx: &mut App) {
    cx.set_dock_menu(vec![
        MenuItem::action("New Chat", NewChat),
        MenuItem::action("New Window", NewWindow),
        MenuItem::action("Next Chat That Needs You", NextWaiting),
        MenuItem::action("See All Tabs", SeeAllTabs),
    ]);
    #[cfg(mac)]
    system::hear_spotlight();
    cx.spawn(async move |cx| {
        while let Some(ask) = asked.next().await {
            cx.update(|cx| act(ask, cx));
        }
    })
    .detach();
}

fn window(cx: &App) -> Option<WindowHandle<Workspace>> {
    let front = cx.active_window().and_then(|window| window.downcast::<Workspace>());
    front.or_else(|| cx.windows().into_iter().find_map(|window| window.downcast::<Workspace>()))
}

fn act(ask: Ask, cx: &mut App) {
    match ask {
        Ask::Quit => return cx.quit(),
        Ask::Quick => return crate::quick::toggle(cx),
        _ => {}
    }
    let Some(window) = window(cx) else {
        let wanted = if let Ask::Chat(sid) = ask { Some(sid) } else { None };
        return crate::open_window(wanted, None, cx);
    };
    cx.activate(true);
    window
        .update(cx, |this, window, cx| {
            window.activate_window();
            this.asked_from_outside(ask, window, cx);
        })
        .ok();
}

impl Workspace {
    fn asked_from_outside(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            Ask::Chat(sid) => {
                let is_known = self.transcript.read(cx).replica.sessions.iter().any(|row| row.sid == sid);
                match is_known {
                    true => self.open(&sid, window, cx),
                    false => self.show_toast("There is no such chat here".into(), cx),
                }
            }
            Ask::New(text) => {
                self.new_chat(None, window, cx);
                if !text.trim().is_empty() {
                    self.compose(&text, window, cx);
                    self.show_toast("This came from outside of Tive. Read it before you send it".into(), cx);
                }
            }
            Ask::Pair(link) => self.paste_link(&link, window, cx),
            _ => {}
        }
    }

    /// The chats changed: the menu bar and Spotlight say the same.
    pub fn tell_outside(&self, cx: &Context<Self>) {
        // One window speaks for all, and only for this computer.
        if !self.is_first() || !self.is_here() {
            return;
        }
        let prefs = cx.global::<Prefs>();
        let rows = &self.transcript.read(cx).replica.sessions;
        #[cfg(mac)]
        {
            system::show_in_menu_bar(prefs.menu_bar.then(|| waiting(rows)));
            system::show_in_spotlight(prefs.spotlight.then_some(rows));
        }
        #[cfg(not(mac))]
        let _ = (prefs, waiting(rows));
    }
}

/// How many chats wait or work, and those to go to, what needs the user first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waiting {
    needs: usize,
    works: usize,
    /// Id, title, and how it stands.
    chats: Vec<(String, String, &'static str)>,
}

fn waiting(rows: &[SessionRow]) -> Waiting {
    let shown = || rows.iter().filter(|row| !row.archived && !row.muted && row.by.is_none());
    let how = |row: &SessionRow| match () {
        () if row.blocked => "needs you",
        () if row.busy => "works",
        () if row.unread => "done",
        () => "",
    };
    let mut chats: Vec<_> = shown().filter(|row| !how(row).is_empty()).collect();
    chats.sort_by_key(|row| (!row.blocked, !row.unread, -(row.mtime as i64)));
    let chats = chats.into_iter().take(9).map(|row| {
        let title: String = crate::palette::tidy_title(row.title()).chars().take(60).collect();
        (row.sid.clone(), title, how(row))
    });
    Waiting {
        needs: shown().filter(|row| row.blocked).count(),
        works: shown().filter(|row| row.busy && !row.blocked).count(),
        chats: chats.collect(),
    }
}

/// Whether Tive starts when the user logs in. None where the system has no say in it.
pub fn starts_at_login() -> Option<bool> {
    #[cfg(mac)]
    return system::starts_at_login();
    #[cfg(not(mac))]
    None
}

pub fn start_at_login(on: bool) -> Result<(), String> {
    #[cfg(mac)]
    return system::start_at_login(on);
    #[cfg(not(mac))]
    Err(format!("the system cannot do that ({on})"))
}

/// Whether there are such things here.
pub const IS_THERE: bool = cfg!(mac);

#[cfg(mac)]
mod system {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{NSApplication, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem};
    use objc2_foundation::{NSArray, NSObject, NSString, ns_string};
    use tive_core::replica::SessionRow;

    use super::{Ask, Waiting, ask};

    #[link(name = "ServiceManagement", kind = "framework")]
    unsafe extern "C" {}
    #[link(name = "CoreSpotlight", kind = "framework")]
    unsafe extern "C" {}

    define_class!(
        // SAFETY: `NSObject` has no subclassing requirements, and this has no `Drop`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        struct Chooser;

        impl Chooser {
            #[unsafe(method(chosen:))]
            fn chosen(&self, item: &NSMenuItem) {
                // SAFETY: What is there was put there below, and is a string.
                let what: Option<Retained<AnyObject>> = unsafe { msg_send![item, representedObject] };
                let Some(what) = what.and_then(|what| what.downcast::<NSString>().ok()) else { return };
                ask(match &*what.to_string() {
                    ":show" => Ask::Show,
                    ":new" => Ask::New(String::new()),
                    ":quick" => Ask::Quick,
                    ":quit" => Ask::Quit,
                    sid => Ask::Chat(sid.to_owned()),
                });
            }
        }
    );

    #[derive(Default)]
    struct Shown {
        item: Option<(Retained<NSStatusItem>, Retained<Chooser>)>,
        says: Waiting,
        /// What Spotlight has: the title of each chat.
        found: HashMap<String, String>,
        /// It was cleared, or never had any.
        is_empty: bool,
    }

    thread_local! {
        static SHOWN: RefCell<Shown> = RefCell::default();
    }

    /// The app as the system started it, which only the installed one is.
    fn is_bundled() -> bool {
        std::env::current_exe().is_ok_and(|path| path.to_string_lossy().contains(".app/Contents/"))
    }

    pub fn show_in_menu_bar(says: Option<Waiting>) {
        SHOWN.with_borrow_mut(|shown| {
            let bar = NSStatusBar::systemStatusBar();
            let Some(says) = says else {
                if let Some((item, _)) = shown.item.take() {
                    bar.removeStatusItem(&item);
                }
                return;
            };
            if shown.item.is_some() && shown.says == says {
                return;
            }
            let mtm = MainThreadMarker::new().expect("windows are drawn on the main thread");
            let (item, chooser) = shown.item.get_or_insert_with(|| {
                // As wide as what is in it.
                let item = bar.statusItemWithLength(-1.);
                // SAFETY: An object without variables of its own.
                (item, unsafe { msg_send![Chooser::alloc(mtm), init] })
            });
            if let Some(button) = item.button(mtm) {
                let name = if says.needs > 0 { "chart.bar.fill" } else { "chart.bar" };
                let label = ns_string!("Tive");
                let image =
                    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), Some(label));
                button.setImage(image.as_deref());
                let count = if says.needs > 0 { format!(" {}", says.needs) } else { String::new() };
                button.setTitle(&NSString::from_str(&count));
            }
            item.setMenu(Some(&menu(&says, chooser, mtm)));
            shown.says = says;
        });
    }

    fn menu(says: &Waiting, chooser: &Chooser, mtm: MainThreadMarker) -> Retained<NSMenu> {
        let menu = NSMenu::new(mtm);
        let add = |title: &str, what: &str| {
            let item = NSMenuItem::new(mtm);
            item.setTitle(&NSString::from_str(title));
            // SAFETY: The chooser has this method, and lives as long as the item in the bar.
            unsafe {
                item.setAction(Some(sel!(chosen:)));
                item.setTarget(Some(chooser));
                item.setRepresentedObject(Some(&NSString::from_str(what)));
            }
            menu.addItem(&item);
        };
        let head = NSMenuItem::new(mtm);
        head.setTitle(&NSString::from_str(&match (says.needs, says.works) {
            (0, 0) => "Nothing needs you".to_owned(),
            (0, works) => format!("{works} at work"),
            (needs, 0) => format!("{needs} need you"),
            (needs, works) => format!("{needs} need you, {works} at work"),
        }));
        head.setEnabled(false);
        menu.addItem(&head);
        says.chats.iter().for_each(|(sid, title, how)| add(&format!("{title}  ({how})"), sid));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("New Chat", ":new");
        add("Quick Window", ":quick");
        add("Open Tive", ":show");
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("Quit Tive", ":quit");
        menu
    }

    fn login_service() -> Option<Retained<AnyObject>> {
        let class = AnyClass::get(c"SMAppService").filter(|_| is_bundled())?;
        // SAFETY: It takes nothing and gives the service of this app, since macOS 13.
        unsafe { msg_send![class, mainAppService] }
    }

    pub fn starts_at_login() -> Option<bool> {
        let service = login_service()?;
        // SAFETY: A number, of which 1 is “enabled”.
        let status: isize = unsafe { msg_send![&*service, status] };
        Some(status == 1)
    }

    pub fn start_at_login(on: bool) -> Result<(), String> {
        let service = login_service().ok_or("only the installed app can start at login")?;
        let mut error: *mut AnyObject = std::ptr::null_mut();
        // SAFETY: Both take where to put an error, and say whether it went well.
        let done: Bool = unsafe {
            match on {
                true => msg_send![&*service, registerAndReturnError: &mut error],
                false => msg_send![&*service, unregisterAndReturnError: &mut error],
            }
        };
        if done.as_bool() { Ok(()) } else { Err("the system did not allow it; see Login Items in its settings".into()) }
    }

    const DOMAIN: &str = "chats";

    /// Only titles, and only on this computer: Spotlight keeps them in a list of its own.
    pub fn show_in_spotlight(rows: Option<&Vec<SessionRow>>) {
        let Some(class) = AnyClass::get(c"CSSearchableIndex").filter(|_| is_bundled()) else { return };
        SHOWN.with_borrow_mut(|shown| {
            // SAFETY: Class and instance methods with the types that they are declared with.
            let index: Option<Retained<AnyObject>> = unsafe { msg_send![class, defaultSearchableIndex] };
            let Some(index) = index else { return };
            let none: *const AnyObject = std::ptr::null();
            let Some(rows) = rows else {
                if !std::mem::replace(&mut shown.is_empty, true) {
                    shown.found.clear();
                    let domains = NSArray::from_retained_slice(&[NSString::from_str(DOMAIN)]);
                    // SAFETY: As above; nobody has to hear that it is done.
                    unsafe {
                        let _: () = msg_send![&*index, deleteSearchableItemsWithDomainIdentifiers: &*domains, completionHandler: none];
                    }
                }
                return;
            };
            let named = rows.iter().filter(|row| !row.archived && (row.name.is_some() || row.preview.is_some()));
            let now: HashMap<_, _> =
                named.map(|row| (row.sid.clone(), crate::palette::tidy_title(row.title()))).collect();
            let gone: Vec<_> =
                shown.found.keys().filter(|sid| !now.contains_key(*sid)).map(|sid| NSString::from_str(sid)).collect();
            let new = now.iter().filter(|(sid, title)| shown.found.get(*sid) != Some(title));
            let new: Vec<_> = new.filter_map(|(sid, title)| searchable(sid, title)).collect();
            // SAFETY: As above.
            unsafe {
                if !gone.is_empty() {
                    let gone = NSArray::from_retained_slice(&gone);
                    let _: () = msg_send![&*index, deleteSearchableItemsWithIdentifiers: &*gone, completionHandler: none];
                }
                if !new.is_empty() {
                    let new = NSArray::from_retained_slice(&new);
                    let _: () = msg_send![&*index, indexSearchableItems: &*new, completionHandler: none];
                }
            }
            (shown.found, shown.is_empty) = (now, false);
        });
    }

    fn searchable(sid: &str, title: &str) -> Option<Retained<AnyObject>> {
        let (about, item) = (AnyClass::get(c"CSSearchableItemAttributeSet")?, AnyClass::get(c"CSSearchableItem")?);
        let text = NSString::from_str;
        // SAFETY: Allocated and then initialized by the initializers that they are declared with.
        unsafe {
            let about: objc2::rc::Allocated<AnyObject> = msg_send![about, alloc];
            let about: Retained<AnyObject> = msg_send![about, initWithItemContentType: &*text("public.text")];
            let _: () = msg_send![&*about, setTitle: &*text(title)];
            let _: () = msg_send![&*about, setContentDescription: &*text("Chat in Tive")];
            let item: objc2::rc::Allocated<AnyObject> = msg_send![item, alloc];
            Some(
                msg_send![item, initWithUniqueIdentifier: &*text(sid), domainIdentifier: &*text(DOMAIN), attributeSet: &*about],
            )
        }
    }

    /// What was found there and chosen comes to the delegate of the app, which is GPUI's and
    /// knows no such thing: it learns it here.
    pub fn hear_spotlight() {
        extern "C-unwind" fn goes_on(
            _: *mut AnyObject,
            _: Sel,
            _: *mut AnyObject,
            activity: *mut AnyObject,
            _: *mut AnyObject,
        ) -> Bool {
            // SAFETY: The system passes an activity that lives as long as this call.
            let sid = unsafe {
                let Some(activity) = activity.as_ref() else { return Bool::NO };
                let info: Option<Retained<AnyObject>> = msg_send![activity, userInfo];
                // The value of `CSSearchableItemActivityIdentifier`.
                let key = NSString::from_str("kCSSearchableItemActivityIdentifier");
                let sid: Option<Retained<AnyObject>> = info.and_then(|info| msg_send![&*info, objectForKey: &*key]);
                sid.and_then(|sid| sid.downcast::<NSString>().ok())
            };
            let Some(sid) = sid else { return Bool::NO };
            ask(Ask::Chat(sid.to_string()));
            Bool::YES
        }
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else { return };
        // SAFETY: The function has the signature that its types say, and stays for good.
        unsafe {
            let object: &AnyObject = (*delegate).as_ref();
            let class = std::ptr::from_ref(object.class()).cast_mut();
            let run: Imp = std::mem::transmute(
                goes_on
                    as extern "C-unwind" fn(
                        *mut AnyObject,
                        Sel,
                        *mut AnyObject,
                        *mut AnyObject,
                        *mut AnyObject,
                    ) -> Bool,
            );
            let types = c"B@:@@@?";
            objc2::ffi::class_addMethod(
                class,
                sel!(application:continueUserActivity:restorationHandler:),
                run,
                types.as_ptr(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_only_show_things() {
        assert_eq!(read_link("tive://"), Some(Ask::Show));
        assert_eq!(read_link("tive://chat/1a2b-3c"), Some(Ask::Chat("1a2b-3c".into())));
        assert_eq!(read_link("tive://new?text=fix+the%20login%0Anow%07"), Some(Ask::New("fix the login\nnow".into())));
        assert_eq!(read_link("tive://new/"), Some(Ask::New(String::new())));
        assert!(matches!(read_link("tive://pair?bridge=a&code=b"), Some(Ask::Pair(_))));
        for link in ["tive://run?command=rm", "tive://chat/../x", "tive://chat/", "https://tive", "tive://action/new"] {
            assert_eq!(read_link(link), None, "{link}");
        }
    }

    #[test]
    fn what_needs_the_user_comes_first() {
        let row = |sid: &str, blocked, busy, unread| SessionRow {
            sid: sid.into(),
            name: Some(sid.into()),
            blocked,
            busy,
            unread,
            ..Default::default()
        };
        let mut quiet = row("quiet", true, true, false);
        quiet.muted = true;
        let rows = [
            row("idle", false, false, false),
            row("works", false, true, false),
            row("done", false, false, true),
            row("asks", true, true, false),
            quiet,
        ];
        let says = waiting(&rows);
        assert_eq!((says.needs, says.works), (1, 1));
        assert_eq!(says.chats.iter().map(|(sid, ..)| &**sid).collect::<Vec<_>>(), ["asks", "done", "works"]);
    }
}
