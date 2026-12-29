//! AppKit views that fill a part of the panel: an editor for text, a web page,
//! and what plays films and shows PDFs. Like the composer, they lie above what GPUI draws, so they hide while
//! something of ours has to be on top.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use block2::{DynBlock, RcBlock};
use futures::channel::mpsc::UnboundedSender;
use gpui::{Bounds, Pixels, Window};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread as _, DefinedClass as _, MainThreadOnly, Message as _, define_class, msg_send};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSBitmapImageFileType, NSBitmapImageRep, NSColor, NSEventModifierFlags, NSFont,
    NSImage, NSMenuItem, NSModalResponse, NSModalResponseOK, NSOpenPanel, NSScrollView, NSSecureTextField, NSTextField,
    NSTextFinderAction, NSTextView, NSView, NSWindowOrderingMode, NSWorkspace,
};
use objc2_av_foundation::AVPlayer;
use objc2_av_kit::{AVPlayerView, AVPlayerViewControlsStyle};
use objc2_foundation::{
    NSArray, NSBundle, NSData, NSDictionary, NSError, NSHTTPURLResponse, NSPoint, NSRect, NSSize, NSString, NSURL,
    NSURLAuthenticationChallenge, NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest,
    NSURLCredential, NSURLCredentialPersistence, NSURLProtectionSpace, NSURLRequest, NSURLResponse,
    NSURLSessionAuthChallengeDisposition, NSUUID,
};
use objc2_pdf_kit::{PDFDocument, PDFView};
use objc2_web_kit::{
    WKContentWorld, WKDownload, WKDownloadDelegate, WKFrameInfo, WKMediaCaptureState, WKMediaPlaybackState,
    WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKNavigationType, WKOpenPanelParameters, WKUIDelegate, WKUserScript,
    WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::mac::{main_thread, rect};

struct Pane {
    view: Retained<NSView>,
    canvas: Retained<NSView>,
    frame: Cell<Option<NSRect>>,
}

impl Pane {
    fn new(view: Retained<NSView>, window: &Window) -> Option<Self> {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
            return None;
        };
        // SAFETY: The handle points to the live view of an open window.
        let canvas: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        let host = canvas.window()?.contentView()?;
        view.setHidden(true);
        host.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Above, None);
        Some(Self { view, canvas: canvas.retain(), frame: Cell::new(None) })
    }

    fn place(&self, bounds: Bounds<Pixels>, window: &Window) {
        // SAFETY: The view was added to the window in `new`.
        let flipped = unsafe { self.view.superview() }.is_some_and(|host| host.isFlipped());
        let [x, y, width, height] =
            [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height].map(|v| f64::from(f32::from(v)));
        let y = if flipped { y } else { f64::from(f32::from(window.viewport_size().height)) - y - height };
        let frame = rect(x, y, width, height);
        if self.frame.replace(Some(frame)) != Some(frame) {
            self.view.setFrame(frame);
        }
    }

    fn set_opacity(&self, opacity: f32) {
        if (self.view.alphaValue() - f64::from(opacity)).abs() > 0.001 {
            self.view.setAlphaValue(opacity.into());
        }
    }

    fn has_keyboard(&self) -> bool {
        let responder = self.view.window().and_then(|window| window.firstResponder());
        let view = responder.and_then(|responder| responder.downcast::<NSView>().ok());
        view.is_some_and(|view| view.isDescendantOf(&self.view))
    }

    fn set_visible(&self, visible: bool) {
        if self.view.isHidden() != visible {
            return;
        }
        if !visible && self.has_keyboard() {
            self.focus(&self.canvas);
        }
        self.view.setHidden(!visible);
    }

    fn focus(&self, view: &NSView) {
        if let Some(window) = self.view.window() {
            window.makeFirstResponder(Some(view));
        }
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        self.view.removeFromSuperview();
    }
}

pub struct Editor {
    pane: Pane,
    text: Retained<NSTextView>,
    /// The text size last applied, from the settings.
    size: Cell<f64>,
}

impl Editor {
    pub fn new(window: &Window) -> Option<Self> {
        let scroll = NSTextView::scrollableTextView(main_thread());
        let text = scroll.documentView()?.downcast::<NSTextView>().ok()?;
        text.setFont(NSFont::userFixedPitchFontOfSize(12.).as_deref());
        text.setRichText(false);
        text.setAllowsUndo(true);
        text.setDrawsBackground(false);
        text.setTextColor(Some(&NSColor::labelColor()));
        text.setTextContainerInset(NSSize::new(8., 6.));
        text.setUsesFindBar(true);
        text.setAutomaticQuoteSubstitutionEnabled(false);
        text.setAutomaticDashSubstitutionEnabled(false);
        text.setAutomaticTextReplacementEnabled(false);
        text.setAutomaticSpellingCorrectionEnabled(false);
        text.setContinuousSpellCheckingEnabled(false);
        scroll.setDrawsBackground(false);
        let view: Retained<NSScrollView> = scroll;
        Some(Self { pane: Pane::new(Retained::into_super(view), window)?, text, size: Cell::new(12.) })
    }

