//! Real AppKit views around the GPUI canvas.
//!
//! Glass refracts whatever lies below it, and GPUI paints a window as a single
//! surface. So the composer is an AppKit view *above* that surface, holding a
//! real `NSTextView`: messages bend beneath it, and input methods, dictation
//! and spell checking come from the system. The sidebar is glass *below* the
//! surface, seen through its transparent parts.

use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;

use block2::RcBlock;
use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Bounds, NativeView, Pixels, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityAnnouncementKey, NSAccessibilityAnnouncementRequestedNotification,
    NSAccessibilityPostNotificationWithUserInfo, NSAppearance, NSApplication, NSApplicationActivationPolicy,
    NSAutoresizingMaskOptions, NSButton, NSCellImagePosition, NSColor, NSCursor, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventType, NSFont, NSGlassEffectView, NSGlassEffectViewStyle, NSHapticFeedbackManager,
    NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer, NSImage, NSImageView,
    NSPasteboard, NSScrollView, NSScroller, NSStandardKeyBindingResponding, NSTextDelegate, NSTextField,
    NSTextInputClient, NSTextView, NSTextViewDelegate, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView, NSWindowOrderingMode, NSWorkspace,
};
use objc2_foundation::{NSData, NSNotification, NSObject, NSPoint, NSRange, NSRect, NSSize, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

const RADIUS: f64 = 24.;
/// One line of text with the controls beside it.
const MIN_HEIGHT: f64 = 48.;
/// Room for the controls below text that needs more than that line.
const BAR: f64 = 42.;
const MAX_HEIGHT: f64 = 320.;
const FONT_SIZE: f64 = 14.;
const BUTTON: f64 = 32.;
const PLUS: f64 = 28.;

/// Has the system send what is typed to GPUI. It does not do so by itself when
/// something of ours is clicked while a view of the system has the keyboard.
pub fn take_keyboard(window: &gpui::Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // SAFETY: The handle points to the live view of an open window.
    let canvas: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    if let Some(window) = canvas.window() {
        window.makeFirstResponder(Some(canvas));
    }
}

/// The system moves a window by whatever is at its top, also by a tab there. While the mouse is
/// over something that can be dragged by itself, the window stays.
pub fn hold_window(window: &Window, stays: bool) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // SAFETY: The handle points to the live view of an open window.
    let canvas: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    if let Some(window) = canvas.window() {
        window.setMovable(!stays);
    }
}

/// Gives text views of the system their keys before anything else gets them.
///
/// The system offers arrows, and whatever is held with ⌘, to all of a window
/// first. GPUI's view then takes them for itself, although it does not have the
/// keyboard: arrows went nowhere, and ⌘A selected the chat.
pub fn text_views_go_first() {
    let handler = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: The system passes an event that lives as long as this call.
        let taken = types_into_text_view(unsafe { event.as_ref() });
        if taken { std::ptr::null_mut() } else { event.as_ptr() }
    });
    // SAFETY: The block returns the event it was given, or nothing.
    let monitor = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &handler) };
    // For as long as the app runs.
    std::mem::forget(monitor);
}

/// Keys of the file that begin with one that text views know, such as ⌃B, have to
/// get past them. What was pressed of several in a row, and when.
#[derive(Default)]
struct KeysFirst {
    file: crate::key_file::KeyFile,
    pressed: Vec<gpui::Keystroke>,
    last: Option<std::time::Instant>,
}

thread_local! {
    static KEYS_FIRST: std::cell::RefCell<KeysFirst> = std::cell::RefCell::default();
}

pub fn keys_first(file: crate::key_file::KeyFile) {
    KEYS_FIRST.set(KeysFirst { file, ..KeysFirst::default() });
}

/// As the file writes it.
fn keystroke_of(event: &NSEvent) -> Option<gpui::Keystroke> {
    let flags = event.modifierFlags();
    let has = |flag| flags.contains(flag);
    let named = match event.keyCode() {
        36 => Some("enter"),
        48 => Some("tab"),
        49 => Some("space"),
        51 => Some("backspace"),
        53 => Some("escape"),
        115 => Some("home"),
        116 => Some("pageup"),
        117 => Some("delete"),
        119 => Some("end"),
        121 => Some("pagedown"),
        123 => Some("left"),
        124 => Some("right"),
        125 => Some("down"),
        126 => Some("up"),
        _ => None,
    };
    let typed = || event.charactersIgnoringModifiers().map(|key| key.to_string());
    let typed = named.map(str::to_owned).or_else(typed).filter(|key| !key.is_empty())?;
    let key = typed.to_lowercase();
    // `%` is written without the shift that it takes.
    let shift = has(NSEventModifierFlags::Shift) && (named.is_some() || key != typed);
    let modifiers = gpui::Modifiers {
        control: has(NSEventModifierFlags::Control),
        alt: has(NSEventModifierFlags::Option),
        shift,
        platform: has(NSEventModifierFlags::Command),
        function: false,
    };
    Some(gpui::Keystroke { modifiers, key, key_char: None })
}

/// Whether this key goes past the text view, as it is one of several in a row.
fn goes_first(event: &NSEvent) -> bool {
    let Some(key) = keystroke_of(event) else { return false };
    KEYS_FIRST.with_borrow_mut(|first| {
        // As long as the window waits for the next one.
        if first.last.is_some_and(|last| last.elapsed() > std::time::Duration::from_secs(1)) {
            first.pressed.clear();
        }
        let was_waiting = !first.pressed.is_empty();
        first.pressed.push(key);
        let begins = first.file.begins(&first.pressed);
        if !begins {
            first.pressed.clear();
        }
        first.last = Some(std::time::Instant::now());
        begins || was_waiting
    })
}

/// The view of a window that is GPUI's.
fn text_canvas(window: &objc2_app_kit::NSWindow) -> Option<Retained<NSView>> {
    fn find(view: &NSView) -> Option<Retained<NSView>> {
        if view.class().name().to_bytes().starts_with(b"GPUIView") {
            return Some(view.retain());
        }
        view.subviews().iter().find_map(|view| find(&view))
    }
    find(&*window.contentView()?)
}

