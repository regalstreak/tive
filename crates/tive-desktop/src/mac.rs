//! Real AppKit views around the GPUI canvas.
//!
//! Glass refracts whatever lies below it, and GPUI paints a window as a single
//! surface. So the composer is an AppKit view *above* that surface, holding a
//! real `NSTextView`: messages bend beneath it, and input methods, dictation
//! and spell checking come from the system. The sidebar is glass *below* the
//! surface, seen through its transparent parts.

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Bounds, NativeView, Pixels, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAppearance, NSApplication, NSApplicationActivationPolicy, NSAutoresizingMaskOptions, NSButton,
    NSCellImagePosition, NSColor, NSEvent, NSEventModifierFlags, NSEventType, NSFont, NSGlassEffectView,
    NSHapticFeedbackManager, NSHapticFeedbackPattern, NSHapticFeedbackPerformanceTime, NSHapticFeedbackPerformer,
    NSImage, NSPasteboard, NSScrollView, NSSound, NSTextDelegate, NSTextField, NSTextInputClient, NSTextView,
    NSTextViewDelegate, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindowOrderingMode,
};
use objc2_foundation::{NSNotification, NSObject, NSPoint, NSRange, NSRect, NSSize, NSString};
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
    let view = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), NSRect::ZERO);
    view.setMaterial(if behind_window { NSVisualEffectMaterial::Sidebar } else { NSVisualEffectMaterial::Popover });
    view.setBlendingMode(if behind_window {
        NSVisualEffectBlendingMode::BehindWindow
    } else {
        NSVisualEffectBlendingMode::WithinWindow
    });
    view.setState(NSVisualEffectState::FollowsWindowActiveState);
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

/// Glass drawn beneath GPUI's content, for use as an element.
pub fn sidebar_glass(window: &mut Window, cx: &mut App) -> Option<NativeView> {
    let (view, _) = glass(main_thread(), 0., true);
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
        // Shift-return and option-return arrive as other commands and
        // insert a line.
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
    content: Retained<NSView>,
    canvas: Retained<NSView>,
    scroll: Retained<NSScrollView>,
    text_view: Retained<ComposerText>,
    placeholder: Retained<NSTextField>,
    send: Retained<NSButton>,
    /// What can be added, model and thinking level, as in [`Control`].
    controls: [Retained<NSButton>; 5],
    delegate: Retained<ComposerDelegate>,
    frame: Cell<Option<NSRect>>,
    dark: Cell<Option<bool>>,
    labels: RefCell<[String; 3]>,
    /// The text outgrew a single line, so the controls moved below it.
    tall: Cell<bool>,
    /// What last fit on one line, and in what width.
    measured: RefCell<Option<(String, f32)>>,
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
        let content = NSView::initWithFrame(NSView::alloc(mtm), NSRect::ZERO);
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

        let placeholder = NSTextField::labelWithString(&NSString::from_str("Message Tive"), mtm);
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
        send.setWantsLayer(true);
        if let Some(layer) = send.layer() {
            layer.setCornerRadius(BUTTON / 2.);
            layer.setBackgroundColor(Some(&NSColor::controlAccentColor().CGColor()));
        }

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
        content.addSubview(&send);
        for control in &controls {
            content.addSubview(control);
        }
        host.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Above, None);
        Some(Self {
            glass: view,
            native_glass,
            content,
            canvas: canvas.retain(),
            scroll,
            text_view,
            placeholder,
            send,
            controls,
            delegate,
            frame: Cell::new(None),
            dark: Cell::new(None),
            labels: RefCell::default(),
            tall: Cell::new(false),
            measured: RefCell::new(None),
        })
    }

    /// Tints the glass, so that it is black rather than grey and what is written
    /// on it can be read over messages.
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
        if self.glass.isHidden() == visible {
            self.glass.setHidden(!visible);
        }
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
            self.tall.set(needed > right - left - 14. || text.to_string().contains('\n'));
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
        if self.tall.get() {
            self.scroll.setFrame(rect(13., BAR, width - 26., height - BAR - 12.));
        } else {
            self.scroll.setFrame(rect(left - 3., 15.5, right - left, 18.));
        }
        self.placeholder.setFrame(rect(left, 15.5, right - left, 18.));
        self.controls[0].setFrame(rect(10., 10., PLUS, PLUS));
        self.send.setFrame(rect(width - BUTTON - 8., 8., BUTTON, BUTTON));
        let mut at = right + 6.;
        for control in self.controls[1..].iter().filter(|c| !c.isHidden()) {
            let size = control.frame().size;
            control.setFrame(rect(at, 11., size.width, 26.));
            at += size.width;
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
            for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
                let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                    kind, NSPoint::new(x, height - y), flags, 0., window.windowNumber(), None, 0, 1, 1.,
                );
                if let Some(event) = event {
                    window.sendEvent(&event);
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
                ("backspace", 51, "\u{7f}"),
                ("a", 0, "a"),
                ("b", 11, "b"),
                ("c", 8, "c"),
                ("k", 40, "k"),
                ("m", 46, "m"),
                ("n", 45, "n"),
                ("o", 31, "o"),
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
            let Some(window) = canvas.window() else { return "no window".into() };
            let characters = NSString::from_str(characters);
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                NSEventType::KeyDown, NSPoint::ZERO, flags, 0., window.windowNumber(), None, &characters, &characters, false, *code,
            );
            let Some(event) = event else { return "no event".into() };
            if (m.platform || m.control) && window.performKeyEquivalent(&event) {
                return "shortcut".into();
            }
            let menu = NSApplication::sharedApplication(main_thread()).mainMenu();
            if m.platform && menu.is_some_and(|menu| menu.performKeyEquivalent(&event)) {
                return "menu".into();
            }
            let responder = window.firstResponder().map(|r| r.class().name().to_string_lossy().into_owned());
            window.sendEvent(&event);
            format!("typed into {}", responder.unwrap_or_default())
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

/// One of the sounds of the system, softly.
pub fn play(name: &str) {
    if std::env::var_os("TIVE_BACKGROUND").is_some() {
        return;
    }
    if let Some(sound) = NSSound::soundNamed(&NSString::from_str(name)) {
        sound.setVolume(0.35);
        sound.play();
    }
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