    /// Follows the text size setting for the file being read or written.
    pub fn set_text_size(&self, size: f64) {
        if self.size.get() == size {
            return;
        }
        self.size.set(size);
        self.text.setFont(NSFont::userFixedPitchFontOfSize(size).as_deref());
    }

    pub fn text(&self) -> String {
        self.text.string().to_string()
    }

    pub fn set_text(&self, text: &str) {
        self.text.setString(&NSString::from_str(text));
        if let Some(manager) = self.text.undoManager() {
            manager.removeAllActions();
        }
    }

    /// The search bar of the system, with a field for what to put in its place.
    pub fn find(&self, replaces: bool) -> bool {
        let item = NSMenuItem::new(main_thread());
        item.setTag(if replaces {
            NSTextFinderAction::ShowReplaceInterface.0
        } else {
            NSTextFinderAction::ShowFindInterface.0
        });
        // SAFETY: On the main thread, with a sender whose tag says what to do.
        unsafe { self.text.performTextFinderAction(Some(&item)) };
        true
    }

    pub fn undo(&self, redo: bool) {
        if let Some(manager) = self.text.undoManager() {
            if redo { manager.redo() } else { manager.undo() }
        }
    }

    pub fn place(&self, bounds: Bounds<Pixels>, window: &Window) {
        self.pane.place(bounds, window);
    }

    pub fn set_visible(&self, visible: bool) {
        self.pane.set_visible(visible);
    }

    pub fn has_keyboard(&self) -> bool {
        self.pane.has_keyboard()
    }

    pub fn focus(&self) {
        self.pane.focus(&self.text);
    }
}

/// Plays a film or a sound, or shows a PDF, as the system does.
pub struct Viewer {
    pane: Pane,
    player: Option<Retained<AVPlayer>>,
    pdf: Option<Retained<PDFView>>,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.rest();
    }
}

impl Viewer {
    pub fn play(address: &str, window: &Window) -> Option<Self> {
        let address = NSURL::URLWithString(&NSString::from_str(address))?;
        // SAFETY: On the main thread, as are all calls below.
        let (view, player) = unsafe {
            let player = AVPlayer::playerWithURL(&address, main_thread());
            let view = AVPlayerView::new(main_thread());
            view.setPlayer(Some(&player));
            view.setControlsStyle(AVPlayerViewControlsStyle::Floating);
            view.setShowsFullScreenToggleButton(true);
            view.setAllowsPictureInPicturePlayback(true);
            player.play();
            (view, player)
        };
        Some(Self { pane: Pane::new(Retained::into_super(view), window)?, player: Some(player), pdf: None })
    }

    pub fn read(pdf: &[u8], window: &Window) -> Option<Self> {
        // SAFETY: As above.
        let view = unsafe {
            let document = PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(pdf))?;
            let view = PDFView::new(main_thread());
            // As wide as there is room, also when that changes.
            view.setAutoScales(true);
            view.setBackgroundColor(&NSColor::clearColor());
            view.setDocument(Some(&document));
            view
        };
        Some(Self { pane: Pane::new(Retained::into_super(view.clone()), window)?, player: None, pdf: Some(view) })
    }

    pub fn place(&self, bounds: Bounds<Pixels>, window: &Window) {
        let is_first = self.pane.frame.get().is_none();
        self.pane.place(bounds, window);
        let Some(pdf) = self.pdf.as_ref().filter(|_| is_first) else { return };
        // Until it had a size, it could not know where its start is.
        // SAFETY: As above.
        unsafe {
            pdf.layoutDocumentView();
            if let Some(pages) = pdf.documentView() {
                let top = if pages.isFlipped() { 0. } else { pages.bounds().size.height };
                pages.scrollPoint(NSPoint::new(0., top));
            }
        }
    }

    pub fn set_visible(&self, visible: bool) {
        self.pane.set_visible(visible);
    }

    /// Nobody looks at it any more.
    pub fn rest(&self) {
        // SAFETY: As above.
        self.player.iter().for_each(|player| unsafe { player.pause() });
    }

    /// Where it is and how it goes, for tests.
    pub fn describe(&self) -> String {
        // SAFETY: As above.
        let goes =
            self.player.as_ref().map(|player| unsafe { (player.timeControlStatus(), player.rate(), player.error()) });
        format!("hidden: {}, {:?}, plays: {goes:?}", self.pane.view.isHidden(), self.pane.frame.get())
    }

    /// What it looks like, for tests.
    #[cfg(feature = "pictures")]
    pub fn picture(&self) -> Option<Vec<u8>> {
        let view = &self.pane.view;
        let drawn = view.bitmapImageRepForCachingDisplayInRect(view.bounds())?;
        view.cacheDisplayInRect_toBitmapImageRep(view.bounds(), &drawn);
        // SAFETY: As above.
        let png = unsafe { drawn.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
        png.map(|png| png.to_vec())
    }
}

/// What the bar above a page has to know.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visit {
    pub address: String,
    pub title: String,
    pub loading: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

/// Pages here are views of the system, not pictures from the bridge.
pub const ARE_OURS: bool = true;