fn types_into_text_view(event: &NSEvent) -> bool {
    let mtm = main_thread();
    let Some(window) = event.window(mtm).or_else(|| NSApplication::sharedApplication(mtm).keyWindow()) else {
        return false;
    };
    let Some(responder) = window.firstResponder() else { return false };
    let Some(text) = responder.downcast_ref::<NSTextView>() else { return false };
    if goes_first(event)
        && let Some(canvas) = text_canvas(&window)
    {
        canvas.keyDown(event);
        return true;
    }
    let flags = event.modifierFlags();
    let [command, option, control, shift] = [
        NSEventModifierFlags::Command,
        NSEventModifierFlags::Option,
        NSEventModifierFlags::Control,
        NSEventModifierFlags::Shift,
    ]
    .map(|flag| flags.contains(flag));
    match event.keyCode() {
        // Backspace, home, page up, delete, end, page down and the arrows.
        // With ⌥⌘, arrows go to another chat, and ⌃ belongs to the system.
        51 | 115..=117 | 119 | 121 | 123..=126 if !(control || command && option) => {
            text.keyDown(event);
            return true;
        }
        _ => {}
    }
    if !command || option || control {
        return false;
    }
    let key = event.charactersIgnoringModifiers().map(|key| key.to_string().to_lowercase());
    if key.as_deref() == Some("z")
        && let Some(manager) = text.undoManager()
    {
        if shift {
            manager.redo()
        } else {
            manager.undo()
        }
        return true;
    }
    if shift {
        return false;
    }
    let has_selection = text.selectedRange().length > 0;
    // SAFETY: These take who asked for it, which may be nobody.
    unsafe {
        // What has nothing to act on here may mean what is selected in the chat.
        match key.as_deref() {
            Some("a") if !text.string().is_empty() => text.selectAll(None),
            Some("c") if has_selection => text.copy(None),
            Some("x") if has_selection => text.cut(None),
            Some("v") => text.paste(None),
            _ => return false,
        }
    }
    true
}

/// Lets go of what is selected in a text view of the system, now that something
/// of ours is being selected: copying means that.
pub fn deselect(window: &gpui::Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
    // SAFETY: The handle points to the live view of an open window.
    let canvas: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let responder = canvas.window().and_then(|window| window.firstResponder());
    if let Some(text) = responder.as_ref().and_then(|responder| responder.downcast_ref::<NSTextView>()) {
        let range = text.selectedRange();
        text.setSelectedRange(NSRange::new(range.location + range.length, 0));
    }
}

pub enum ComposerEvent {
    Changed,
    Send(String),
    Stop,
    /// The text took the keyboard.
    Focused,
    /// A key for the menu open above the composer.
    Menu(MenuKey),
    /// Paste was pressed with something other than text on the clipboard.
    PasteFiles,
    /// Tab, to whatever comes next; or with shift, before.
    Leave {
        back: bool,
    },
    Control(Control),
}

#[derive(Clone, Copy, PartialEq)]
pub enum MenuKey {
    Up,
    Down,
    Choose,
    Complete,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Control {
    Add,
    Model,
    Thinking,
    Access,
    Voice,
}

/// Asks for the microphone if nobody has yet. Says why it cannot be had.
pub fn microphone_refused() -> Option<&'static str> {
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
    // For tests, which bring a voice of their own.
    if std::env::var_os("TIVE_MIC").is_some() {
        return None;
    }
    // SAFETY: A constant of the framework.
    let audio = unsafe { AVMediaTypeAudio }?;
    // SAFETY: It takes any media type.
    let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) };
    match status {
        AVAuthorizationStatus::Authorized => None,
        AVAuthorizationStatus::NotDetermined => {
            let answered = block2::RcBlock::new(|_: objc2::runtime::Bool| {});
            // SAFETY: The block may be called from anywhere, as it does nothing.
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &answered) };
            Some("Allow the microphone for Tive, then press it again")
        }
        _ => Some("Tive may not use the microphone. Allow it in System Settings, Privacy & Security, Microphone"),
    }
}

/// Whether the system was told to use less power.
pub fn saves_power() -> bool {
    objc2_foundation::NSProcessInfo::processInfo().isLowPowerModeEnabled()
}

pub fn main_thread() -> MainThreadMarker {
    MainThreadMarker::new().expect("GPUI runs views on the main thread")
}

/// A glass surface, or the closest material on systems before macOS 26.
fn glass(
    mtm: MainThreadMarker,
    radius: f64,
    behind_window: bool,
) -> (Retained<NSView>, Option<Retained<NSGlassEffectView>>) {
    if AnyClass::get(c"NSGlassEffectView").is_some() {
        let view = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), NSRect::ZERO);
        view.setCornerRadius(radius);
        return (view.clone().into_super(), Some(view));
    }
    let material = if behind_window { NSVisualEffectMaterial::Sidebar } else { NSVisualEffectMaterial::Popover };
    let view = blurred(mtm, material, behind_window);
    view.setWantsLayer(true);
    if let Some(layer) = view.layer() {
        // SAFETY: `CALayer` has these properties.
        unsafe {
            let _: () = msg_send![&layer, setCornerRadius: radius];
            let _: () = msg_send![&layer, setMasksToBounds: true];
        }
    }
    (view.into_super(), None)
}

fn blurred(
    mtm: MainThreadMarker,
    material: NSVisualEffectMaterial,
    behind_window: bool,
) -> Retained<NSVisualEffectView> {
    let view = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), NSRect::ZERO);
    view.setMaterial(material);
    view.setBlendingMode(if behind_window {
        NSVisualEffectBlendingMode::BehindWindow
    } else {
        NSVisualEffectBlendingMode::WithinWindow
    });
    view.setState(NSVisualEffectState::FollowsWindowActiveState);
    view
}

/// For tests: a window that whoever is working cannot click, and that is
/// neither in the Dock nor among the apps to switch to.
pub fn stay_out_of_the_way(window: &Window) {
    let app = NSApplication::sharedApplication(main_thread());
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    if let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        // SAFETY: GPUI's view lives as long as the window it was asked for.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        if let Some(window) = view.window() {
            window.setIgnoresMouseEvents(true);
        }
    }
}

/// Glass drawn beneath GPUI's content, for use as an element. `blur` is `none`, `little`,
/// `usual` or `strong`: how much is left to see of what is behind the window.
pub fn sidebar_glass(blur: &str, window: &mut Window, cx: &mut App) -> Option<NativeView> {
    let view = match blur {
        // Then the window itself is seen through.
        "none" => return None,
        "strong" => {
            let view = blurred(main_thread(), NSVisualEffectMaterial::UnderWindowBackground, true);
            // The same when another window is in front, or it would turn gray.
            view.setState(NSVisualEffectState::Active);
            view.into_super()
        }
        _ => {
            let (view, glass) = glass(main_thread(), 0., true);
            if let Some(glass) = glass.filter(|_| blur == "little") {
                glass.setStyle(NSGlassEffectViewStyle::Clear);
            }
            view
        }
    };
    // SAFETY: The view is new, so it has no superview, and nothing else keeps it.
    unsafe { NativeView::new(NonNull::from(&*view).cast(), window, cx) }.ok()
}

define_class!(
    // SAFETY: `NSTextView` allows subclassing, and this has no `Drop`.
    #[unsafe(super(NSTextView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = UnboundedSender<ComposerEvent>]
    struct ComposerText;

    impl ComposerText {
        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            self.ivars().unbounded_send(ComposerEvent::Focused).ok();
            // SAFETY: Overrides a method with this signature.
            unsafe { msg_send![super(self), becomeFirstResponder] }
        }

        /// To the system, return with shift is the same as return, which sends.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let flags = event.modifierFlags();
            let alone = !flags.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Control);
            let is_return = matches!(event.keyCode(), 36 | 76) && flags.contains(NSEventModifierFlags::Shift);
            // An input method that is in the middle of a word has a use for it.
            if is_return && alone && !self.hasMarkedText() {
                // SAFETY: Takes who asked for it, which may be nobody.
                return unsafe { self.insertNewlineIgnoringFieldEditor(None) };
            }
            // SAFETY: Overrides a method with this signature.
            unsafe { msg_send![super(self), keyDown: event] }
        }

        /// The box grows with what is typed, one frame later. Text that went up before that
        /// would come down again with it, at each new line.
        #[unsafe(method(scrollRangeToVisible:))]
        fn scroll_range_to_visible(&self, range: NSRange) {
            // SAFETY: Both belong to this view and are only used here, on the main thread.
            let text_system = unsafe { self.layoutManager().zip(self.textContainer()) };
            let high = text_system.map_or(0., |(layout, container)| {
                layout.ensureLayoutForTextContainer(&container);
                layout.usedRectForTextContainer(&container).size.height
            });
            if high + 14. + BAR > MAX_HEIGHT {
                // SAFETY: Overrides a method with this signature.
                unsafe { msg_send![super(self), scrollRangeToVisible: range] }
            }
        }

        /// A click that brings the window to the front already counts.
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _: Option<&NSEvent>) -> bool {
            true
        }

        /// It may have had the keyboard all along, while something of ours was
        /// clicked: then becoming the first responder does not tell.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if let Some(window) = self.window() {
                window.makeFirstResponder(Some(self));
            }
            self.ivars().unbounded_send(ComposerEvent::Focused).ok();
            // SAFETY: Overrides a method with this signature.
            unsafe { msg_send![super(self), mouseDown: event] }
        }

        #[unsafe(method(paste:))]
        fn paste(&self, sender: Option<&AnyObject>) {
            let types = NSPasteboard::generalPasteboard().types();
            let has = |kind: &str| types.as_ref().is_some_and(|t| t.containsObject(&NSString::from_str(kind)));
            if has("public.file-url") || !has("public.utf8-plain-text") {
                self.ivars().unbounded_send(ComposerEvent::PasteFiles).ok();
            } else {
                // SAFETY: Overrides a method with this signature.
                unsafe { msg_send![super(self), paste: sender] }
            }
        }
    }
);

struct BodyState {
    text_view: Retained<ComposerText>,
    scroll: Retained<NSScrollView>,
    buttons: Vec<Retained<NSButton>>,
}

define_class!(
    // SAFETY: `NSView` has no subclassing requirements, and this has no `Drop`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OnceCell<BodyState>]
    struct ComposerBody;

    impl ComposerBody {
        /// All of the box is for typing except its buttons: the text is only as
        /// high as its lines, and under the placeholder while there is none.
        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, at: NSPoint) -> Option<Retained<NSView>> {
            self.hit(at)
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let Some(state) = self.ivars().get() else { return };
            let (text, whole) = (state.scroll.frame(), self.bounds().size);
            let typing = match text.origin.x < 20. {
                true => rect(0., text.origin.y, whole.width, whole.height - text.origin.y),
                false => rect(text.origin.x, 0., text.size.width, whole.height),
            };
            self.addCursorRect_cursor(typing, &NSCursor::IBeamCursor());
            for button in state.buttons.iter().filter(|button| !button.isHidden()) {
                self.addCursorRect_cursor(button.frame(), &NSCursor::pointingHandCursor());
            }
        }
    }
);

impl ComposerBody {
    fn hit(&self, at: NSPoint) -> Option<Retained<NSView>> {
        // SAFETY: Asks `NSView` what it would have answered.
        let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: at] };
        let hit = hit?;
        let Some(state) = self.ivars().get() else { return Some(hit) };
        let is_control = hit.downcast_ref::<NSButton>().is_some() || hit.downcast_ref::<NSScroller>().is_some();
        let text: &NSView = &state.text_view;
        Some(if is_control { hit } else { text.retain() })
    }
}