/// The same for the same folder, always.
fn profile_of(folder: &str) -> Option<Retained<NSUUID>> {
    let id = uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_URL, format!("tive:{folder}").as_bytes());
    NSUUID::initWithUUIDString(NSUUID::alloc(), &NSString::from_str(&id.to_string()))
}

/// The picture that stands in for a page while something floats over it. The view of the
/// system would lie above that.
pub fn page_field(web: &Rc<Web>) -> Option<gpui::AnyElement> {
    use gpui::{IntoElement as _, ParentElement as _, Styled as _, StyledImage as _};
    let picture = web.still.borrow().clone().filter(|_| web.is_covered.get())?;
    let frame = web.pane.view.frame().size;
    let picture = gpui::img(picture).object_fit(gpui::ObjectFit::Fill);
    let picture = picture.w(gpui::px(frame.width as f32)).h(gpui::px(frame.height as f32));
    let place = gpui::div().absolute().inset_0().flex().items_center().justify_center();
    Some(place.child(picture).into_any_element())
}

/// What a page wants of the tabs.
pub enum Wish {
    /// It opened another one, which already loads.
    Open(Retained<WKWebView>),
    /// It closed itself, as the windows of a login do.
    Close(Retained<WKWebView>),
    /// A link was clicked with ⌘.
    Visit(String),
    /// It could not be loaded, and why.
    Failed(Retained<WKWebView>, String),
    /// Something to tell, as that a file was saved.
    Say(String),
    /// Its picture is there.
    Draw,
    /// For the bridge.
    #[allow(dead_code)]
    Tell(serde_json::Value),
}

/// What Safari calls itself. Many sites send whoever is unknown to them a page
/// for browsers of long ago.
fn browser_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let safari = NSBundle::bundleWithPath(&NSString::from_str("/Applications/Safari.app"));
        let version = safari
            .and_then(|safari| safari.objectForInfoDictionaryKey(&NSString::from_str("CFBundleShortVersionString")))
            .and_then(|version| version.downcast::<NSString>().ok())
            .map_or_else(|| "26.0".into(), |version| version.to_string());
        format!("Version/{version} Safari/605.1.15")
    })
}

/// Pages narrower than this are made smaller, down to the second.
const WHOLE: f64 = 800.;
const SMALLEST: f64 = 0.75;

const PHONE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) \
                     Version/26.0 Mobile/15E148 Safari/604.1";

/// Asks on the page's own window, with a field for `answer` if there is one.
/// Answers None if it was cancelled.
fn ask(
    page: &WKWebView,
    text: &str,
    cancels: bool,
    answer: Option<&NSString>,
    done: impl Fn(Option<String>) + 'static,
) {
    let Some(window) = page.window() else { return done(None) };
    let mtm = main_thread();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&site_of(page)));
    alert.setInformativeText(&NSString::from_str(text));
    alert.addButtonWithTitle(&NSString::from_str("OK"));
    if cancels {
        alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    }
    let field = answer.map(|answer| {
        let field = NSTextField::textFieldWithString(answer, mtm);
        field.setFrame(rect(0., 0., 260., 24.));
        alert.setAccessoryView(Some(&field));
        field
    });
    let ended = RcBlock::new(move |response: NSModalResponse| {
        let text = field.as_ref().map(|field| field.stringValue().to_string()).unwrap_or_default();
        done((response == NSAlertFirstButtonReturn).then_some(text));
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&ended));
}

/// A name and a password for a server. What is typed goes there and nowhere else.
fn ask_who(page: &WKWebView, host: &str, wrong: bool, done: impl Fn(Option<(String, String)>) + 'static) {
    let Some(window) = page.window() else { return done(None) };
    let mtm = main_thread();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&format!("{host} wants to know who you are")));
    alert.setInformativeText(&NSString::from_str(if wrong { "That was not right. Try again." } else { "" }));
    alert.addButtonWithTitle(&NSString::from_str("Sign in"));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let name = NSTextField::textFieldWithString(&NSString::new(), mtm);
    name.setPlaceholderString(Some(&NSString::from_str("Name")));
    name.setFrame(rect(0., 32., 260., 24.));
    let password = NSSecureTextField::initWithFrame(NSSecureTextField::alloc(mtm), rect(0., 0., 260., 24.));
    password.setPlaceholderString(Some(&NSString::from_str("Password")));
    let both = NSView::initWithFrame(NSView::alloc(mtm), rect(0., 0., 260., 56.));
    both.addSubview(&name);
    both.addSubview(&password);
    alert.setAccessoryView(Some(&both));
    let ended = RcBlock::new(move |response: NSModalResponse| {
        let who = (name.stringValue().to_string(), password.stringValue().to_string());
        done((response == NSAlertFirstButtonReturn).then_some(who));
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&ended));
}

fn site_of(page: &WKWebView) -> String {
    // SAFETY: On the main thread.
    unsafe { page.URL() }.and_then(|url| url.host()).map(|host| host.to_string()).unwrap_or_default()
}

/// A page that stopped working this long ago may do so again without being given up.
const CALM: Duration = Duration::from_secs(60);