struct DelegateState {
    events: UnboundedSender<ComposerEvent>,
    text_view: Retained<ComposerText>,
    placeholder: Retained<NSTextField>,
    /// Whether the button stops the agent rather than sending.
    stops: Cell<bool>,
    /// Whether a menu above the composer takes the arrow keys and return.
    menu_open: Cell<bool>,
    return_sends: Cell<bool>,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateState]
    struct ComposerDelegate;

    unsafe impl NSObjectProtocol for ComposerDelegate {}

    unsafe impl NSTextDelegate for ComposerDelegate {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, _: &NSNotification) {
            self.changed();
        }
    }

    unsafe impl NSTextViewDelegate for ComposerDelegate {
        #[unsafe(method(textView:doCommandBySelector:))]
        fn do_command(&self, _: &NSTextView, command: Sel) -> bool {
            self.handle(command)
        }
    }

    impl ComposerDelegate {
        #[unsafe(method(controlClicked:))]
        fn control_clicked(&self, sender: &NSButton) {
            let all = [Control::Add, Control::Model, Control::Thinking, Control::Access, Control::Voice];
            let control = all.into_iter().nth(sender.tag() as usize);
            if let Some(control) = control {
                self.ivars().events.unbounded_send(ComposerEvent::Control(control)).ok();
            }
        }

        #[unsafe(method(sendClicked:))]
        fn send_clicked(&self, _: Option<&AnyObject>) {
            if self.ivars().stops.get() {
                self.ivars().events.unbounded_send(ComposerEvent::Stop).ok();
            } else {
                self.send();
            }
        }
    }
);

impl ComposerDelegate {
    fn new(mtm: MainThreadMarker, state: DelegateState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(state);
        // SAFETY: `NSObject`'s `init` takes no arguments and cannot fail.
        unsafe { msg_send![super(this), init] }
    }

    /// Whether a key the text view turned into a command was ours to act on.
    fn handle(&self, command: Sel) -> bool {
        let state = self.ivars();
        if state.menu_open.get() {
            let key = match () {
                () if command == sel!(moveUp:) => Some(MenuKey::Up),
                () if command == sel!(moveDown:) => Some(MenuKey::Down),
                () if command == sel!(insertNewline:) => Some(MenuKey::Choose),
                () if command == sel!(insertTab:) => Some(MenuKey::Complete),
                () if command == sel!(cancelOperation:) => Some(MenuKey::Close),
                () => None,
            };
            if let Some(key) = key {
                state.events.unbounded_send(ComposerEvent::Menu(key)).ok();
                return true;
            }
        }
        if command == sel!(insertTab:) || command == sel!(insertBacktab:) {
            let back = command == sel!(insertBacktab:);
            state.events.unbounded_send(ComposerEvent::Leave { back }).ok();
            return true;
        }
        // Control-return would put in a separator that few programs know.
        if command == sel!(insertLineBreak:) {
            // SAFETY: Takes who asked for it, which may be nobody.
            unsafe { state.text_view.insertNewlineIgnoringFieldEditor(None) };
            return true;
        }
        // Option-return arrives as another command and inserts a line, and
        // shift-return does not get here.
        let sends = command == sel!(insertNewline:) && state.return_sends.get();
        if sends {
            self.send();
        }
        sends
    }

    fn changed(&self) {
        let state = self.ivars();
        state.placeholder.setHidden(!state.text_view.string().is_empty());
        state.events.unbounded_send(ComposerEvent::Changed).ok();
    }

    fn send(&self) {
        let state = self.ivars();
        let text = state.text_view.string().to_string();
        let text = text.trim();
        // Sent even when empty: there may be attachments to go with it.
        state.events.unbounded_send(ComposerEvent::Send(text.to_owned())).ok();
        state.text_view.setString(&NSString::new());
        self.changed();
    }
}

pub struct Composer {
    glass: Retained<NSView>,
    native_glass: Option<Retained<NSGlassEffectView>>,
    content: Retained<ComposerBody>,
    canvas: Retained<NSView>,
    scroll: Retained<NSScrollView>,
    text_view: Retained<ComposerText>,
    placeholder: Retained<NSTextField>,
    /// What the button to send is made of.
    bead: Retained<NSImageView>,
    send: Retained<NSButton>,
    /// What can be added, model and thinking level, as in [`Control`].
    controls: [Retained<NSButton>; 5],
    delegate: Retained<ComposerDelegate>,
    frame: Cell<Option<NSRect>>,
    /// The text size last applied, from the settings.
    font_size: Cell<f64>,
    dark: Cell<Option<bool>>,
    labels: RefCell<[String; 3]>,
    /// The text outgrew a single line, so the controls moved below it.
    tall: Cell<bool>,
    /// What last fit on one line, and in what width.
    measured: RefCell<Option<(String, f32)>>,
    /// When it was hidden, which takes the keyboard from it.
    had_keyboard: Cell<bool>,
}

impl Composer {
    pub fn new(window: &Window, events: UnboundedSender<ComposerEvent>) -> Option<Self> {
        let mtm = main_thread();
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
            return None;
        };
        // SAFETY: The handle points to the live view of an open window.
        let canvas: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        let host = canvas.window()?.contentView()?;

        let (view, native_glass) = glass(mtm, RADIUS, false);
        let content = ComposerBody::alloc(mtm).set_ivars(OnceCell::new());
        // SAFETY: `initWithFrame:` is `NSView`'s initializer.
        let content: Retained<ComposerBody> = unsafe { msg_send![super(content), initWithFrame: NSRect::ZERO] };
        match &native_glass {
            Some(glass) => glass.setContentView(Some(&content)),
            None => {
                content.setAutoresizingMask(
                    NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
                );
                view.addSubview(&content);
            }
        }

        let font = NSFont::systemFontOfSize(FONT_SIZE);
        let text_view = ComposerText::alloc(mtm).set_ivars(events.clone());
        // SAFETY: `initWithFrame:` is `NSTextView`'s initializer.
        let text_view: Retained<ComposerText> = unsafe { msg_send![super(text_view), initWithFrame: NSRect::ZERO] };
        text_view.setFont(Some(&font));
        text_view.setAccessibilityLabel(Some(&NSString::from_str(&crate::lang::tr("Message"))));
        text_view.setDrawsBackground(false);
        text_view.setRichText(false);
        text_view.setAllowsUndo(true);
        text_view.setTextColor(Some(&NSColor::labelColor()));
        text_view.setVerticallyResizable(true);
        text_view.setHorizontallyResizable(false);
        text_view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        // Code and paths are what people type here.
        text_view.setAutomaticQuoteSubstitutionEnabled(false);
        text_view.setAutomaticDashSubstitutionEnabled(false);
        text_view.setAutomaticTextReplacementEnabled(false);

        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), NSRect::ZERO);
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDocumentView(Some(&text_view));

        let placeholder = NSTextField::labelWithString(&NSString::from_str(&crate::lang::tr("Message Tive")), mtm);
        placeholder.setFont(Some(&font));
        placeholder.setTextColor(Some(&NSColor::placeholderTextColor()));

        let state = DelegateState {
            events,
            text_view: text_view.clone(),
            placeholder: placeholder.clone(),
            stops: Cell::new(false),
            menu_open: Cell::new(false),
            return_sends: Cell::new(true),
        };
        let delegate = ComposerDelegate::new(mtm, state);
        text_view.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

        let image = symbol("arrow.up", "Send message")?;
        // SAFETY: The delegate implements `sendClicked:` and outlives the button.
        let send =
            unsafe { NSButton::buttonWithImage_target_action(&image, Some(&delegate), Some(sel!(sendClicked:)), mtm) };
        // Drawn by us: a system button turns grey with the window in the background.
        send.setBordered(false);
        send.setContentTintColor(Some(&NSColor::whiteColor()));
        let bead = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(crate::bead::png()))?;
        bead.setSize(NSSize::new(BUTTON, BUTTON));
        let bead = NSImageView::imageViewWithImage(&bead, mtm);

        let control = |tag: isize| {
            // SAFETY: The delegate implements `controlClicked:` and outlives the button.
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::new(),
                    Some(&delegate),
                    Some(sel!(controlClicked:)),
                    mtm,
                )
            };
            button.setTag(tag);
            button.setBordered(false);
            button.setFont(Some(&NSFont::systemFontOfSize(12.)));
            button.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
            button
        };
        let controls = [control(0), control(1), control(2), control(3), control(4)];
        controls[4].setImage(symbol("mic", "Dictate").as_deref());
        controls[4].setImagePosition(NSCellImagePosition::ImageOnly);
        controls[4].setFrame(rect(0., 0., 28., 26.));
        controls[0].setImage(symbol("plus", "Add files, skills and commands").as_deref());
        controls[0].setImagePosition(NSCellImagePosition::ImageOnly);
        controls[0].setWantsLayer(true);
        if let Some(layer) = controls[0].layer() {
            layer.setCornerRadius(PLUS / 2.);
        }
        controls[1].setContentTintColor(Some(&NSColor::labelColor()));

        content.setWantsLayer(true);
        content.addSubview(&scroll);
        content.addSubview(&placeholder);
        content.addSubview(&bead);
        content.addSubview(&send);
        for control in &controls {
            content.addSubview(control);
        }
        let buttons = controls.iter().chain([&send]).cloned().collect();
        content.ivars().set(BodyState { text_view: text_view.clone(), scroll: scroll.clone(), buttons }).ok();
        host.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Above, None);
        Some(Self {
            glass: view,
            native_glass,
            content,
            canvas: canvas.retain(),
            scroll,
            text_view,
            placeholder,
            bead,
            send,
            controls,
            delegate,
            frame: Cell::new(None),
            font_size: Cell::new(FONT_SIZE),
            dark: Cell::new(None),
            labels: RefCell::default(),
            tall: Cell::new(false),
            measured: RefCell::new(None),
            had_keyboard: Cell::new(false),
        })
    }

    /// Tints the glass, so that it is black rather than grey and what is written
    /// on it can be read over messages.
    /// Follows the text size setting for the message box and its placeholder.
    pub fn set_text_size(&self, size: f64) {
        if self.font_size.get() == size {
            return;
        }
        self.font_size.set(size);
        let font = NSFont::systemFontOfSize(size);
        self.text_view.setFont(Some(&font));
        self.placeholder.setFont(Some(&font));
        self.frame.set(None);
        self.measured.take();
    }

    pub fn set_dark(&self, dark: bool) {
        if self.dark.replace(Some(dark)) == Some(dark) {
            return;
        }
        let color = |white, alpha| NSColor::colorWithWhite_alpha(white, alpha);
        // The rim is the glass's own, which catches light.
        if let Some(glass) = &self.native_glass {
            let tint = if dark { color(0., 0.55) } else { color(1., 0.35) };
            glass.setTintColor(Some(&tint));
        }
        // Behind another app, the system's glass turns grey; this keeps it dark.
        if let Some(layer) = self.content.layer() {
            layer.setCornerRadius(RADIUS);
            layer.setBackgroundColor(Some(&if dark { color(0., 0.45) } else { color(1., 0.4) }.CGColor()));
        }
        if let Some(layer) = self.controls[0].layer() {
            layer.setBackgroundColor(Some(&color(if dark { 1. } else { 0. }, 0.09).CGColor()));
        }
    }

    pub fn set_visible(&self, visible: bool) {
        if self.glass.isHidden() != visible {
            return;
        }
        if !visible && self.is_focused() {
            self.had_keyboard.set(true);
            self.blur();
        }
        self.glass.setHidden(!visible);
    }

    /// Whether it was hidden with the keyboard and is back without; tells once.
    pub fn lost_keyboard(&self) -> bool {
        !self.glass.isHidden() && self.had_keyboard.take() && !self.is_focused()
    }

    pub fn set_labels(&self, model: &str, thinking: &str, access: &str) {
        let labels = [model, thinking, access].map(str::to_owned);
        if *self.labels.borrow() == labels {
            return;
        }
        for (label, control) in labels.iter().zip(&self.controls[1..4]) {
            control.setTitle(&NSString::from_str(label));
            control.setHidden(label.is_empty());
            control.sizeToFit();
        }
        *self.labels.borrow_mut() = labels;
        self.frame.set(None);
        self.measured.take();
    }

    pub fn set_menu_open(&self, open: bool) {
        self.delegate.ivars().menu_open.set(open);
    }

    pub fn set_return_sends(&self, sends: bool) {
        self.delegate.ivars().return_sends.set(sends);
    }

    pub fn text(&self) -> String {
        self.text_view.string().to_string()
    }

    pub fn set_text(&self, text: &str) {
        self.text_view.setString(&NSString::from_str(text));
        self.delegate.changed();
    }

    /// Types text where the cursor is.
    pub fn insert(&self, text: &str) {
        let text = NSString::from_str(text);
        // SAFETY: An `NSString` is one of the types this takes.
        unsafe { self.text_view.insertText_replacementRange(&text, self.text_view.selectedRange()) };
    }

    /// Starts the dictation of the system, which types where the cursor is.
    pub fn dictate(&self) {
        self.focus();
        let app = NSApplication::sharedApplication(main_thread());
        // SAFETY: Every application has this action, for the menu item of the
        // same name; it takes the sender, which may be nil.
        unsafe { app.sendAction_to_from(sel!(startDictation:), None, None) };
    }

    /// The word up to the cursor.
    pub fn word(&self) -> String {
        let text: Vec<u16> = self.text().encode_utf16().collect();
        let caret = self.text_view.selectedRange().location.min(text.len());
        let before = String::from_utf16_lossy(&text[..caret]);
        before.rsplit(char::is_whitespace).next().unwrap_or_default().to_owned()
    }

    /// Puts something in the place of the word up to the cursor.
    pub fn replace_word(&self, with: &str) {
        let length = self.word().encode_utf16().count();
        let caret = self.text_view.selectedRange().location;
        let range = NSRange::new(caret.saturating_sub(length), length);
        // SAFETY: An `NSString` is one of the types this takes.
        unsafe { self.text_view.insertText_replacementRange(&NSString::from_str(with), range) };
    }

    pub fn submit(&self) {
        self.delegate.send();
    }

    pub fn undo(&self, redo: bool) {
        if let Some(manager) = self.text_view.undoManager() {
            if redo { manager.redo() } else { manager.undo() }
        }
    }

    /// Turns the button into Stop while the agent works and nothing is typed.
    pub fn set_busy(&self, busy: bool) {
        let stops = busy && self.text_view.string().is_empty();
        if self.delegate.ivars().stops.replace(stops) != stops {
            let (name, label) = if stops { ("stop.fill", "Stop") } else { ("arrow.up", "Send message") };
            self.send.setImage(symbol(name, label).as_deref());
        }
    }

    /// Height that fits the typed text in a composer this wide, up to a limit.
    pub fn height(&self, width: f32) -> f32 {
        let text = self.text_view.string();
        if text.is_empty() {
            self.tall.set(false);
        } else if !self.tall.get() && *self.measured.borrow() != Some((text.to_string(), width)) {
            *self.measured.borrow_mut() = Some((text.to_string(), width));
            // Measured on its own: the view's layout depends on the answer.
            let font = self.text_view.font();
            let line = NSTextField::labelWithString(&text, main_thread());
            line.setFont(font.as_deref());
            let needed = line.fittingSize().width;
            let (left, right) = self.beside(f64::from(width));
            self.tall
                .set(needed > right - left - 14. || text.to_string().contains(['\n', '\r', '\u{2028}', '\u{2029}']));
        }
        if self.frame.get().is_none_or(|frame| frame.size.width != f64::from(width))
            || self.laid_out_tall() != self.tall.get()
        {
            self.arrange(f64::from(width), self.frame.get().map_or(MIN_HEIGHT, |f| f.size.height));
        }
        if !self.tall.get() {
            return MIN_HEIGHT as f32;
        }
        // SAFETY: Both belong to the live text view and are only used here, on
        // the main thread.
        let text_system = unsafe { self.text_view.layoutManager().zip(self.text_view.textContainer()) };
        let text_height = text_system.map_or(0., |(layout, container)| {
            layout.ensureLayoutForTextContainer(&container);
            layout.usedRectForTextContainer(&container).size.height
        });
        (text_height + 14. + BAR).clamp(MIN_HEIGHT, MAX_HEIGHT).ceil() as f32
    }

    /// Where a single line of text starts and ends between the controls.
    fn beside(&self, width: f64) -> (f64, f64) {
        let shown = self.controls[1..].iter().filter(|c| !c.isHidden());
        let labels: f64 = shown.map(|c| c.frame().size.width).sum();
        (48., width - 50. - labels - 10.)
    }

    fn laid_out_tall(&self) -> bool {
        self.scroll.frame().origin.x < 20.
    }

    fn arrange(&self, width: f64, height: f64) {
        let (left, right) = self.beside(width);
        // With a mouse, the system shows them all the time. It takes room from the text, which
        // then breaks elsewhere, so there is only one when not all of the text fits.
        self.scroll.setHasVerticalScroller(self.tall.get() && height >= MAX_HEIGHT);
        if self.tall.get() {
            self.scroll.setFrame(rect(13., BAR, width - 26., height - BAR - 12.));
        } else {
            self.scroll.setFrame(rect(left - 3., 15.5, right - left, 18.));
        }
        self.placeholder.setFrame(rect(left, 15.5, right - left, 18.));
        self.controls[0].setFrame(rect(10., 10., PLUS, PLUS));
        self.bead.setFrame(rect(width - BUTTON - 8., 8., BUTTON, BUTTON));
        self.send.setFrame(rect(width - BUTTON - 8., 8., BUTTON, BUTTON));
        let mut at = right + 6.;
        for control in self.controls[1..].iter().filter(|c| !c.isHidden()) {
            let size = control.frame().size;
            control.setFrame(rect(at, 11., size.width, 26.));
            at += size.width;
        }
        if let Some(window) = self.content.window() {
            window.invalidateCursorRectsForView(&self.content);
        }
    }

    /// Where a control ends, from the composer's left edge.
    pub fn end_of(&self, control: Control) -> f32 {
        let frame = self.controls[control as usize].frame();
        (frame.origin.x + frame.size.width) as f32
    }

    /// Places the composer over `bounds`, in window coordinates from the top left.
    pub fn place(&self, bounds: Bounds<Pixels>, window: &Window) {
        // SAFETY: The composer is in the view hierarchy, set up in `new`.
        let flipped = unsafe { self.glass.superview() }.is_some_and(|host| host.isFlipped());
        let [x, y, width, height] =
            [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(|v| f64::from(f32::from(v)));
        let y = if flipped { y } else { f64::from(f32::from(window.viewport_size().height)) - y - height };
        let frame = rect(x, y, width, height);
        if self.frame.replace(Some(frame)) == Some(frame) {
            return;
        }
        self.glass.setFrame(frame);
        self.arrange(width, height);
    }

    /// Gives the keyboard back to GPUI.
    pub fn blur(&self) {
        if let Some(window) = self.canvas.window() {
            window.makeFirstResponder(Some(&self.canvas));
        }
    }

    /// Clicks as a hand would, so that the system decides who gets the keyboard.
    /// For tests, as is the next.
    pub fn click(&self, x: f64, y: f64, command: bool) -> impl FnOnce() + use<> {
        let canvas = self.canvas.clone();
        move || {
            let Some(window) = canvas.window() else { return };
            let height = window.contentView().map_or(0., |host| host.frame().size.height);
            let flags = if command { NSEventModifierFlags::Command } else { NSEventModifierFlags::empty() };
            // Text views wait for the button to come up before they return, so that
            // has to be on its way already.
            for kind in [NSEventType::LeftMouseUp, NSEventType::LeftMouseDown] {
                let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    kind, NSPoint::new(x, height - y), flags, 0., window.windowNumber(), None, 0, 1, 1.,
                );
                match event {
                    Some(event) if kind == NSEventType::LeftMouseUp => window.postEvent_atStart(&event, false),
                    Some(event) => window.sendEvent(&event),
                    None => {}
                }
            }
        }
    }

    /// Types to whoever has the keyboard, and says who that is.
    pub fn type_text(&self, text: String) -> impl FnOnce() -> String + use<> {
        let canvas = self.canvas.clone();
        move || {
            let Some(window) = canvas.window() else { return "no window".into() };
            for letter in text.chars() {
                let letter = NSString::from_str(&letter.to_string());
                let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    NSEventType::KeyDown, NSPoint::ZERO, NSEventModifierFlags::empty(), 0., window.windowNumber(), None, &letter, &letter, false, 0,
                );
                if let Some(event) = event {
                    window.sendEvent(&event);
                }
            }
            let asks = if window.attachedSheet().is_some() { ", and a dialog is open" } else { "" };
            window.firstResponder().map_or_else(|| "nobody".into(), |responder| format!("{}{asks}", responder.class()))
        }
    }

    /// Which view the system gives the mouse at a point, for tests.
    pub fn view_at(&self, x: f64, y: f64) -> impl FnOnce() -> String + use<> {
        let canvas = self.canvas.clone();
        move || {
            let host = canvas.window().and_then(|window| window.contentView());
            let hit = host.and_then(|host| {
                let height = host.frame().size.height;
                host.hitTest(NSPoint::new(x, height - y))
            });
            match hit {
                Some(view) if view == canvas => "GPUI".into(),
                Some(view) => view.class().name().to_string_lossy().into_owned(),
                None => "nothing".into(),
            }
        }
    }

    /// Sends a key press the way the system does: shortcuts are offered to the
    /// window, then the menu bar; anything else goes to what has the keyboard.
    pub fn press(&self, key: gpui::Keystroke) -> impl FnOnce() -> String + use<> {
        let canvas = self.canvas.clone();
        move || {
            const CODES: &[(&str, u16, &str)] = &[
                ("enter", 36, "\r"),
                ("tab", 48, "\t"),
                ("escape", 53, "\u{1b}"),
                ("up", 126, "\u{f700}"),
                ("down", 125, "\u{f701}"),
                ("left", 123, "\u{f702}"),
                ("right", 124, "\u{f703}"),
                ("home", 115, "\u{f729}"),
                ("end", 119, "\u{f72b}"),
                ("delete", 117, "\u{f728}"),
                ("backspace", 51, "\u{7f}"),
                ("a", 0, "a"),
                ("b", 11, "b"),
                ("c", 8, "c"),
                ("e", 14, "e"),
                ("k", 40, "k"),
                ("m", 46, "m"),
                ("n", 45, "n"),
                ("o", 31, "o"),
                ("v", 9, "v"),
                ("x", 7, "x"),
                ("z", 6, "z"),
                ("/", 44, "/"),
                (",", 43, ","),
                (".", 47, "."),
            ];
            let Some((_, code, characters)) = CODES.iter().find(|(name, ..)| *name == key.key) else {
                return "unknown key".into();
            };
            let m = key.modifiers;
            let mut flags = NSEventModifierFlags::empty();
            for (held, flag) in [
                (m.platform, NSEventModifierFlags::Command),
                (m.control, NSEventModifierFlags::Control),
                (m.alt, NSEventModifierFlags::Option),
                (m.shift, NSEventModifierFlags::Shift),
            ] {
                if held {
                    flags |= flag;
                }
            }
            // As on a keyboard, where these carry flags of their own.
            if matches!(key.key.as_str(), "left" | "right" | "up" | "down") {
                flags |= NSEventModifierFlags::Function | NSEventModifierFlags::NumericPad;
            } else if matches!(key.key.as_str(), "home" | "end" | "delete") {
                flags |= NSEventModifierFlags::Function;
            }
            let Some(window) = canvas.window() else { return "no window".into() };
            let characters = NSString::from_str(characters);
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, NSPoint::ZERO, flags, 0., window.windowNumber(), None, &characters, &characters, false, *code,
            );
            let Some(event) = event else { return "no event".into() };
            let app = NSApplication::sharedApplication(main_thread());
            app.sendEvent(&event);
            let Some(responder) = window.firstResponder() else { return "nobody has the keyboard".into() };
            let name = responder.class().name().to_string_lossy().into_owned();
            let Some(text) = responder.downcast_ref::<NSTextView>() else { return format!("{name} has the keyboard") };
            let range = text.selectedRange();
            format!("{name} {:?}, selected {}+{}", text.string().to_string(), range.location, range.length)
        }
    }

    /// Saves what is on the glass and returns where the glass is.
    #[cfg(feature = "pictures")]
    pub fn picture(&self, path: &str) -> String {
        use objc2_app_kit::NSBitmapImageFileType;
        self.glass.layoutSubtreeIfNeeded();
        let bounds = self.content.bounds();
        if self.glass.isHidden() {
            return "hidden".into();
        }
        if let Some(bitmap) = self.content.bitmapImageRepForCachingDisplayInRect(bounds) {
            self.content.cacheDisplayInRect_toBitmapImageRep(bounds, &bitmap);
            let options = objc2_foundation::NSDictionary::new();
            // SAFETY: There are no options that could have the wrong type.
            let png = unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &options) };
            if let Some(png) = png {
                png.writeToFile_atomically(&NSString::from_str(path), true);
            }
        }
        let frame = self.frame.get().unwrap_or(NSRect::ZERO);
        format!("{} {} {} {}", frame.origin.x, frame.origin.y, frame.size.width, frame.size.height)
    }

    pub fn is_focused(&self) -> bool {
        let responder = self.text_view.window().and_then(|window| window.firstResponder());
        responder
            .is_some_and(|r| std::ptr::eq(Retained::as_ptr(&r).cast::<u8>(), Retained::as_ptr(&self.text_view).cast()))
    }

    pub fn focus(&self) {
        if let Some(window) = self.text_view.window() {
            window.makeFirstResponder(Some(&self.text_view));
        }
    }
}