/// What a tab wants, and what the user was asked because of it.
struct Asked {
    wishes: UnboundedSender<Wish>,
    /// One question at a time; a page could ask without end.
    asking: Rc<Cell<bool>>,
    /// The site whose files may be saved.
    saves_from: Rc<RefCell<String>>,
    /// When it stopped working first, and how often since.
    crashes: Cell<Option<(Instant, u32)>>,
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and this has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Asked]
    struct Opener;

    unsafe impl NSObjectProtocol for Opener {}

    unsafe impl WKNavigationDelegate for Opener {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(
            &self,
            page: &WKWebView,
            action: &WKNavigationAction,
            decide: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: On the main thread, as all of these.
            let (url, clicked, flags, downloads) = unsafe {
                let clicked = action.navigationType() == WKNavigationType::LinkActivated;
                (action.request().URL(), clicked, action.modifierFlags(), action.shouldPerformDownload())
            };
            let address = url.as_ref().and_then(|url| url.absoluteString()).map(|a| a.to_string()).unwrap_or_default();
            let is_page = ["http:", "https:", "about:", "blob:", "data:"].iter().any(|kind| address.starts_with(kind));
            decide.call((if downloads {
                WKNavigationActionPolicy::Download
            } else if !is_page {
                // A mail address, or a link into another app.
                // Pages can click by themselves, so it is the user who decides.
                if let Some(url) = url.filter(|_| clicked && !address.starts_with("file:")) {
                    let kind = address.split(':').next().unwrap_or_default();
                    self.ask_once(
                        page,
                        &format!("This page wants to open another app, with a “{kind}” link."),
                        move |yes| {
                            if yes {
                                NSWorkspace::sharedWorkspace().openURL(&url);
                            }
                        },
                    );
                }
                WKNavigationActionPolicy::Cancel
            } else if clicked && flags.contains(NSEventModifierFlags::Command) {
                self.ivars().wishes.unbounded_send(Wish::Visit(address)).ok();
                WKNavigationActionPolicy::Cancel
            } else {
                WKNavigationActionPolicy::Allow
            },));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(
            &self,
            _: &WKWebView,
            response: &WKNavigationResponse,
            decide: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            // SAFETY: As above.
            let (shows, response) = unsafe { (response.canShowMIMEType(), response.response()) };
            let name = NSString::from_str("Content-Disposition");
            let attached = response.downcast::<NSHTTPURLResponse>().ok().and_then(|r| r.valueForHTTPHeaderField(&name));
            let attached = attached.is_some_and(|kind| kind.to_string().to_lowercase().starts_with("attachment"));
            decide.call((if shows && !attached {
                WKNavigationResponsePolicy::Allow
            } else {
                WKNavigationResponsePolicy::Download
            },));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_downloads(&self, _: &WKWebView, _: &WKNavigationAction, download: &WKDownload) {
            // SAFETY: As above. It keeps its delegate weakly; this lives as long as the tab.
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_downloads(&self, _: &WKWebView, _: &WKNavigationResponse, download: &WKDownload) {
            // SAFETY: As above.
            unsafe { download.setDelegate(Some(ProtocolObject::from_ref(self))) };
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed(&self, page: &WKWebView, _: Option<&WKNavigation>, error: &NSError) {
            // Not when it was stopped, or became a download.
            if !matches!(error.code(), -999 | 102) {
                let why = error.localizedDescription().to_string();
                self.ivars().wishes.unbounded_send(Wish::Failed(page.retain(), why)).ok();
            }
        }

        /// A name and a password that the server itself asks for, before there is a page.
        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn sign_in(
            &self,
            page: &WKWebView,
            challenge: &NSURLAuthenticationChallenge,
            decide: &DynBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>,
        ) {
            use NSURLSessionAuthChallengeDisposition as How;
            // WebKit hands on a stand-in for the challenge, which answers but does not say that it
            // can. A debug build ends when it is asked for that directly.
            // SAFETY: It answers with such an object, on the main thread.
            let space: Retained<NSURLProtectionSpace> =
                unsafe { msg_send![challenge, performSelector: objc2::sel!(protectionSpace)] };
            // SAFETY: Names that the system has, on the main thread.
            let known = unsafe { [NSURLAuthenticationMethodHTTPBasic, NSURLAuthenticationMethodHTTPDigest] };
            let is_ours = known.iter().any(|kind| space.authenticationMethod().isEqualToString(kind));
            if !is_ours {
                // Such as whether its certificate holds: as the system does it.
                return decide.call((How::PerformDefaultHandling, std::ptr::null_mut()));
            }
            let decide = decide.copy();
            let wrong = challenge.previousFailureCount() > 0;
            let host = format!("{}:{}", space.host(), space.port());
            ask_who(page, &host, wrong, move |who| match who {
                Some((name, password)) => {
                    let (name, password) = (NSString::from_str(&name), NSString::from_str(&password));
                    let persistence = NSURLCredentialPersistence::ForSession;
                    let who = NSURLCredential::credentialWithUser_password_persistence(&name, &password, persistence);
                    decide.call((How::UseCredential, Retained::as_ptr(&who).cast_mut()));
                }
                // The page says itself that one is not let in.
                None => decide.call((How::PerformDefaultHandling, std::ptr::null_mut())),
            });
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn crashed(&self, page: &WKWebView) {
            let Asked { wishes, crashes, .. } = self.ivars();
            let (last, count) = crashes.get().filter(|(at, _)| at.elapsed() < CALM).unwrap_or((Instant::now(), 0));
            crashes.set(Some((last, count + 1)));
            // One that cannot help it would do so without end.
            if count >= 2 {
                let why = "It stopped working again and again".to_owned();
                wishes.unbounded_send(Wish::Failed(page.retain(), why)).ok();
                return;
            }
            // SAFETY: As above.
            unsafe { page.reload() };
            // The system ends those out of sight when it wants their memory, which is nobody's concern.
            if !page.isHiddenOrHasHiddenAncestor() {
                self.say("The page stopped working, and was loaded again".into());
            }
        }
    }

    unsafe impl WKDownloadDelegate for Opener {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn destination(
            &self,
            from: &WKDownload,
            _: &NSURLResponse,
            name: &NSString,
            decide: &DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            let Asked { wishes, saves_from, .. } = self.ivars();
            let (wishes, decide, name) = (wishes.clone(), decide.copy(), name.to_string());
            let finish = move |saves: bool| {
                if !saves {
                    return decide.call((std::ptr::null_mut(),));
                }
                let path = crate::files::place_for(&name);
                let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                wishes.unbounded_send(Wish::Say(format!("Saving {name} to Downloads"))).ok();
                decide.call((Retained::as_ptr(&url).cast_mut(),));
            };
            // SAFETY: On the main thread.
            let Some(page) = (unsafe { from.webView() }) else { return finish(false) };
            let (site, saves_from) = (site_of(&page), saves_from.clone());
            if *saves_from.borrow() == site {
                return finish(true);
            }
            // Pages can start one by themselves. Once per site is enough.
            self.ask_once(&page, "This page wants to save a file to Downloads.", move |yes| {
                if yes {
                    saves_from.replace(site.clone());
                }
                finish(yes);
            });
        }

        #[unsafe(method(downloadDidFinish:))]
        fn downloaded(&self, _: &WKDownload) {
            self.say("Saved to Downloads".into());
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn download_failed(&self, _: &WKDownload, error: &NSError, _: Option<&objc2_foundation::NSData>) {
            self.say(format!("Not saved: {}", error.localizedDescription()));
        }
    }

    unsafe impl WKUIDelegate for Opener {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create(
            &self,
            _: &WKWebView,
            configuration: &WKWebViewConfiguration,
            _: &WKNavigationAction,
            _: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let page = page(configuration);
            let sent = self.ivars().wishes.unbounded_send(Wish::Open(page.clone()));
            sent.is_ok().then_some(page)
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn alert(&self, page: &WKWebView, text: &NSString, _: &WKFrameInfo, done: &DynBlock<dyn Fn()>) {
            let done = done.copy();
            ask(page, &text.to_string(), false, None, move |_| done.call(()));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn confirm(&self, page: &WKWebView, text: &NSString, _: &WKFrameInfo, done: &DynBlock<dyn Fn(Bool)>) {
            let done = done.copy();
            ask(page, &text.to_string(), true, None, move |answer| done.call((answer.is_some().into(),)));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn prompt(
            &self,
            page: &WKWebView,
            text: &NSString,
            usual: Option<&NSString>,
            _: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let done = done.copy();
            let usual = usual.map_or_else(NSString::new, |usual| usual.retain());
            ask(page, &text.to_string(), true, Some(&usual), move |answer| {
                let answer = answer.map(|answer| NSString::from_str(&answer));
                done.call(
                    (answer.as_ref().map_or(std::ptr::null_mut(), |answer| Retained::as_ptr(answer).cast_mut()),),
                );
            });
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn choose_files(
            &self,
            page: &WKWebView,
            wanted: &WKOpenPanelParameters,
            _: &WKFrameInfo,
            done: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let Some(window) = page.window() else { return done.call((std::ptr::null_mut(),)) };
            let panel = NSOpenPanel::openPanel(main_thread());
            // SAFETY: On the main thread.
            unsafe {
                panel.setAllowsMultipleSelection(wanted.allowsMultipleSelection());
                panel.setCanChooseDirectories(wanted.allowsDirectories());
            }
            let (done, chosen) = (done.copy(), panel.clone());
            let ended = RcBlock::new(move |response: NSModalResponse| {
                let files = (response == NSModalResponseOK).then(|| chosen.URLs());
                done.call((files.as_ref().map_or(std::ptr::null_mut(), |files| Retained::as_ptr(files).cast_mut()),));
            });
            panel.beginSheetModalForWindow_completionHandler(&window, &ended);
        }

        #[unsafe(method(webViewDidClose:))]
        fn closed(&self, page: &WKWebView) {
            self.ivars().wishes.unbounded_send(Wish::Close(page.retain())).ok();
        }
    }
);

impl Opener {
    /// Asks unless something is asked already; a page could go on without end.
    fn ask_once(&self, page: &WKWebView, text: &str, done: impl Fn(bool) + 'static) {
        let asking = self.ivars().asking.clone();
        if asking.replace(true) {
            return done(false);
        }
        ask(page, text, true, None, move |answer| {
            asking.set(false);
            done(answer.is_some());
        });
    }

    fn say(&self, text: String) {
        self.ivars().wishes.unbounded_send(Wish::Say(text)).ok();
    }
}

fn page(configuration: &WKWebViewConfiguration) -> Retained<WKWebView> {
    let mtm = main_thread();
    // SAFETY: On the main thread, with a configuration that is alive.
    unsafe {
        let page =
            WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), rect(0., 0., 1100., 760.), configuration);
        page.setAllowsBackForwardNavigationGestures(true);
        page.setAllowsMagnification(true);
        // Right click, Inspect Element: these are mostly pages being made.
        page.setInspectable(true);
        page
    }
}

pub struct Web {
    pane: Pane,
    page: Retained<WKWebView>,
    /// How much larger or smaller than usual someone wants it.
    zoom: Cell<f64>,
    /// The size of a screen it is shown at, in the middle of its room.
    screen: Cell<Option<(f32, f32)>>,
    /// By so much that is made smaller.
    scale: Cell<f64>,
    /// Something of ours is over it, and what it looked like when that came.
    is_covered: Cell<bool>,
    still: Rc<RefCell<Option<Arc<gpui::RenderImage>>>>,
    /// The same for when all tabs are shown, which the page needs not be in sight for.
    glanced: Rc<RefCell<Option<Arc<gpui::RenderImage>>>>,
    glances: Cell<bool>,
    /// Where scripts for agents run. Without it here, WebKit forgets what they
    /// left for the next one.
    world: Retained<WKContentWorld>,
    /// The page only knows it weakly.
    _opener: Retained<Opener>,
}

impl Web {
    /// It ends when it is dropped.
    pub fn close(&self) {}

    /// With `own`, the cookies and sign-ins of that folder alone.
    pub fn new(wishes: UnboundedSender<Wish>, own: Option<&str>, window: &Window) -> Option<Self> {
        // SAFETY: On the main thread, with a configuration of its own.
        let configuration = unsafe {
            let configuration = WKWebViewConfiguration::new(main_thread());
            let profile = own.filter(|_| objc2::available!(macos = 14.0)).and_then(profile_of);
            if let Some(profile) = profile {
                let store = WKWebsiteDataStore::dataStoreForIdentifier(&profile, main_thread());
                configuration.setWebsiteDataStore(&store);
            }
            // Only a click opens another tab.
            configuration.preferences().setJavaScriptCanOpenWindowsAutomatically(false);
            configuration.preferences().setElementFullscreenEnabled(true);
            configuration.setApplicationNameForUserAgent(Some(&NSString::from_str(browser_name())));
            let watches = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(main_thread()),
                &NSString::from_str(include_str!("watch.js")),
                WKUserScriptInjectionTime::AtDocumentStart,
                true,
            );
            configuration.userContentController().addUserScript(&watches);
            configuration
        };
        Self::of(page(&configuration), wishes, window)
    }

    /// Puts a page that another one opened into the window.
    pub fn of(page: Retained<WKWebView>, wishes: UnboundedSender<Wish>, window: &Window) -> Option<Self> {
        let opener = Opener::alloc(main_thread()).set_ivars(Asked {
            wishes,
            asking: Rc::default(),
            saves_from: Rc::default(),
            crashes: Cell::default(),
        });
        // SAFETY: `NSObject` has this initializer.
        let opener: Retained<Opener> = unsafe { msg_send![super(opener), init] };
        // SAFETY: On the main thread, and it lives as long as the page is here.
        unsafe {
            page.setUIDelegate(Some(ProtocolObject::from_ref(&*opener)));
            page.setNavigationDelegate(Some(ProtocolObject::from_ref(&*opener)));
        }
        Some(Self {
            pane: Pane::new(Retained::into_super(page.clone()), window)?,
            page,
            zoom: Cell::new(1.),
            screen: Cell::new(None),
            scale: Cell::new(1.),
            is_covered: Cell::new(false),
            still: Rc::default(),
            glanced: Rc::default(),
            glances: Cell::new(false),
            // SAFETY: On the main thread.
            world: unsafe { WKContentWorld::worldWithName(&NSString::from_str("tive"), main_thread()) },
            _opener: opener,
        })
    }

    pub fn is(&self, page: &WKWebView) -> bool {
        std::ptr::eq(&*self.page, page)
    }

    pub fn load(&self, address: &str) {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) {
            // SAFETY: On the main thread, as are all calls below.
            unsafe { self.page.loadRequest(&NSURLRequest::requestWithURL(&url)) };
        }
    }

    pub fn visit(&self) -> Visit {
        self.fit();
        // SAFETY: As above.
        unsafe {
            Visit {
                address: self
                    .page
                    .URL()
                    .and_then(|url| url.absoluteString())
                    .map(|s| s.to_string())
                    .filter(|address| address != "about:blank")
                    .unwrap_or_default(),
                title: self.page.title().map(|title| title.to_string()).unwrap_or_default(),
                loading: self.page.isLoading(),
                can_go_back: self.page.canGoBack(),
                can_go_forward: self.page.canGoForward(),
            }
        }
    }

    /// Ends the process that shows it, as a crash would, for tests.
    #[cfg(feature = "pictures")]
    pub fn crash(&self) {
        // SAFETY: WebKit has had this for its own tests for years; it takes and gives nothing.
        unsafe {
            if msg_send![&*self.page, respondsToSelector: objc2::sel!(_killWebContentProcess)] {
                let () = msg_send![&*self.page, _killWebContentProcess];
            }
        }
    }

    /// Runs a script as if someone had clicked, for tests.
    pub fn run(&self, script: &str) {
        // SAFETY: As above.
        unsafe { self.page.evaluateJavaScript_completionHandler(&NSString::from_str(script), None) };
    }

    /// Runs a script that says something, and hands over what it said.
    /// `apart` keeps it out of reach of the page, which sees the same document
    /// but cannot change what the script uses.
    pub fn ask(&self, script: &str, apart: bool, done: impl Fn(Result<String, String>) + 'static) {
        let done = RcBlock::new(move |answer: *mut AnyObject, error: *mut NSError| {
            // SAFETY: WebKit passes an object or null for each.
            let (answer, error) = unsafe { (answer.as_ref(), error.as_ref()) };
            done(match (answer, error) {
                (Some(answer), _) => {
                    Ok(answer.downcast_ref::<NSString>().map(|text| text.to_string()).unwrap_or_default())
                }
                (_, Some(error)) => Err(error.localizedDescription().to_string()),
                _ => Ok(String::new()),
            });
        });
        // SAFETY: As above.
        unsafe {
            let script = NSString::from_str(script);
            if apart {
                let world = self.world.clone();
                self.page.evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &script,
                    None,
                    &world,
                    Some(&done),
                );
            } else {
                self.page.evaluateJavaScript_completionHandler(&script, Some(&done));
            }
        };
    }

    /// Whether it plays, listens or looks, or `script` says something.
    pub async fn is_busy(&self, script: &str) -> bool {
        // SAFETY: On the main thread.
        let hears = unsafe {
            self.page.cameraCaptureState() != WKMediaCaptureState::None
                || self.page.microphoneCaptureState() != WKMediaCaptureState::None
        };
        let (send, plays) = futures::channel::oneshot::channel();
        let send = Cell::new(Some(send));
        let done = RcBlock::new(move |state: WKMediaPlaybackState| {
            let _ = send.take().map(|send| send.send(state == WKMediaPlaybackState::Playing));
        });
        // SAFETY: As above.
        unsafe { self.page.requestMediaPlaybackStateWithCompletionHandler(&done) };
        let (send, said) = futures::channel::oneshot::channel();
        let send = Cell::new(Some(send));
        self.ask(script, true, move |answer| drop(send.take().map(|send| send.send(answer))));
        // One that does not answer is not touched.
        hears || plays.await.unwrap_or(true) || !matches!(said.await, Ok(Ok(said)) if said.is_empty())
    }

    /// What it looks like now.
    pub async fn taken(&self) -> Option<Arc<gpui::RenderImage>> {
        let (send, taken) = futures::channel::oneshot::channel();
        let send = Cell::new(Some(send));
        let taken_now = RcBlock::new(move |image: *mut NSImage, _: *mut NSError| {
            // SAFETY: WebKit passes an image or null.
            let png = unsafe { image.as_ref() }.and_then(png);
            drop(send.take().map(|send| send.send(png)));
        });
        // SAFETY: As above.
        unsafe { self.page.takeSnapshotWithConfiguration_completionHandler(None, &taken_now) };
        crate::transcript::picture_of(&taken.await.ok()??, (1200., 1200.))
    }

    /// Where it is, how it came there and how far down, to be given to another page.
    pub fn state(&self) -> Option<Retained<AnyObject>> {
        // SAFETY: As above.
        unsafe { self.page.interactionState() }
    }

    pub fn set_state(&self, state: &AnyObject) -> bool {
        // SAFETY: It came from `state` of another page, and is what WebKit made there.
        unsafe {
            self.page.setInteractionState(Some(state));
            self.page.URL().is_some()
        }
    }

    /// Pointing at a thing: `pick`, `picked` or `unpick`.
    pub fn point(&self, what: &str, done: impl Fn(Result<String, String>) + 'static) {
        self.ask(&format!("(() => {{ {}\nreturn {what}() ?? ''; }})()", include_str!("pick.js")), true, done);
    }

    /// Where it is, for tests.
    pub fn describe(&self) -> String {
        format!("hidden: {}, {:?}", self.pane.view.isHidden(), self.pane.frame.get())
    }

    pub fn back(&self) {
        // SAFETY: As above.
        unsafe { self.page.goBack() };
    }

    pub fn forward(&self) {
        // SAFETY: As above.
        unsafe { self.page.goForward() };
    }

    pub fn reload(&self) {
        // SAFETY: As above.
        unsafe { self.page.reload() };
    }

    /// Asks for pages as a phone or as a Mac.
    pub fn set_screen(&self, screen: Option<(f32, f32)>, phone: bool) {
        self.screen.set(screen);
        let name = phone.then(|| NSString::from_str(PHONE));
        // SAFETY: As above.
        let before = unsafe { self.page.customUserAgent() }.map(|name| name.to_string()).unwrap_or_default();
        if before == name.as_ref().map(|name| name.to_string()).unwrap_or_default() {
            return;
        }
        // SAFETY: As above.
        unsafe {
            self.page.setCustomUserAgent(name.as_deref());
            self.page.reloadFromOrigin();
        }
    }

    /// One step larger or smaller, or back to the usual size.
    pub fn zoom(&self, step: f64) {
        self.zoom.set(if step == 0. { 1. } else { (self.zoom.get() * step).clamp(0.3, 4.) });
        self.fit();
    }

    /// Most sites are made for whole windows and look huge in a narrow panel. What
    /// runs on this machine is shown as it is: someone is working on it.
    fn fit(&self) {
        // SAFETY: As above.
        unsafe {
            let host = self.page.URL().and_then(|url| url.host()).map(|host| host.to_string()).unwrap_or_default();
            let ours = host == "localhost" || host.ends_with(".local") || host.parse::<std::net::IpAddr>().is_ok();
            let phone = self.screen.get().is_some();
            let width = self.page.frame().size.width / self.scale.get();
            let usual = if ours || phone || width < 1. { 1. } else { (width / WHOLE).clamp(SMALLEST, 1.) };
            let zoom = usual * self.zoom.get() * self.scale.get();
            if (self.page.pageZoom() - zoom).abs() > 0.005 {
                self.page.setPageZoom(zoom);
            }
        }
    }

    pub fn focus(&self) {
        self.pane.focus(&self.page);
    }

    /// Hands over a picture of what is in sight, as PNG.
    pub fn picture(&self, done: impl Fn(Vec<u8>) + 'static) {
        let taken = RcBlock::new(move |image: *mut NSImage, _: *mut NSError| {
            // SAFETY: WebKit passes an image or null.
            if let Some(png) = unsafe { image.as_ref() }.and_then(png) {
                done(png);
            }
        });
        // SAFETY: As above.
        unsafe { self.page.takeSnapshotWithConfiguration_completionHandler(None, &taken) };
    }

    pub fn place(&self, bounds: Bounds<Pixels>, window: &Window) {
        let (bounds, scale) = crate::browser::within(bounds, self.screen.get());
        self.scale.set(scale.into());
        self.pane.place(bounds, window);
    }

    /// On ground that is looked at closer or from further away: it is laid out as if it were not.
    pub fn place_zoomed(&self, bounds: Bounds<Pixels>, zoom: f32, window: &Window) {
        self.scale.set(zoom.into());
        self.pane.place(bounds, window);
        self.fit();
    }

    pub fn set_opacity(&self, opacity: f32) {
        self.pane.set_opacity(opacity);
    }

    pub fn set_visible(&self, visible: bool) {
        // It goes once its picture is there, so that nothing blinks.
        self.pane.set_visible(visible && !(self.is_covered.get() && self.still.borrow().is_some()));
    }

    /// Its picture, taken now if there is none.
    pub fn glance(&self) -> Option<Arc<gpui::RenderImage>> {
        let known = self.glanced.borrow().clone();
        if self.glances.replace(true) {
            return known;
        }
        let (glanced, wishes) = (self.glanced.clone(), self._opener.ivars().wishes.clone());
        self.picture(move |png| {
            glanced.replace(crate::transcript::picture_of(&png, (1200., 1200.)));
            wishes.unbounded_send(Wish::Draw).ok();
        });
        known
    }

    /// The next look at all tabs wants a new one.
    pub fn stop_glancing(&self) {
        self.glances.set(false);
    }

    pub fn set_covered(&self, covered: bool) {
        if self.is_covered.replace(covered) == covered {
            return;
        }
        self.still.replace(None);
        if !covered || self.pane.view.isHidden() {
            return;
        }
        if self.has_keyboard() {
            self.pane.focus(&self.pane.canvas);
        }
        let (still, wishes) = (self.still.clone(), self._opener.ivars().wishes.clone());
        self.picture(move |png| {
            still.replace(crate::transcript::picture_of(&png, (2000., 2000.)));
            wishes.unbounded_send(Wish::Draw).ok();
        });
    }

    pub fn has_keyboard(&self) -> bool {
        self.pane.has_keyboard()
    }
}

fn png(image: &NSImage) -> Option<Vec<u8>> {
    let bitmap = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &*image.TIFFRepresentation()?)?;
    let options = NSDictionary::<NSString, AnyObject>::new();
    // SAFETY: No properties are given.
    let data = unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &options) }?;
    Some(data.to_vec())
}

#[cfg(test)]
mod tests {

    #[test]
    fn downloads_stay_in_their_folder() {
        let name = |given: &str| crate::files::place_for(given).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name("../../.zshrc-of-nobody"), ".zshrc-of-nobody");
        assert_eq!(name("never-there.tar.gz"), "never-there.tar.gz");
        assert!(crate::files::place_for("a/b").parent().unwrap().ends_with("Downloads"));
    }
}