impl Drop for Composer {
    fn drop(&mut self) {
        self.glass.removeFromSuperview();
    }
}

/// Text, and the same with its looks for what can take them.
pub fn copy_html(text: &str, html: &str) -> bool {
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    let put = |what: &str, kind: &str| board.setString_forType(&NSString::from_str(what), &NSString::from_str(kind));
    put(html, "public.html") && put(text, "public.utf8-plain-text")
}

/// A tick of the trackpad under the finger that drags something.
pub fn tick() {
    if std::env::var_os("TIVE_BACKGROUND").is_some() {
        return eprintln!("tick");
    }
    NSHapticFeedbackManager::defaultPerformer().performFeedbackPattern_performanceTime(
        NSHapticFeedbackPattern::Alignment,
        NSHapticFeedbackPerformanceTime::Now,
    );
}

/// The window is glass, and there is a Dock.
pub const BLURS: &[(&str, &str)] = &[("None", "none"), ("Little", "little"), ("Usual", "usual"), ("Strong", "strong")];

pub fn has_glass() -> bool {
    true
}

/// Said by a screen reader now, if one runs: what appears by itself, wherever one is.
pub fn announce(text: &str) {
    if !NSWorkspace::sharedWorkspace().isVoiceOverEnabled() {
        return;
    }
    let app = NSApplication::sharedApplication(main_thread());
    let Some(window) = app.mainWindow() else { return };
    let text = NSString::from_str(text);
    // SAFETY: Both are strings that the system defines, and the announcement is one as well.
    unsafe {
        let about: Retained<objc2_foundation::NSDictionary<NSString, AnyObject>> =
            objc2_foundation::NSDictionary::from_slices(&[NSAccessibilityAnnouncementKey], &[text.as_ref()]);
        NSAccessibilityPostNotificationWithUserInfo(
            &window,
            NSAccessibilityAnnouncementRequestedNotification,
            Some(&about),
        );
    }
}

/// As a screen reader does first, which makes GPUI tell what there is. For tests.
pub fn ask_as_reader(window: &Window) {
    let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw())
    else {
        return;
    };
    // SAFETY: GPUI's view lives as long as its window.
    let canvas: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let Some(content) = canvas.window().and_then(|window| window.contentView()) else { return };
    // SAFETY: Every view has this, and gives an array or nothing.
    let _: Option<Retained<AnyObject>> = unsafe { msg_send![&*content, accessibilityChildren] };
}

/// What the user asked of the whole system.
pub fn wants_contrast() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast()
}

pub fn wants_stillness() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

/// In the Dock while the app runs; the one it came with if none.
pub fn set_icon(png: Option<&[u8]>) {
    let image = png.and_then(|png| NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png)));
    // SAFETY: On the main thread, and nothing means the usual one.
    unsafe { NSApplication::sharedApplication(main_thread()).setApplicationIconImage(image.as_deref()) };
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, kind: u32) -> f64;
}

/// Seconds since the user last did anything at this computer, in whichever app.
pub fn idle() -> Option<f64> {
    // SAFETY: a question without side effects. The session of the user, and any kind of input.
    Some(unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) })
}

/// The number on the icon in the Dock; none for zero.
pub fn badge(count: usize) {
    let label = (count > 0).then(|| NSString::from_str(&count.to_string()));
    NSApplication::sharedApplication(main_thread()).dockTile().setBadgeLabel(label.as_deref());
}

/// Makes the app follow the system, or stay dark or light.
pub fn set_appearance(dark: Option<bool>) {
    let name = dark.map(|dark| if dark { "NSAppearanceNameDarkAqua" } else { "NSAppearanceNameAqua" });
    let appearance = name.and_then(|name| NSAppearance::appearanceNamed(&NSString::from_str(name)));
    NSApplication::sharedApplication(main_thread()).setAppearance(appearance.as_deref());
}

fn symbol(name: &str, label: &str) -> Option<Retained<NSImage>> {
    let label = NSString::from_str(label);
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), Some(&label))
}

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width.max(0.), height.max(0.)))
}
