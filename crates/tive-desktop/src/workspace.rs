//! The window: which chat is open, what floats over it, and what every
//! shortcut does.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use futures::StreamExt as _;
use gpui::{
    AnimationExt as _, Bounds, ClipboardEntry, Context, Entity, ExternalPaths, FocusHandle, FontWeight, Image,
    ImageFormat, KeyDownEvent, MouseButton, ObjectFit, PathPromptOptions, Render, ScrollHandle, StyleRefinement,
    Subscription, SystemNotification, Window, div, img, point, prelude::*, px, size,
};
use serde_json::{Value, json};
use tive_core::client::Event;
use tive_core::replica::{Change, Dialog, Found, Model, Replica, Start, Totals};

use crate::beside::{Column, fades};
use crate::beside::{chat_handle, stand_in};
use crate::blocks::{Block, Blocks, Drawn};
use crate::browser::Browser;
use crate::changes::Changes;
use crate::computers::Connected;
use crate::files::Files;
use crate::find::Find;
use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::keys::{self, FocusNext, FocusPrevious, InParallel, *};
use crate::lang::tr;
use crate::mac::{self, ComposerEvent, Control, MenuKey};
use crate::motion::{self, Glide, between};
use crate::palette::{
    Kind, Palette, SlashMenu, access_label, capitalized, folder_name, own_command, short_model, tidy_title,
};
use crate::panel::Tool;
use crate::panel::placed;
use crate::panes::Web;
use crate::prefs::{self, Prefs};
use crate::projects::{IconPanel, Logos};
use crate::schedules::ScheduleForm;
use crate::settings::SettingsTab;
use crate::sidebar::{self, Listed, Mark, RowMenu, Sidebar, ago, drag_window};
use crate::terminal::Terminals;
use crate::theme::{COLUMN, Theme};
use crate::transcript::Transcript;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::welcome::Progress;
use tive_core::layout::{Rect, Side};

pub const HEADER: f32 = 52.;
/// What the buttons of the window take at the left, on a Mac.
pub const LIGHTS: f32 = if cfg!(mac) { 88. } else { 12. };
/// Largest file attached to a message.
const MAX_ATTACHMENT: u64 = 12 * 1024 * 1024;
const MAX_TEXT_ATTACHMENT: u64 = 512 * 1024;
/// Between the page and the edge of the window.
const GAP: f32 = 8.;
pub const RADIUS: f32 = 12.;
/// The line at the top of the page.
pub const TITLE: f32 = 36.;
const LONGEST_TITLE: f32 = 340.;
/// How far fingers go until it counts.
const PINCH: f32 = 0.3;
const SWIPE: f32 = 130.;
/// What the buttons of the window and ours take up when there is no sidebar.
const BUTTONS: f32 = LIGHTS + 66.;
/// Below the composer.
pub const MARGIN: f32 = 14.;
/// Chats offered below the composer of a new one.
const RECENT: usize = 3;

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Chat,
    Schedules,
    Agents,
    Settings,
    Welcome,
}

pub struct Attachment {
    name: String,
    pub mime: &'static str,
    /// Base64 for an image, the text itself for a text file.
    pub data: String,
    preview: Option<Arc<Image>>,
}

/// What a button on a toast does.
#[derive(Clone)]
enum ToastAct {
    Copy(String),
    /// Brings back a closed terminal.
    Reopen(String),
    UndoClose,
    /// Programs in terminals may always tell what they have to say.
    AllowNotices,
    /// Ends something that goes on unseen, by its id.
    End(String),
    /// All of a project, by its folder.
    UndoProject(String),
}

pub struct Workspace {
    pub transcript: Entity<Transcript>,
    /// The chats on screen, from left to right.
    pub columns: Vec<Column>,
    /// The one looked at, whose `transcript` this is.
    pub active: u64,
    /// The one whose connection has the terminals and the browser.
    pub home: u64,
    pub columns_made: u64,
    pub page: Page,
    pub palette: Option<Palette>,
    /// What `ssh` wants to know, the first one first.
    pub ssh_asked: crate::ssh_asks::AllAsked,
    pub new_server: Option<crate::kit::NewServer>,
    /// A server that only one agent has, which a click removed almost.
    pub sure_server: Option<String>,
    pub all_skills: bool,
    /// The number that is on the icon of the app.
    pub on_icon: usize,
    /// Files that were found for what is typed into “go to anything”.
    pub found_files: Vec<String>,
    pub paths: crate::quick_look::Paths,
    /// The agents that get the same task.
    pub comparing: Vec<String>,
    /// Those of the project on GitHub, or why they are not known. None while it is asked.
    pub issues: Option<(Vec<tive_core::replica::Issue>, Option<String>)>,
    pub slash: Option<SlashMenu>,
    pub row_menu: Option<RowMenu>,
    pub settings_tab: SettingsTab,
    pub making: Option<crate::looks::Making>,
    pub new_agent: Option<crate::settings::NewAgent>,
    pub progress: Progress,
    /// Since when the bridge does not answer.
    pub lost_since: Option<std::time::Instant>,
    /// By the user, who then knows why nothing works.
    pub bridge_stopped: bool,
    /// The bridge was compared with the one in the app.
    pub checked_bridge: bool,
    /// While the first start is on screen.
    pub terminals: Terminals,
    /// The earlier message being written again.
    /// Stopping the bridge was asked for once.
    pub stopping_bridge: bool,
    /// All that the chat started is shown, not only the first few.
    pub all_blocks: bool,
    /// All messages that wait are shown, not only how many there are.
    pub all_queued: bool,
    pub editing: Option<String>,
    /// What the agent did to files since goes back as well.
    pub undoes_files: bool,
    pub message_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    pub usage_open: bool,
    /// Where everything is on the page.
    pub blocks: Blocks,
    /// The tool that was shown last.
    pub last_tool: Tool,
    /// What was beside the chats until the panel was closed.
    pub put_away: Option<tive_core::layout::Layout>,
    /// The layout before and after all terminals or all pages were put away.
    pub tool_away: Option<(Tool, tive_core::layout::Layout, tive_core::layout::Layout)>,
    /// The layout of the bridge that is followed.
    pub followed: crate::tabs::Followed,
    /// The menu of a tab, by its place, and where it was asked for.
    /// That of a block, by what the layout calls it.
    pub block_menu: Option<(String, gpui::Point<gpui::Pixels>)>,
    pub tab_menu: Option<(usize, gpui::Point<gpui::Pixels>)>,
    /// Tabs that were picked with the command key.
    pub tabs_picked: std::collections::BTreeSet<usize>,
    /// The tab that this window was opened for.
    pub tab_first: Option<usize>,
    /// A block that another window sent here, to be shown once the layout has it.
    pub block_wanted: Option<String>,
    /// What was arranged around the chats of each computer that is not looked at just now.
    pub arranged: std::collections::HashMap<Option<String>, tive_core::layout::Layout>,
    /// Tools of those that are kept in sight, which ones are, and whose are being drawn right now.
    pub aside: std::collections::HashMap<u64, crate::aside::Aside>,
    pub staying: Vec<Tool>,
    pub drawn_there: Option<u64>,
    pub aside_seen: crate::aside::Seen,
    /// What was closed lately, the last one at the end.
    pub closed: Vec<crate::tabs::Closed>,
    /// The chats and tabs that were looked at, in order.
    pub trail: tive_core::trail::Trail<(String, usize)>,
    /// The block that the mouse was over last.
    pub pointed: Option<String>,
    /// The corner of the page in the window.
    pub page_at: (f32, f32),
    /// Chats, settings and the other pages, one after another, and those of the settings.
    page_turn: motion::Turn,
    settings_turn: motion::Turn,
    chat_turn: motion::Turn,
    pub changes: Option<Changes>,
    pub files: Option<Files>,
    pub browser: Option<Browser>,
    /// Of plugins.
    pub views: crate::plugins::Views,
    /// Blocks that lie in those.
    pub held: crate::held::HeldBlocks,
    /// Where the next block goes, and which kind is waited for.
    pub offered: crate::offer::Offered,
    pub gate: Option<Arc<tive_core::gate::Gate>>,
    /// Chat, totals and whether it was busy when they were last asked for.
    changes_seen: (Option<String>, Option<Totals>, bool),
    pub icon_panel: Option<IconPanel>,
    /// What was closed a moment ago, and is still going.
    gone: Closing,
    pub palette_gone: Option<(Palette, std::time::Instant)>,
    pub logos: Logos,
    pub form: Option<ScheduleForm>,
    /// The schedule whose Delete was clicked once.
    pub deleting: Option<String>,
    /// The phone whose Remove was clicked once.
    pub removing_phone: Option<String>,
    /// The shortcut waiting for new keys.
    pub recording: Option<&'static str>,
    /// Keys of the file that are on until escape.
    pub mode: Option<String>,
    /// What the first start offers to bring over.
    pub offers: Vec<crate::first::Offer>,
    /// What hides, but shows as long as the mouse is there.
    pub peeks: Option<crate::tabs::Peek>,
    /// How far two fingers went apart, or to the side, since they were put down.
    pinched: f32,
    swiped: f32,
    /// Only chats that work, or only those that wait.
    pub filter: Option<Mark>,
    pub show_archived: bool,
    pub show_later: bool,
    /// Chats in which the search was said, and what was searched.
    pub heard: (String, Vec<Found>),
    pub find: Option<Find>,
    /// Projects whose every chat is listed.
    pub unfolded: HashSet<String>,
    /// Chats in the list whose helpers are shown below them.
    pub with_helpers: HashSet<String>,
    /// The column that chats of helpers open in.
    pub side_chat: Option<u64>,
    /// Which tab of what was started here is looked at.
    pub started_tab: Option<crate::waiting::Group>,
    pub show_older: bool,
    /// How wide the sidebar is while its edge is being dragged.
    pub resizing: Option<f32>,
    pub sidebar: Entity<Sidebar>,
    pub sidebar_scroll: ScrollHandle,
    pub listed: Listed,
    /// What is typed above the list of chats, and which result is chosen.
    pub search: Entity<TextInput>,
    pub found: usize,
    /// Chats that finished while nobody was looking.
    pub unseen: HashSet<String>,
    pub attachments: Vec<Attachment>,
    /// The bridge knows that something is being typed in this chat.
    warmed: bool,
    /// What was typed but not sent, by chat.
    pub drafts: HashMap<String, String>,
    saving_draft: Option<gpui::Task<()>>,
    toast: Option<(u64, String)>,
    /// What a button on that toast does.
    toast_act: Option<ToastAct>,
    toasts: u64,
    pub focus: FocusHandle,
    /// The first thing in a menu that was opened by keyboard.
    pub menu_focus: FocusHandle,
    pub composer: Option<mac::Composer>,
    pub composer_at: ComposerAt,
    /// 1 while the sidebar shows, and 1 while a new chat waits for its first
    /// message; in between on the way there.
    sidebar_shown: Glide,
    /// Where that glides to.
    list_will_show: f32,
    welcoming: Glide,
    pub sidebar_glass: Option<gpui::NativeView>,
    /// How much that blurs.
    blur: String,
    /// The one whose chats these are; none for the one this runs on.
    pub computer: Option<String>,
    /// Why it does not let this app in.
    pub refused: Option<String>,
    /// Ports of the computer looked at that are ports here.
    pub forwards: crate::computers::Forwards,
    pub adding: Option<crate::computers::Adding>,
    pub new_guest: Option<crate::guests::NewGuest>,
    /// Someone speaks, or did a moment ago.
    pub voice: Option<crate::voice::Voice>,
    /// The microphone was pressed before it was known what listens.
    pub wants_voice: bool,
    pub speech_key: Option<crate::voice::KeyField>,
    /// Reads an answer, until it is done or this is gone.
    pub voice_aloud: Option<crate::aloud::Voice>,
    pub talking: Option<crate::talk::Talking>,
    /// The folder of another computer being looked into.
    pub browsing: Option<Value>,
    /// The chat to start with.
    wanted: Option<String>,
    /// The first window speaks for all: only it notifies.
    is_first: bool,
    _recorder: Subscription,
    _search: Subscription,
}

/// Where the composer is in the window.
#[derive(Clone, Copy, Default)]
pub struct ComposerAt {
    pub left: f32,
    pub top: f32,
    pub width: f32,
}

impl Workspace {
    pub fn new(
        connected: Connected,
        computer: Option<String>,
        wanted: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_first = cx.windows().len() <= 1;
        let transcript = match is_first {
            true => {
                let wanted = wanted.clone().or_else(|| std::env::var("TIVE_OPEN").ok()).filter(|sid| !sid.is_empty());
                crate::kept::transcript(computer.as_deref(), wanted.as_deref(), cx)
            }
            false => cx.new(Transcript::new),
        };
        cx.on_app_quit(|this, cx| {
            this.keep_screen(true, cx);
            async {}
        })
        .detach();
        let this_view = cx.entity();
        cx.observe_window_appearance(window, |_, _, cx| cx.notify()).detach();
        // What can follow the first of several keys.
        cx.observe_pending_input(window, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.wake_connections();
                this.look_at_computers_again(cx);
                this.offer_actions();
                // The system may have been set to something else meanwhile.
                let prefs = cx.global::<Prefs>().clone();
                prefs.take_effect();
                crate::looks::follow(&prefs, cx);
                this.mark_seen(cx);
            } else {
                this.keep_screen(false, cx);
            }
            cx.notify();
        })
        .detach();
        let column = Self::new_column(0, computer.clone(), transcript.clone(), connected, window, cx);
        let (composer_events, received) = futures::channel::mpsc::unbounded();
        Self::listen(received, window, cx, Self::composer_event);
        let (tapped, taps) = futures::channel::mpsc::unbounded();
        cx.on_system_notification_response(move |response, cx| {
            // An answer needs no window; the notice itself leads to the chat.
            if response.action_id.is_none() {
                cx.activate(true);
            }
            tapped.unbounded_send((response.tag.to_string(), response.action_id.map(|id| id.to_string()))).ok();
        });
        Self::listen(taps, window, cx, |this, (sid, answer): (String, Option<String>), window, cx| match answer {
            Some(answer) => this.answer_notice(&sid, &answer),
            None => match sid.strip_prefix(crate::terminal::NOTICE) {
                Some(terminal) => this.go_to_terminal(terminal, window, cx),
                None => this.open(&sid, window, cx),
            },
        });

        let this = cx.weak_entity();
        let ours = window.window_handle();
        let recorder = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != ours {
                return;
            }
            this.update(cx, |this, cx| {
                this.key_of_mode(&event.keystroke, window, cx);
                this.key_of_menu(&event.keystroke, window, cx);
                this.record(&event.keystroke, cx);
            })
            .ok();
        });
        let search = cx.new(|cx| TextInput::new("Search chats", "", cx));
        let searches = cx.subscribe_in(&search, window, |this, _, event: &InputEvent, window, cx| {
            this.search_event(event, window, cx);
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let composer = mac::Composer::new(window, composer_events);
        if let Some(composer) = &composer {
            composer.focus();
        }
        let mut this = Self {
            transcript,
            columns: vec![column],
            active: 0,
            home: 0,
            columns_made: 0,
            page: Page::Chat,
            palette: None,
            ssh_asked: Default::default(),
            issues: None,
            comparing: Vec::new(),
            found_files: Vec::new(),
            paths: Default::default(),
            on_icon: 0,
            new_server: None,
            sure_server: None,
            all_skills: false,
            slash: None,
            row_menu: None,
            settings_tab: SettingsTab::default(),
            making: None,
            new_agent: None,
            progress: Progress::default(),
            lost_since: None,
            bridge_stopped: false,
            checked_bridge: false,
            terminals: Terminals::default(),
            stopping_bridge: false,
            all_blocks: false,
            all_queued: false,
            editing: None,
            undoes_files: false,
            message_menu: None,
            usage_open: false,
            blocks: Blocks::default(),
            last_tool: Tool::Changes,
            put_away: None,
            tool_away: None,
            followed: crate::tabs::Followed::default(),
            tab_menu: None,
            block_menu: None,
            tabs_picked: Default::default(),
            tab_first: None,
            block_wanted: None,
            arranged: Default::default(),
            aside: Default::default(),
            staying: Vec::new(),
            drawn_there: None,
            aside_seen: Default::default(),
            closed: Vec::new(),
            trail: Default::default(),
            pointed: None,
            page_at: (0., 0.),
            page_turn: Default::default(),
            settings_turn: Default::default(),
            chat_turn: Default::default(),
            changes: None,
            files: None,
            browser: None,
            views: Default::default(),
            held: Default::default(),
            offered: Default::default(),
            gate: None,
            changes_seen: Default::default(),
            icon_panel: None,
            gone: Closing::default(),
            palette_gone: None,
            logos: Logos::default(),
            form: None,
            deleting: None,
            removing_phone: None,
            recording: None,
            mode: None,
            offers: Vec::new(),
            peeks: None,
            pinched: 0.,
            swiped: 0.,
            filter: None,
            show_archived: false,
            show_later: false,
            heard: Default::default(),
            find: None,
            unfolded: HashSet::new(),
            with_helpers: HashSet::new(),
            side_chat: None,
            started_tab: None,
            show_older: false,
            resizing: None,
            sidebar: cx.new(|cx| Sidebar::new(&this_view, cx)),
            sidebar_scroll: ScrollHandle::new(),
            listed: Listed::default(),
            search,
            found: 0,
            unseen: HashSet::new(),
            attachments: Vec::new(),
            warmed: false,
            drafts: prefs::load_drafts(),
            saving_draft: None,
            toast: None,
            toast_act: None,
            toasts: 0,
            menu_focus: cx.focus_handle(),
            focus,
            composer,
            composer_at: ComposerAt::default(),
            sidebar_shown: Glide::default(),
            list_will_show: 1.,
            welcoming: Glide::default(),
            sidebar_glass: None,
            blur: String::new(),
            computer,
            refused: None,
            forwards: Default::default(),
            adding: None,
            new_guest: None,
            voice: None,
            wants_voice: false,
            speech_key: None,
            voice_aloud: None,
            talking: None,
            browsing: None,
            wanted,
            is_first,
            _recorder: recorder,
            _search: searches,
        };
        this.blocks.restore(cx.global::<Prefs>().blocks.clone(), this.active);
        if this.is_first_start() {
            this.install_bridge(window, cx);
        }
        if this.is_first && !cx.global::<Prefs>().welcomed {
            Prefs::change(cx, |prefs| prefs.welcomed = true);
            this.show_welcome(window, cx);
        }
        if this.is_first && std::env::var_os("TIVE_BACKGROUND").is_none() {
            this.says_when_used(window, cx);
        }
        this
    }

    pub fn listen<T: 'static>(
        mut events: impl futures::Stream<Item = T> + Unpin + 'static,
        window: &Window,
        cx: &mut Context<Self>,
        mut handle: impl FnMut(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update_in(cx, |this, window, cx| handle(this, event, window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    // --- the bridge ---

    /// Something for the chat looked at.
    pub fn bridge_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let had_question = self.transcript.read(cx).answer_field().is_some();
        match &event {
            Event::Connected => {
                if self.active == self.home {
                    self.forget_terminals();
                    self.offer_browser(cx);
                }
                self.computer_answered(None, cx);
                self.connection_changed(true, cx);
            }
            Event::Refused(why) => {
                self.computer_answered(Some(why), cx);
                self.connection_changed(false, cx);
            }
            Event::Disconnected(_) => {
                self.voice_interrupted();
                self.connection_changed(false, cx);
            }
            Event::Frame(_) => {}
        }
        let changes = self.replica(cx, |replica| replica.hear(event));
        let mut stale = false;
        for change in changes {
            match change {
                Change::Toast(text) => self.show_toast(text, cx),
                Change::TerminalClosed(id, name) => self.show_closed(id, &name, cx),
                Change::Clients | Change::Returns => cx.notify(),
                Change::Asked(frame) if self.active == self.home => self.device_asked(&frame, window, cx),
                Change::ProjectClosed(folder, name) => {
                    self.show_toast_with(format!("Closed {name}"), Some(ToastAct::UndoProject(folder)), cx);
                }
                // What was asked there can be asked in another way.
                Change::Views => self.views_listed(cx),
                Change::Plugins => self.kinds_changed(cx),
                Change::Registry(listed, problem) => self.show_registry(listed, problem, cx),
                Change::AgentAdded(name) => self.agent_was_added(&name, cx),
                Change::WentBack(text) => {
                    if let Some(composer) = self.composer.as_ref().filter(|composer| composer.text().trim().is_empty())
                    {
                        composer.set_text(&text);
                    }
                }
                Change::Sessions => {
                    self.meet_projects(window, cx);
                    self.update_bridge(cx);
                    self.open_first(window, cx);
                }
                Change::Found { query, chats, .. } => {
                    if self.search.read(cx).text().trim() == query {
                        self.heard = (query, chats);
                    }
                }
                Change::Matches { query, at } => self.found_matches(query, at, cx),
                Change::Inserted { at: 0, .. } if self.find.is_some() => self.show_match(cx),
                Change::Files { query, files } => {
                    self.files_found(&query, &files, cx);
                    self.files_for_palette(&query, &files, cx);
                    self.show_files(&query, files, cx);
                }
                Change::Site(address) => {
                    self.new_page(window, cx);
                    self.visit(&address, window, cx);
                }
                Change::File(frame) => self.file_answered(&frame, window, cx),
                Change::View(id) => self.view_changed(&id, cx),
                Change::Plugin(frame) => self.plugin_said(&frame, window, cx),
                Change::Servers(frame) => self.servers_found(&frame, window, cx),
                Change::Speech if self.wants_voice => self.start_voice(window, cx),
                Change::Speech => cx.notify(),
                Change::Transcribed(frame) => self.voice_written(&frame, window, cx),
                Change::Listing(frame) => self.folders_listed(&frame, window, cx),
                Change::Pages if self.active == self.home => self.pages_listed(cx),
                Change::Layouts if self.active == self.home => self.layouts_listed(window, cx),
                Change::Layout(frame) if self.active == self.home => self.layout_said(&frame, window, cx),
                Change::Board if self.active == self.home => self.board_told(window, cx),
                Change::Page(frame) if self.active == self.home => self.page_said(&frame, window, cx),
                Change::BrowserAsk(frame) if self.active == self.home => self.browser_asked(frame, window, cx),
                Change::AppAsk(frame) if self.active == self.home => self.action_asked(&frame, window, cx),
                Change::PictureAsk(frame) if self.active == self.home => self.picture_asked(frame, window, cx),
                Change::Terminals => self.terminals_listed(window, cx),
                // One just started answers whoever asked for it.
                Change::Comments => self.comments_told(cx),
                Change::Kit => self.kit_told(cx),
                Change::Settings => self.looks_told(cx),
                Change::Looks => self.looks_listed(cx),
                Change::Report(text) => {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    self.show_toast("Copied. Read it before you send it to someone".into(), cx);
                }
                Change::Issues(issues, problem) => self.issues_listed(issues, problem, cx),
                Change::Terminal(frame) if self.active == self.home || frame["type"] == "terminal_started" => {
                    self.terminal_said(&frame, cx);
                }
                Change::TerminalNotice(frame) if self.active == self.home => self.program_tells(&frame, window, cx),
                Change::Git(frame) => self.git_answered(&frame, cx),
                // The bridge has just counted, so a turn is over or a file changed.
                Change::Meta => stale = true,
                Change::Reset => stale = true,
                Change::ScheduleSaved => self.schedule_saved(cx),
                Change::Done { sid, title, snippet } => self.finished(sid, title, snippet, window, cx),
                Change::Needs { sid, title, what, .. } if self.is_looked_at(&sid, window, cx) => {
                    mac::announce(&format!("{title} needs you. {what}"));
                }
                Change::Needs { sid, title, what, asks } if !self.is_looked_at(&sid, window, cx) => {
                    self.tell(true, sid, format!("{title} needs you"), what, asks, cx);
                }
                _ => {}
            }
        }
        if stale && self.shows_a_tool() {
            let replica = &self.transcript.read(cx).replica;
            let now = (replica.open.clone(), replica.meta.changes, replica.meta.busy);
            if now.0.is_some() && self.changes_seen != now {
                self.changes_seen = now;
                self.refresh_panel(cx);
            }
        }
        if !had_question
            && self.page == Page::Chat
            && let Some(field) = self.transcript.read(cx).answer_field()
        {
            if let Some(composer) = &self.composer {
                composer.blur();
            }
            window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx), cx);
        }
        self.sync_layout(window, cx);
        self.count_on_icon(cx);
        self.tell_outside(cx);
        self.flush(cx);
    }

    /// Another chat is looked at, which nothing is known about yet.
    pub fn chat_changed(&mut self) {
        self.changes_seen = Default::default();
        self.warmed = false;
    }

    pub fn refresh_panel(&mut self, cx: &mut Context<Self>) {
        if self.shows_tool(Tool::Changes) || self.shows_tool(Tool::Files) || self.has_pull_block() {
            self.refresh_changes(cx);
        }
        if self.has_pull_block() {
            self.refresh_pull(cx);
        }
        if self.shows_tool(Tool::Files) {
            self.refresh_files(cx);
        }
        if self.shows_tool(Tool::Browser) {
            self.refresh_browser(cx);
        }
    }

    /// Runs something against the replica; the transcript redraws the result.
    pub fn replica(&mut self, cx: &mut Context<Self>, run: impl FnOnce(&mut Replica) -> Vec<Change>) -> Vec<Change> {
        self.transcript.update(cx, |t, cx| t.update(run, cx))
    }

    /// At launch, the latest chat, or the one this window was opened for.
    fn open_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The one that was open the last time may have been deleted meanwhile.
        self.replica(cx, |replica| match &replica.open {
            Some(sid) if replica.connected && !replica.is_creating() && !replica.sessions.is_empty() => {
                let is_gone =
                    std::mem::take(&mut replica.was_kept) && !replica.sessions.iter().any(|row| row.sid == *sid);
                if is_gone { replica.close() } else { Vec::new() }
            }
            _ => Vec::new(),
        });
        let replica = &self.transcript.read(cx).replica;
        // One that was chosen on another computer goes before what was open there.
        let is_wanted = |sid: &String| replica.sessions.iter().any(|row| row.sid == *sid);
        if replica.open.is_some() && self.wanted.as_ref().is_some_and(is_wanted) {
            if let Some(sid) = self.wanted.take() {
                self.open(&sid, window, cx);
            }
            return;
        }
        if replica.open.is_some() || replica.is_loading() || replica.is_creating() || !replica.messages.is_empty() {
            return;
        }
        let wanted = self.wanted.take().or_else(|| std::env::var("TIVE_OPEN").ok()).unwrap_or_default();
        let found = replica.sessions.iter().find(|s| !wanted.is_empty() && s.sid.contains(&wanted));
        if let Some(sid) = found.or(replica.sessions.first()).map(|s| s.sid.clone()) {
            let page = self.page;
            self.open(&sid, window, cx);
            self.tools_shown(window, cx);
            self.page = page;
        }
    }

    /// The chat to open once it is known which there are.
    pub fn want(&mut self, sid: String) {
        self.wanted = Some(sid);
    }

    fn is_looked_at(&self, sid: &str, window: &Window, cx: &Context<Self>) -> bool {
        self.is_shown(sid, cx) && self.page == Page::Chat && window.is_window_active()
    }

    fn finished(&mut self, sid: String, title: String, snippet: String, window: &Window, cx: &mut Context<Self>) {
        if self.is_looked_at(&sid, window, cx) {
            return;
        }
        self.unseen.insert(sid.clone());
        let title = title.lines().next().filter(|t| !t.is_empty()).unwrap_or("Chat finished").to_owned();
        self.tell(false, sid, title, snippet, None, cx);
    }

    /// A notice of the system, unless the user wants to hear nothing of that now.
    pub fn tell(
        &self,
        needs: bool,
        sid: String,
        title: String,
        body: String,
        asks: Option<Dialog>,
        cx: &mut Context<Self>,
    ) {
        let replica = &self.transcript.read(cx).replica;
        let now = chrono::Timelike::num_seconds_from_midnight(&chrono::Local::now()) / 60;
        let on = if needs { &replica.needs_on } else { &replica.done_on };
        if matches!(&**on, "phones" | "none") || tive_core::replica::is_quiet(replica.quiet, now as u16) {
            return;
        }
        let prefs = cx.global::<Prefs>();
        if self.is_first && prefs.notifications {
            crate::sound::play(if needs { &prefs.sound_needs } else { &prefs.sound_done });
        }
        // The notification system only accepts a real app.
        let bundled = std::env::current_exe().is_ok_and(|path| path.to_string_lossy().contains(".app/Contents/"));
        if bundled && self.is_first && cx.global::<Prefs>().notifications {
            cx.show_system_notification(SystemNotification {
                tag: sid.into(),
                title: title.into(),
                body: body.into(),
                actions: asks.map(|asks| notice_buttons(&asks)).unwrap_or_default(),
            });
        }
    }

    /// Tells the bridge while someone is at this computer, so that phones do not make a noise
    /// as well. In any app where the system knows that, as notices show over all of them.
    fn says_when_used(&self, window: &mut Window, cx: &mut Context<Self>) {
        const EVERY: Duration = Duration::from_secs(30);
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let there = this.update_in(cx, |this, window, cx| {
                    let is_used = crate::mac::idle().map_or(window.is_window_active(), |idle| idle < 60.);
                    if is_used && cx.global::<Prefs>().notifications {
                        this.request_home(json!({"type": "used"}));
                    }
                });
                if there.is_err() {
                    return;
                }
                cx.background_executor().timer(EVERY).await;
            }
        })
        .detach();
    }

    /// What was pressed in a notice. The bridge takes it only while that question is open.
    fn answer_notice(&self, sid: &str, answer: &str) {
        let Some((dialog, value)) = answer.split_once('\n') else { return };
        let id = uuid::Uuid::new_v4().to_string();
        let command = json!({"type": "notice_answer", "id": id, "sid": sid, "dialog": dialog, "value": value});
        self.request_home(command);
    }

    /// The number on the icon in the Dock: chats that wait for the user.
    fn count_on_icon(&mut self, cx: &Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        let waits = replica.sessions.iter().filter(|row| row.blocked && !row.archived && !row.muted).count();
        let waits = if cx.global::<Prefs>().counts_on_icon { waits } else { 0 };
        if self.is_first && std::mem::replace(&mut self.on_icon, waits) != waits {
            crate::mac::badge(waits);
        }
    }

    pub fn is_first(&self) -> bool {
        self.is_first
    }

    pub fn mark_seen(&mut self, cx: &mut Context<Self>) {
        let open = self.transcript.read(cx).replica.open.clone();
        if self.page == Page::Chat && open.is_some_and(|sid| self.unseen.remove(&sid)) {
            cx.notify();
        }
    }

    /// Hands whatever the replica wants to say to the connection.
    pub fn flush(&mut self, cx: &mut Context<Self>) {
        self.flush_column(self.active, cx);
        cx.notify();
    }

    /// Sends a command about the open chat.
    pub fn command(&mut self, kind: &str, fields: Value, cx: &mut Context<Self>) {
        self.transcript.update(cx, |t, _| t.replica.command(kind, fields));
        self.flush(cx);
    }

    pub fn request(&mut self, command: Value, cx: &mut Context<Self>) {
        self.transcript.update(cx, |t, _| t.replica.request(command));
        self.flush(cx);
    }

    pub fn show_toast(&mut self, text: String, cx: &mut Context<Self>) {
        self.show_toast_with(text, None, cx);
    }

    /// A toast that offers the text a program in the terminal asked to copy.
    pub fn show_toast_copy(&mut self, text: String, copy: String, cx: &mut Context<Self>) {
        self.show_toast_with(text, Some(ToastAct::Copy(copy)), cx);
    }

    /// A terminal was closed, and can come back.
    pub fn show_closed(&mut self, id: String, name: &str, cx: &mut Context<Self>) {
        self.show_toast_with(format!("Closed {name}"), Some(ToastAct::Reopen(id)), cx);
    }

    /// Something that goes on with nothing to see, which can be ended.
    pub fn show_toast_end(&mut self, title: String, id: String, cx: &mut Context<Self>) {
        self.show_toast_with(title, Some(ToastAct::End(id)), cx);
    }

    pub fn show_toast_undo(&mut self, text: String, cx: &mut Context<Self>) {
        self.show_toast_with(text, Some(ToastAct::UndoClose), cx);
    }

    /// What a program said, and whether it may always do so as a notice.
    pub fn show_toast_allow(&mut self, text: String, cx: &mut Context<Self>) {
        self.show_toast_with(text, Some(ToastAct::AllowNotices), cx);
    }

    fn show_toast_with(&mut self, text: String, act: Option<ToastAct>, cx: &mut Context<Self>) {
        let text = crate::lang::tr(text).to_string();
        self.toasts += 1;
        let id = self.toasts;
        mac::announce(&text);
        // Long ones take longer to read.
        let seconds = 4 + text.len() as u64 / 40 + if act.is_some() { 4 } else { 0 };
        self.toast = Some((id, text));
        self.toast_act = act;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(seconds.min(20))).await;
            this.update(cx, |this, cx| {
                if this.toast.take_if(|(shown, _)| *shown == id).is_some() {
                    this.toast_act = None;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    // --- chats ---

    /// Keeps what is typed with the chat it was typed in.
    pub fn stash_draft(&mut self, cx: &Context<Self>) {
        let Some(composer) = &self.composer else { return };
        if let Some(sid) = self.transcript.read(cx).replica.open.clone() {
            match composer.text() {
                text if text.trim().is_empty() => self.drafts.remove(&sid),
                text => self.drafts.insert(sid, text),
            };
            prefs::save_drafts(&self.drafts);
        }
    }

    /// Saves what is typed once nothing was typed for a moment.
    fn save_draft_soon(&mut self, cx: &mut Context<Self>) {
        self.saving_draft = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(800)).await;
            this.update(cx, |this, cx| this.stash_draft(cx)).ok();
        }));
    }

    pub fn open(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        self.recording = None;
        self.unseen.remove(sid);
        // It may be in another tab. After a start, the one that was looked at stays.
        let chat = Block::Chat(self.active).id();
        if self.transcript.read(cx).replica.open.is_some() && !self.blocks.layout.tab().has(&chat) {
            self.blocks.layout.choose(&chat);
        }
        if self.look_at_chat(sid, window, cx) {
            return self.clear_search(cx);
        }
        if self.transcript.read(cx).replica.open.as_deref() != Some(sid) {
            self.stash_draft(cx);
            self.drop_attachments(cx);
            self.warmed = false;
            self.editing = None;
            self.find = None;
            self.transcript.update(cx, |t, _| t.finding.clear());
            self.usage_open = false;
            self.replica(cx, |r| r.open(sid));
            if let Some(composer) = &self.composer {
                composer.set_text(self.drafts.get(sid).map_or("", String::as_str));
            }
        }
        self.flush(cx);
        self.clear_search(cx);
        self.reveal_open(cx);
        self.sync_layout(window, cx);
        self.focus_main(window, cx);
    }

    pub fn new_chat(&mut self, cwd: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.stash_draft(cx);
        self.page = Page::Chat;
        self.drop_attachments(cx);
        // In the same folder as the chat being looked at.
        let cwd = cwd.or_else(|| self.transcript.read(cx).replica.meta.cwd.clone());
        let start = self.chat_start(cwd, cx);
        self.replica(cx, |r| r.new_chat(start));
        self.flush(cx);
        if let Some(composer) = &self.composer {
            composer.set_text("");
        }
        self.focus_main(window, cx);
    }

    /// The agent used last, set up as it was.
    pub fn chat_start(&self, cwd: Option<String>, cx: &Context<Self>) -> Start {
        let prefs = cx.global::<Prefs>();
        let agents = &self.transcript.read(cx).replica.agents;
        let usable = || agents.iter().filter(|a| a.problem.is_none());
        let agent = usable().find(|a| a.id == prefs.agent).or_else(|| usable().next()).map_or("pi", |a| &a.id);
        let choices = prefs.choices.get(agent).cloned().unwrap_or_default();
        let model = choices.model.map(|(provider, model_id, label)| Model {
            agent: agent.to_owned(),
            provider,
            model_id,
            label,
        });
        // pi has no limits unless it is given some.
        let access = choices.access.unwrap_or_else(|| if agent == "pi" { "full" } else { "edits" }.into());
        Start { cwd, agent: agent.to_owned(), model, thinking: choices.thinking, access: Some(access) }
    }

    /// Puts the keyboard where typing makes sense on this page.
    pub fn focus_main(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        if let Some(composer) = &self.composer {
            // A mode has the keys, not the message.
            if self.page == Page::Chat && self.voice.is_none() && self.mode.is_none() {
                composer.set_visible(true);
                composer.focus();
            } else {
                composer.blur();
            }
        }
    }

    pub fn send(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(command) = text.strip_prefix('/') {
            let (name, rest) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
            if name == "compact" {
                return self.command("compact", json!({"instructions": rest.trim()}), cx);
            }
            if let Some(shortcut) = own_command(name) {
                return window.dispatch_action((shortcut.action)(), cx);
            }
        }
        if text.is_empty() && self.attachments.is_empty() {
            return;
        }
        let attachments = self.attachments.iter().map(Attachment::wire).collect();
        self.drop_attachments(cx);
        self.warmed = false;
        if let Some(message) = self.editing.take() {
            let files = std::mem::take(&mut self.undoes_files);
            self.replica(cx, |r| {
                r.say_again(&message, text, attachments, files);
                Vec::new()
            });
            self.transcript.update(cx, |t, _| t.list.scroll_to_end());
            return self.flush(cx);
        }
        // Without a chat, as after closing the last one, it would go nowhere.
        let replica = &self.transcript.read(cx).replica;
        if replica.open.is_none() && !replica.is_creating() {
            let start = self.chat_start(None, cx);
            self.replica(cx, |r| r.new_chat(start));
        }
        self.replica(cx, |r| r.send(text, attachments));
        self.transcript.update(cx, |t, _| t.list.scroll_to_end());
        self.flush(cx);
    }

    /// What is typed goes to another agent beside this one, which goes on.
    fn send_beside(&mut self, cx: &mut Context<Self>) {
        let Some(composer) = &self.composer else { return };
        let text = composer.text();
        let files: Vec<_> = self.attachments.iter().map(Attachment::wire).collect();
        if self.transcript.read(cx).is_empty() || text.trim().is_empty() && files.is_empty() {
            return self.show_toast("Type what another agent is to do beside this one".into(), cx);
        }
        let mut is_sent = false;
        self.replica(cx, |r| {
            is_sent = r.start_beside(&text, &files, false);
            Vec::new()
        });
        if !is_sent {
            return self.show_toast("Not now: the bridge cannot be reached".into(), cx);
        }
        if let Some(composer) = &self.composer {
            composer.set_text("");
        }
        self.drop_attachments(cx);
        self.flush(cx);
    }

    pub fn set_folder(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Out of no project into one. The agent is told what was said.
        let mut moves = false;
        self.replica(cx, |r| {
            moves = r.move_into(path);
            Vec::new()
        });
        if moves {
            self.flush(cx);
            return self.show_toast("Moved, with what was said".into(), cx);
        }
        // A chat stays where it started; another folder means another chat.
        if self.transcript.read(cx).is_empty() && self.transcript.read(cx).replica.open.is_some() {
            self.command("set_cwd", json!({"cwd": path}), cx);
        } else {
            self.new_chat(Some(path.to_owned()), window, cx);
        }
    }

    pub fn browse_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_here() {
            let from = self.transcript.read(cx).replica.default_cwd.clone();
            return self.list_folders(&from, cx);
        }
        let options =
            PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(path) = paths.first()
            {
                let path = path.to_string_lossy().into_owned();
                this.update_in(cx, |this, window, cx| this.set_folder(&path, window, cx)).ok();
            }
        })
        .detach();
    }

    // --- attachments ---

    /// Forgets the attachments, and the pictures decoded to show them.
    pub fn drop_attachments(&mut self, cx: &mut Context<Self>) {
        for preview in self.attachments.drain(..).filter_map(|a| a.preview) {
            preview.remove_asset(cx);
        }
    }

    fn choose_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Attach".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                this.update(cx, |this, cx| this.attach(&paths, cx)).ok();
            }
        })
        .detach();
    }

    /// What is dragged out of another block goes into the message.
    fn takes_drops(chat: gpui::Div, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let tint = theme.accent.opacity(0.08);
        chat.drag_over::<crate::parts::DraggedFile>(move |s, _, _, _| s.bg(tint))
            .drag_over::<crate::dragging::DraggedText>(move |s, _, _, _| s.bg(tint))
            // The agent is on the same computer as the file.
            .on_drop(cx.listener(|this, file: &crate::parts::DraggedFile, window, cx| {
                // A picture is shown to it, as the file may be a passing one.
                if crate::dragging::is_picture(&file.path) && file.path.is_file() {
                    return this.attach(std::slice::from_ref(&file.path), cx);
                }
                this.compose(&format!("@{} ", file.path.display()), window, cx);
            }))
            .on_drop(cx.listener(|this, code: &crate::dragging::DraggedText, window, cx| {
                this.compose(&code.quoted(), window, cx);
            }))
    }

    /// For the steps that test the app.
    pub fn describe_message(&self) -> String {
        let text = self.composer.as_ref().map(|composer| composer.text()).unwrap_or_default();
        format!("{text:?} with {} attached", self.attachments.len())
    }

    pub fn attach(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        for path in paths {
            match read_attachment(path) {
                Ok(attachment) => self.attachments.push(attachment),
                Err(why) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.show_toast(format!("Could not attach {name}: {why}"), cx);
                }
            }
        }
        cx.notify();
    }

    fn paste_files(&mut self, cx: &mut Context<Self>) {
        for entry in cx.read_from_clipboard().map(|item| item.into_entries().collect::<Vec<_>>()).unwrap_or_default() {
            match entry {
                ClipboardEntry::Image(image) => match image_attachment("Pasted image", image.format, image.bytes) {
                    Ok(attachment) => self.attachments.push(attachment),
                    Err(why) => self.show_toast(format!("Could not attach the image: {why}"), cx),
                },
                ClipboardEntry::ExternalPaths(paths) => self.attach(paths.paths(), cx),
                ClipboardEntry::String(text) => {
                    if let Some(composer) = &self.composer {
                        composer.insert(text.text());
                    }
                }
            }
        }
        cx.notify();
    }

    // --- input ---

    fn composer_event(&mut self, event: ComposerEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ComposerEvent::Changed => {
                let types = self.composer.as_ref().is_some_and(|c| c.is_focused() && !c.text().is_empty());
                if types && !self.warmed && self.transcript.read(cx).replica.open.is_some() {
                    self.warmed = true;
                    self.command("warm", Value::Null, cx);
                }
                self.update_slash_menu(cx);
                self.save_draft_soon(cx);
            }
            ComposerEvent::Send(text) => self.send(&text, window, cx),
            ComposerEvent::Stop => self.command("abort", Value::Null, cx),
            // So that Copy means the text here, not a selection above.
            ComposerEvent::Focused => {
                // Old news if something was opened since.
                if self.composer.as_ref().is_some_and(mac::Composer::is_focused) {
                    self.palette = None;
                    window.focus(&self.focus, cx);
                    cx.notify();
                }
            }
            ComposerEvent::Control(Control::Add) => self.show_palette(Kind::Add, window, cx),
            // All of how this chat is answered is chosen in one place.
            ComposerEvent::Control(Control::Model | Control::Thinking | Control::Access) => {
                self.show_palette(Kind::Models, window, cx)
            }
            ComposerEvent::Control(Control::Voice) => self.toggle_voice(window, cx),
            ComposerEvent::Menu(MenuKey::Up) => self.move_slash_menu(-1, cx),
            ComposerEvent::Menu(MenuKey::Down) => self.move_slash_menu(1, cx),
            ComposerEvent::Menu(MenuKey::Choose) => self.accept_slash_menu(true, window, cx),
            ComposerEvent::Menu(MenuKey::Complete) => self.accept_slash_menu(false, window, cx),
            ComposerEvent::Menu(MenuKey::Close) => self.close_slash_menu(cx),
            ComposerEvent::PasteFiles => self.paste_files(cx),
            ComposerEvent::Leave { back } => {
                if let Some(composer) = &self.composer {
                    composer.blur();
                }
                if back {
                    window.focus_prev(cx)
                } else {
                    window.focus_next(cx)
                }
                cx.notify();
            }
        }
    }

    /// In a mode, every key belongs to it.
    fn key_of_mode(&mut self, keystroke: &gpui::Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mode) = self.mode.clone().filter(|_| self.recording.is_none()) else { return };
        cx.stop_propagation();
        let file = cx.try_global::<crate::key_file::KeyFile>();
        // The line may have been taken out of the file meanwhile.
        let is_there = file.is_some_and(|file| file.has_mode(&mode));
        if keystroke.key == "escape" || !is_there {
            self.mode = None;
            self.focus_main_if_nothing_is(window, cx);
        } else if let Some(action) = file.and_then(|file| crate::actions::named(file.in_mode(&mode, keystroke)?).ok()) {
            window.dispatch_action(action, cx);
        }
        cx.notify();
    }

    /// Up and down go through a menu, as everywhere.
    fn key_of_menu(&mut self, keystroke: &gpui::Keystroke, window: &mut Window, cx: &mut Context<Self>) {
        if self.row_menu.is_none() && self.tab_menu.is_none() {
            return;
        }
        match &*keystroke.key {
            "down" => window.focus_next(cx),
            "up" => window.focus_prev(cx),
            "escape" => {
                (self.row_menu, self.tab_menu) = (None, None);
                self.focus_main(window, cx);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn focus_main_if_nothing_is(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_terminal_focus(window, cx) && !self.types_elsewhere(window, cx) {
            self.focus_main(window, cx);
        }
    }

    /// While a shortcut is being changed, the next keys pressed become it.
    fn record(&mut self, keystroke: &gpui::Keystroke, cx: &mut Context<Self>) {
        let Some(id) = self.recording else { return };
        if id == crate::settings::QUICK_KEY && keystroke.key != "escape" {
            cx.stop_propagation();
            match crate::quick::assign(keystroke, cx) {
                Ok(()) => self.recording = None,
                Err(why) => self.show_toast(why, cx),
            }
            return cx.notify();
        }
        cx.stop_propagation();
        if keystroke.key == "escape" {
            self.recording = None;
            return cx.notify();
        }
        match keys::assign(id, keystroke, cx) {
            Ok(message) => {
                self.recording = None;
                if let Some(message) = message {
                    self.show_toast(message, cx);
                }
            }
            Err(message) => self.show_toast(message, cx),
        }
        cx.notify();
    }

    /// The keyboard is, or belongs, in something other than the message box.
    fn types_elsewhere(&self, window: &Window, cx: &Context<Self>) -> bool {
        let searching = gpui::Focusable::focus_handle(self.search.read(cx), cx).is_focused(window);
        self.page != Page::Chat
            || searching
            || self.palette.is_some()
            || !self.ssh_asked.is_empty()
            || self.icon_panel.is_some()
            || self.find.is_some()
            || self.changes.as_ref().is_some_and(|changes| changes.is_typing(window, cx))
            || self.files.as_ref().is_some_and(|files| files.is_typing(window, cx))
            || self.page_in_use(window, cx).is_some()
            || self.is_finding_in_terminal(window, cx)
            || self.is_typing_in_view(window, cx)
            || self.is_typing_in_held(window, cx)
            || self.transcript.read(cx).answer_field().is_some()
    }

    /// Typing anywhere in a chat goes to the composer.
    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if !self.types_elsewhere(window, cx) && self.voice_key(keys, cx) {
            return cx.stop_propagation();
        }
        // The terminal gets it as text, by way of the keyboard of the system.
        let elsewhere = self.types_elsewhere(window, cx) || self.has_terminal_focus(window, cx);
        if elsewhere || keys.modifiers.platform || keys.modifiers.control || keys.modifiers.function {
            return;
        }
        let typed = keys.key_char.as_deref().filter(|text| !text.chars().any(char::is_control));
        if let Some((text, composer)) = typed.zip(self.composer.as_ref()).filter(|(_, c)| !c.is_focused()) {
            composer.focus();
            composer.insert(text);
            window.focus(&self.focus, cx);
            cx.stop_propagation();
        }
    }

    /// The chat that has waited longest for an answer, or else the next one that
    /// finished unseen.
    fn next_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        let others = replica.sessions.iter().filter(|s| replica.open.as_ref() != Some(&s.sid) && !s.archived);
        let next = others.filter(|s| s.blocked || self.unseen.contains(&s.sid));
        let next = next.min_by_key(|s| (!s.blocked, s.mtime as i64)).map(|s| s.sid.clone());
        match next {
            Some(sid) => self.open(&sid, window, cx),
            None => self.show_toast("Nothing needs you".into(), cx),
        }
    }

    fn step_chat(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let chats = self.listed_chats(cx);
        let open = self.transcript.read(cx).replica.open.clone();
        let at = chats.iter().position(|sid| Some(sid) == open.as_ref());
        let next = at.map_or(0, |at| (at as isize + by).rem_euclid(chats.len() as isize) as usize);
        if let Some(sid) = chats.get(next).cloned() {
            self.open(&sid, window, cx);
        }
    }

    pub fn show_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = if self.page == page { Page::Chat } else { page };
        self.recording = None;
        self.form = None;
        self.palette = None;
        self.close_slash_menu(cx);
        if self.page == Page::Chat {
            self.mark_seen(cx);
        }
        self.focus_main(window, cx);
        cx.notify();
    }

    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.ssh_asked.is_empty() {
            self.answer_ssh(false, window, cx);
        } else if self.palette.is_some() {
            self.close_palette(window, cx);
        } else if self.close_large(cx) || self.end_quick_look(window, cx) {
        } else if self.has_voice_bar() && self.page == Page::Chat {
            self.cancel_voice(window, cx);
        } else if self.find.is_some() {
            self.close_find(window, cx);
        } else if self.editing.is_some() {
            self.stop_editing(cx);
        } else if std::mem::take(&mut self.usage_open)
            || self.row_menu.take().is_some()
            || self.message_menu.take().is_some()
            || self.tab_menu.take().is_some()
            || self.block_menu.take().is_some()
            || self.icon_panel.take().is_some()
            || self.form.take().is_some()
        {
            cx.notify();
        } else if self.page != Page::Chat {
            self.show_page(self.page, window, cx);
        } else {
            self.focus_main(window, cx);
        }
    }

    /// Puts the keyboard in the search field of the sidebar.
    fn search_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        if cx.global::<Prefs>().sidebar_hidden {
            Prefs::change(cx, |prefs| prefs.sidebar_hidden = false);
        }
        if let Some(composer) = &self.composer {
            composer.blur();
        }
        window.focus(&gpui::Focusable::focus_handle(self.search.read(cx), cx), cx);
        cx.notify();
    }

    // --- rendering ---

    /// The top of the page: the chat's title and where it runs.
    fn render_header(
        &self,
        theme: Theme,
        welcome: bool,
        beside_buttons: f32,
        is_last: bool,
        is_narrow: bool,
        // To what is at its right.
        room: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let is_split = self.is_split() || is_narrow;
        let close = self.is_split().then(|| self.render_close_column(self.active, theme, cx));
        let meta = &self.transcript.read(cx).replica.meta;
        let title = meta.name.as_deref().or(meta.preview.as_deref()).map(tidy_title).unwrap_or_default();
        let place = meta.worktree.as_ref().map(|tree| tree.project.clone()).or(meta.cwd.clone());
        let branch = meta.worktree.as_ref().and_then(|tree| tree.branch.clone());
        let folder = place.as_deref().map(folder_name).unwrap_or_default().to_owned();
        let attached = meta.attached;
        let agent = self.transcript.read(cx).replica.current_agent().filter(|agent| agent.id != "pi");
        let agent = agent.map(|agent| (agent.id.clone(), agent.name.clone()));
        let icon = place.as_deref().map(|cwd| self.project_icon(cwd, 16., &theme, cx));
        let bar = div()
            .flex_none()
            .h(px(TITLE))
            .pl(px(16. + beside_buttons))
            .pr(px(room))
            .flex()
            .items_center()
            .gap_2()
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .on_mouse_down(MouseButton::Left, drag_window);
        if self.page != Page::Chat {
            let page = self.page;
            if page == Page::Settings {
                return bar;
            }
            let close = ui::icon_button("close-page", "close", &theme)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| this.show_page(page, window, cx)));
            return bar.justify_end().child(close);
        }
        // A new chat says where it is in its headline.
        if welcome {
            return bar.justify_end().children(close);
        }
        let name = div().min_w_0().max_w(px(LONGEST_TITLE)).truncate().font_weight(FontWeight::MEDIUM).child(title);
        let place = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(theme.faint)
            .children(icon)
            .child(div().max_w(px(200.)).truncate().child(folder));
        bar.child(chat_handle(self.active, &self.title_of(self.active, cx)).child(place).child(name))
            .children(branch.filter(|_| !is_split).map(|branch| {
                div()
                    .flex_none()
                    .pl_1()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_color(theme.faint)
                    .child(ui::icon("branch", &theme).size(px(13.)).text_color(theme.faint))
                    .child(branch.strip_prefix("tive/").unwrap_or(&branch).to_owned())
            }))
            .children(agent.filter(|_| !is_split).map(|(id, name)| {
                div()
                    .flex_none()
                    .pl_1()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_color(theme.faint)
                    .child(ui::agent_icon(&id, &theme).size(px(13.)).text_color(theme.faint))
                    .child(name)
            }))
            .child(div().flex_1())
            .when(attached, |d| {
                d.child(
                    div()
                        .flex_none()
                        .pr(px(10.))
                        .text_size(ui::words(12.))
                        .text_color(theme.faint)
                        .child(tr("In terminal")),
                )
            })
            .children(self.render_usage_button(theme, cx))
            .children(self.render_changes_button(theme, cx))
            .children(close)
            .children(is_last.then(|| self.render_panel_button(theme, cx)))
    }

    /// Above the composer of a new chat: what this is, and in which folder.
    fn render_headline(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let replica = &self.transcript.read(cx).replica;
        let cwd = replica.meta.cwd.clone().unwrap_or_default();
        let name = sidebar::project(&cwd).to_owned();
        if let Some(from) = replica.meta.carried_from.clone() {
            let agent = replica.current_agent().map(|agent| (agent.id.clone(), agent.name.clone()));
            let (id, agent) = agent.unwrap_or_default();
            let headline = div()
                .flex()
                .items_center()
                .gap(px(9.))
                .child(tr("Go on with"))
                .child(ui::agent_icon(&id, &theme).size(px(22.)).text_color(theme.text))
                .child(agent);
            let detail = format!("It will be told what was said in “{}”", tidy_title(&from));
            return div()
                .pb(px(18.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.))
                .text_size(ui::words(24.))
                .line_height(ui::words(32.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text)
                .child(headline)
                .child(div().max_w_full().truncate().text_size(ui::words(13.)).text_color(theme.muted).child(detail));
        }
        // Nothing is known of changes outside of a repository.
        let can_copy = replica.meta.changes.is_some() && replica.open.is_some();
        let copies = replica.meta.worktree.is_some();
        let place = can_copy.then(|| {
            div()
                .id("place")
                .reachable(&theme)
                .aria_label(tr(if copies { "Works in its own copy" } else { "Works in the project" }))
                .occlude()
                .h(ui::row(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded_full()
                .cursor_pointer()
                .bg(if copies { theme.active } else { gpui::transparent_black() })
                .text_size(ui::words(12.5))
                .line_height(ui::words(18.))
                .font_weight(FontWeight::NORMAL)
                .text_color(if copies { theme.text } else { theme.muted })
                .hover(move |s| s.text_color(theme.text).bg(theme.hover))
                .hint("A copy on its own branch keeps agents out of each other's way")
                .on_click(cx.listener(move |this, _, _, cx| this.command("set_worktree", json!({"on": !copies}), cx)))
                .child(ui::icon("branch", &theme).size(px(13.)))
                .child(tr(if copies { "Works in its own copy" } else { "Works in the project" }))
        });
        let line = div()
            .flex()
            .justify_center()
            .items_center()
            .gap(px(8.))
            .text_size(ui::words(24.))
            .line_height(ui::words(32.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.text)
            .child(tr("What should we build in"))
            .child(
                div()
                    .id("headline-folder")
                    .reachable(&theme)
                    .aria_label(format!("In {name}. Choose another folder"))
                    .occlude()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .text_color(theme.muted)
                    .hover(move |s| s.text_color(theme.text))
                    .on_click(cx.listener(|this, _, window, cx| this.show_palette(Kind::Folders, window, cx)))
                    .child(self.project_icon(&cwd, 26., &theme, cx))
                    .child(name)
                    .child(ui::icon("down", &theme).size(px(15.)).mt(px(3.))),
            );
        div().pb(px(18.)).flex().flex_col().items_center().gap(px(8.)).child(line).children(place)
    }

    /// Below it: chats to go on with instead, those from the same folder first.
    fn render_recent(&self, theme: Theme, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let replica = &self.transcript.read(cx).replica;
        let mut chats: Vec<_> =
            replica.sessions.iter().filter(|s| s.name.is_some() || s.preview.is_some()).cloned().collect();
        chats.sort_by_key(|s| s.cwd != replica.meta.cwd);
        chats.truncate(RECENT);
        let rows: Vec<_> = chats
            .into_iter()
            .enumerate()
            .map(|(ix, chat)| {
                let cwd = chat.cwd.clone().unwrap_or_default();
                let place = sidebar::project(&cwd).to_owned();
                let sid = chat.sid.clone();
                div()
                    .id(("recent", ix))
                    .reachable(&theme)
                    .aria_label(tidy_title(chat.title()))
                    .h(ui::row(34.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded(px(9.))
                    .cursor_pointer()
                    .text_color(theme.soft)
                    .hover(move |s| s.bg(theme.hover).text_color(theme.text))
                    .on_click(cx.listener(move |this, _, window, cx| this.open(&sid, window, cx)))
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(150.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(self.project_icon(&cwd, 18., &theme, cx))
                            .child(div().min_w_0().truncate().text_color(theme.faint).child(place)),
                    )
                    .child(div().min_w_0().max_w(px(320.)).truncate().child(tidy_title(chat.title())))
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex_none()
                            .w(px(28.))
                            .text_right()
                            .text_size(ui::words(12.))
                            .text_color(theme.faint)
                            .child(ago(chat.mtime)),
                    )
            })
            .collect();
        (!rows.is_empty()).then(|| {
            let label = div()
                .px(px(14.))
                .pb(px(6.))
                .text_size(ui::words(12.))
                .text_color(theme.faint)
                .child(tr("Pick up where you left off"));
            div().text_size(ui::words(13.)).child(label).children(rows)
        })
    }

    /// Chips for what goes along with the next message.
    fn render_attachments(&self, theme: Theme, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let chips: Vec<_> = self
            .attachments
            .iter()
            .enumerate()
            .map(|(ix, attachment)| {
                let picture = attachment.preview.clone().map(|image| {
                    img(image).size(px(32.)).rounded(px(6.)).object_fit(ObjectFit::Cover).into_any_element()
                });
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p(px(5.))
                    .pl_2()
                    .glass(Glass::Card, 12., &theme)
                    .text_size(ui::words(12.))
                    .text_color(theme.text)
                    .child(picture.unwrap_or_else(|| ui::file_icon(&attachment.name, &theme).into_any_element()))
                    .child(div().max_w(px(180.)).truncate().child(attachment.name.clone()))
                    .child(ui::icon_button(("detach", ix), "close", &theme).size(px(22.)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let removed = this.attachments.remove(ix);
                            if let Some(preview) = removed.preview {
                                preview.remove_asset(cx);
                            }
                            cx.notify();
                        },
                    )))
            })
            .collect();
        (!chips.is_empty()).then(|| {
            div().occlude().flex().flex_wrap().gap_2().children(chips).with_animation(
                "chips",
                motion::fade(),
                |d, t| d.opacity(t),
            )
        })
    }

    fn undo(&self, redo: bool) {
        match self.files.as_ref().and_then(Files::editor).filter(|editor| editor.has_keyboard()) {
            Some(editor) => editor.undo(redo),
            None => self.composer.iter().for_each(|composer| composer.undo(redo)),
        }
    }

    pub fn is_in_browser(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.page_in_use(window, cx).is_some()
    }

    /// Of the tool that has the keyboard, or else of the one in sight.
    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_terminal = self.shows_tool(Tool::Terminal);
        if let Some(shell) = self.shell_in_use(window, cx) {
            // Behind the same tab strip.
            self.new_shell(Some(Block::Shell(shell).id()), None, cx);
        } else if let Some(page) = self.page_in_use(window, cx) {
            self.new_page_with(&Block::Page(page).id(), window, cx);
        } else if self.page == Page::Chat && (self.has_terminal_focus(window, cx) || has_terminal) {
            self.new_terminal(cx);
        } else {
            self.new_page(window, cx);
        }
    }

    /// Closes the tab that has the keyboard, if one has.
    fn close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.has_terminal_focus(window, cx) {
            self.end_this_terminal(window, cx);
        } else if self.is_in_browser(window, cx) {
            self.close_this_page(window, cx);
        } else if self.is_in_view(window, cx) {
            self.close_this_view(window, cx);
        } else {
            return false;
        }
        true
    }

    /// To the next tab where the keyboard is in one, and else to the next chat.
    fn step(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_terminal_focus(window, cx) {
            self.step_terminal(by, window, cx);
        } else if self.is_in_browser(window, cx) {
            self.step_page(by, window, cx);
        } else if self.is_in_view(window, cx) {
            self.step_view(by, window, cx);
        } else {
            self.step_chat(by, window, cx);
        }
    }

    /// What the hand does anywhere in the window, whatever lies on top there. The background
    /// takes such events from the elements below it, which the window itself is one of.
    fn listen_to_hand(cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity().downgrade();
        let listen = move |_, (), window: &mut Window, _: &mut gpui::App| {
            let (moves, pinches, swipes) = (this.clone(), this.clone(), this.clone());
            window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture && event.pressed_button.is_none() {
                    let heard = |this: &mut Self, cx: &mut Context<Self>| {
                        this.mind_edges(event.position, window, cx);
                        this.follow_mouse(event.position, window, cx);
                    };
                    moves.update(cx, heard).ok();
                }
            });
            window.on_mouse_event(move |event: &gpui::PinchEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    pinches.update(cx, |this, cx| this.pinch(event, window, cx)).ok();
                }
            });
            window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    swipes.update(cx, |this, cx| this.swipe(event, window, cx)).ok();
                }
            });
        };
        gpui::canvas(|_, _, _| (), listen).absolute().size_0()
    }

    /// Two fingers apart fill the window with the block under them, and together again put it
    /// back. Together once more, all tabs are shown.
    fn pinch(&mut self, event: &gpui::PinchEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.phase == gpui::TouchPhase::Started {
            self.pinched = 0.;
        }
        // Until they are lifted, one pinch does one thing.
        if self.page != Page::Chat || !self.pinched.is_finite() {
            return;
        }
        self.pinched += event.delta;
        if self.pinched.abs() < PINCH {
            return;
        }
        let apart = self.pinched > 0.;
        self.pinched = f32::NAN;
        let (x, y) = self.on_page(event.position);
        let placed = self.blocks.layout.places(self.blocks.room()).0;
        let under = placed.iter().rev().find(|stack| stack.bounds.has(x, y)).map(|stack| stack.shown().to_owned());
        match (apart, self.blocks.layout.is_zoomed()) {
            (true, false) => {
                if let Some(id) = under.filter(|_| placed.len() > 1) {
                    self.blocks.layout.toggle_zoom(&id);
                    self.keep_layout(cx);
                    self.go_to_block(&id, window, cx);
                }
            }
            (false, true) => {
                self.blocks.layout.unzoom();
                self.keep_layout(cx);
                self.tools_shown(window, cx);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Two fingers to the side bring the list of chats, or put it away.
    fn swipe(&mut self, event: &gpui::ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let gpui::ScrollDelta::Pixels(delta) = event.delta else { return };
        let (x, y) = (f32::from(delta.x), f32::from(delta.y));
        if event.touch_phase == gpui::TouchPhase::Started {
            self.swiped = 0.;
        }
        if !self.swiped.is_finite() || x.abs() < y.abs() * 2. || self.page != Page::Chat {
            return;
        }
        self.swiped += x;
        if self.swiped.abs() < SWIPE || self.has_list_block() {
            return;
        }
        let prefs = cx.global::<Prefs>();
        let shows = (self.swiped > 0.) != prefs.sidebar_right;
        self.swiped = f32::NAN;
        if prefs.sidebar_hidden == shows {
            Prefs::change(cx, |prefs| prefs.sidebar_hidden = !shows);
        }
    }

    fn with_actions(&self, root: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        root.on_action(cx.listener(|this, _: &NewChat, window, cx| this.new_chat(None, window, cx)))
            .on_action(cx.listener(|this, _: &SearchChats, window, cx| this.search_chats(window, cx)))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.show_palette(Kind::Commands, window, cx);
            }))
            .on_action(cx.listener(|this, _: &AddToMessage, window, cx| this.show_palette(Kind::Add, window, cx)))
            .on_action(cx.listener(|this, _: &NewWindow, _, cx| crate::open_window(None, this.computer.clone(), cx)))
            .on_action(cx.listener(|this, _: &ChooseComputer, window, cx| {
                this.show_palette(Kind::Computers, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChatBeside, window, cx| this.open_beside(None, window, cx)))
            .on_action(cx.listener(|this, _: &ChatRight, window, cx| {
                if !this.go_beside(Side::Right, window, cx) {
                    this.step_column(1, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ChatLeft, window, cx| {
                if !this.go_beside(Side::Left, window, cx) {
                    this.step_column(-1, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                if this.close_tab(window, cx) || this.page == Page::Chat && this.close_column(this.active, window, cx) {
                    return;
                }
                // The last one only hides, so that notifications go on.
                if cx.windows().len() > 1 {
                    window.remove_window();
                } else {
                    cx.hide();
                }
            }))
            .on_action(cx.listener(|this, _: &SplitRight, window, cx| this.split_terminal(false, window, cx)))
            .on_action(cx.listener(|this, _: &keys::InsertPath, window, cx| this.insert_path(window, cx)))
            .on_action(cx.listener(|this, _: &keys::PullAsBlock, window, cx| this.show_pull_block(window, cx)))
            .on_action(cx.listener(|this, _: &keys::OpenWith, window, cx| this.open_with(window, cx)))
            .on_action(cx.listener(|this, _: &keys::QuickLook, window, cx| this.quick_look(window, cx)))
            .on_action(cx.listener(|this, _: &keys::ReplaceInFile, _, cx| {
                if !this.find_in_file(true) {
                    this.show_toast("Edit a file first".into(), cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &keys::OwnLogins, window, cx| this.toggle_own_logins(window, cx)))
            .on_action(cx.listener(|this, _: &keys::TypeInAll, window, cx| this.type_in_all(window, cx)))
            .on_action(cx.listener(|this, _: &SplitDown, window, cx| this.split_terminal(true, window, cx)))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleTerminal, window, cx| this.toggle_terminal(window, cx)))
            .on_action(cx.listener(|this, _: &FindInChat, window, cx| {
                if !this.find_in_file(false) {
                    this.show_find(window, cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextWaiting, window, cx| this.next_waiting(window, cx)))
            .on_action(cx.listener(|this, _: &Dictate, window, cx| this.toggle_voice(window, cx)))
            .on_action(cx.listener(|this, _: &crate::keys::TalkWithAgent, window, cx| this.toggle_talk(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleChanges, window, cx| this.toggle_tool(Tool::Changes, window, cx)))
            .on_action(cx.listener(|this, _: &ShowFiles, window, cx| this.toggle_tool(Tool::Files, window, cx)))
            .on_action(cx.listener(|this, _: &ShowBrowser, window, cx| this.toggle_tool(Tool::Browser, window, cx)))
            .on_action(cx.listener(|this, _: &ShowTerminalPanel, window, cx| {
                this.toggle_tool(Tool::Terminal, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowPlugins, window, cx| this.offer_blocks(None, window, cx)))
            .on_action(cx.listener(|this, _: &TogglePanel, window, cx| this.toggle_panel(window, cx)))
            .on_action(cx.listener(|this, told: &crate::actions::Told, window, cx| this.do_told(told, window, cx)))
            .on_action(cx.listener(|this, _: &keys::Welcome, window, cx| this.show_welcome(window, cx)))
            .on_action(|_: &FullScreen, window, _| window.toggle_fullscreen())
            .on_action(cx.listener(|this, _: &ChatMenu, window, cx| this.show_chat_menu(window, cx)))
            .on_action(cx.listener(|this, _: &TabMenu, window, cx| this.show_tab_menu(window, cx)))
            .on_action(cx.listener(|this, _: &ListAsBlock, window, cx| this.toggle_list_block(window, cx)))
            .on_action(cx.listener(|this, _: &SaveFile, window, cx| {
                if !this.save_held(window, cx) {
                    this.save_file(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ChooseModel, window, cx| this.show_palette(Kind::Models, window, cx)))
            .on_action(cx.listener(|this, _: &ChooseThinking, window, cx| {
                this.show_palette(Kind::Thinking, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChooseAccess, window, cx| this.show_palette(Kind::Access, window, cx)))
            .on_action(cx.listener(|this, _: &crate::keys::ChooseAccount, window, cx| {
                this.show_palette(Kind::Accounts, window, cx)
            }))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .on_action(cx.listener(|this, _: &InParallel, _, cx| this.send_beside(cx)))
            .on_action(|_: &LargerText, _, cx| Prefs::change(cx, |prefs| prefs.larger_terminal(Some(1.))))
            .on_action(|_: &SmallerText, _, cx| Prefs::change(cx, |prefs| prefs.larger_terminal(Some(-1.))))
            .on_action(|_: &UsualText, _, cx| Prefs::change(cx, |prefs| prefs.larger_terminal(None)))
            .on_action(cx.listener(|this, _: &SaveLayout, window, cx| this.show_palette(Kind::SaveTab, window, cx)))
            .on_action(cx.listener(|this, _: &UseLayout, window, cx| this.show_palette(Kind::SavedTabs, window, cx)))
            .on_action(cx.listener(|this, _: &GoAnywhere, window, cx| {
                this.found_files.clear();
                this.ask_everywhere(cx);
                this.show_palette(Kind::Anywhere, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CompareAgents, window, cx| this.choose_compared(window, cx)))
            .on_action(cx.listener(|this, _: &ShowIssues, window, cx| this.show_issues(window, cx)))
            .on_action(cx.listener(|this, _: &ChooseFolder, window, cx| this.show_palette(Kind::Folders, window, cx)))
            .on_action(cx.listener(|this, _: &RenameChat, window, cx| {
                if let Some(sid) = this.transcript.read(cx).replica.open.clone() {
                    this.show_palette(Kind::Rename(sid), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::keys::ReadAloud, _, cx| this.read_aloud(cx)))
            .on_action(cx.listener(|this, _: &CompactChat, _, cx| this.command("compact", Value::Null, cx)))
            .on_action(cx.listener(|this, _: &AttachFiles, window, cx| this.choose_files(window, cx)))
            .on_action(cx.listener(|this, _: &keys::Stop, _, cx| this.command("abort", Value::Null, cx)))
            .on_action(cx.listener(|this, _: &ReloadPage, window, cx| this.with_page(window, cx, Web::reload)))
            .on_action(cx.listener(|this, _: &ZoomIn, window, cx| this.with_page(window, cx, |web| web.zoom(1.15))))
            .on_action(cx.listener(|this, _: &ZoomOut, window, cx| {
                this.with_page(window, cx, |web| web.zoom(1. / 1.15));
            }))
            .on_action(cx.listener(|this, _: &ZoomReset, window, cx| this.with_page(window, cx, |web| web.zoom(0.))))
            .on_action(cx.listener(|this, _: &FocusComposer, window, cx| {
                if this.is_in_browser(window, cx) {
                    return this.focus_address(window, cx);
                }
                this.page = Page::Chat;
                this.focus_main(window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextChat, window, cx| this.step(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChat, window, cx| this.step(-1, window, cx)))
            .on_action(cx.listener(|this, OpenChat(ix): &OpenChat, window, cx| {
                if let Some(sid) = this.listed_chats(cx).get(*ix).cloned() {
                    this.open(&sid, window, cx);
                }
            }))
            .on_action(cx.listener(|this, OpenTab(ix): &OpenTab, window, cx| this.show_tab(*ix, window, cx)))
            .on_action(
                cx.listener(|this, OnBlock(action): &OnBlock, window, cx| this.act_on_block(*action, window, cx)),
            )
            .on_action(cx.listener(|this, _: &FocusLeft, window, cx| {
                this.go_beside(Side::Left, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusRight, window, cx| {
                this.go_beside(Side::Right, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusUp, window, cx| {
                this.go_beside(Side::Top, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusDown, window, cx| {
                this.go_beside(Side::Bottom, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                if this.page == Page::Settings {
                    return this.show_page(Page::Settings, window, cx);
                }
                // In a file, the same keys save it, as everywhere else.
                if this.save_held(window, cx) {
                    return;
                }
                if this.files.as_ref().and_then(|files| files.editor()).is_some_and(|editor| editor.has_keyboard()) {
                    return this.save_file(cx);
                }
                if this.has_list_block() {
                    return this.toggle_list_block(window, cx);
                }
                this.peeks = None;
                Prefs::change(cx, |prefs| prefs.sidebar_hidden = !prefs.sidebar_hidden);
            }))
            .on_action(cx.listener(|this, _: &OpenSchedules, window, cx| this.show_page(Page::Schedules, window, cx)))
            .on_action(
                cx.listener(|this, _: &crate::keys::OpenAgents, window, cx| this.show_page(Page::Agents, window, cx)),
            )
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| this.show_page(Page::Settings, window, cx)))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
            .on_action(cx.listener(|this, _: &keys::Send, _, cx| match &this.composer {
                Some(composer) if this.page == Page::Chat => composer.submit(),
                _ => cx.propagate(),
            }))
            .on_action(cx.listener(|this, _: &Undo, _, _| this.undo(false)))
            .on_action(cx.listener(|this, _: &Redo, _, _| this.undo(true)))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
    }
}

#[derive(Default)]
struct Closing {
    row: motion::Gone<RowMenu>,
    tab: motion::Gone<(usize, gpui::Point<gpui::Pixels>)>,
    block: motion::Gone<(String, gpui::Point<gpui::Pixels>)>,
    message: motion::Gone<(String, gpui::Point<gpui::Pixels>)>,
    icon: motion::Gone<IconPanel>,
    usage: motion::Gone<bool>,
}

/// Draws a menu, or for a moment what it was when it has just been closed.
macro_rules! menu {
    ($this:ident, $open:ident, $gone:ident, $window:ident, $cx:ident, $draw:expr) => {{
        match $this.gone.$gone.after($this.$open.as_ref(), $window, $cx) {
            None => $draw.map(IntoElement::into_any_element),
            Some((last, left)) => {
                $this.$open = Some(last);
                let drawn = $draw.map(|menu| div().absolute().inset_0().opacity(left).child(menu).into_any_element());
                $this.$open = None;
                drawn
            }
        }
    }};
}

impl Workspace {
    /// The palette, or for a moment the one that was just closed.
    fn draw_palette(&mut self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let long = motion::FADE.as_secs_f32() * 0.8;
        let left = self.palette_gone.as_ref().map_or(0., |(_, since)| 1. - since.elapsed().as_secs_f32() / long);
        if self.palette.is_some() || left <= 0. || cx.reduce_motion() {
            self.palette_gone = None;
            return self.render_palette(theme, window, cx);
        }
        let (last, since) = self.palette_gone.take()?;
        self.palette = Some(last);
        let drawn = self.render_palette(theme, window, cx);
        self.palette_gone = self.palette.take().map(|last| (last, since));
        window.request_animation_frame();
        drawn.map(|menu| div().absolute().inset_0().opacity(left).child(menu).into_any_element())
    }

    fn draw_usage(&mut self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let open = self.usage_open.then_some(true);
        let Some((_, left)) = self.gone.usage.after(open.as_ref(), window, cx) else {
            return self.render_usage(theme, cx);
        };
        self.usage_open = true;
        let drawn = self.render_usage(theme, cx);
        self.usage_open = false;
        drawn.map(|card| div().absolute().inset_0().opacity(left).child(card).into_any_element())
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.note_place(cx);
        self.follow_everywhere(cx);
        let theme = Theme::new(window.appearance());
        let prefs = cx.global::<Prefs>();
        let (page_through, dims, heads_hide) = (prefs.page_see_through, prefs.block_dim, prefs.block_heads_hide);
        let gap = prefs.block_gap;
        let at_right = prefs.sidebar_right;
        let prefs = prefs.clone();
        if self.blur != prefs.blur {
            self.blur.clone_from(&prefs.blur);
            self.sidebar_glass = mac::sidebar_glass(&prefs.blur, window, cx);
        }
        let is_list_block = self.page == Page::Chat && self.has_list_block();
        let peeks_list = self.peeks == Some(crate::tabs::Peek::List);
        let (sidebar_hidden, return_sends) = (prefs.sidebar_hidden, !prefs.send_with_command);
        let viewport = window.viewport_size();
        let sidebar_width = sidebar::fitting(self.resizing.unwrap_or(prefs.sidebar_width), viewport.width);
        // How much of the sidebar shows; 0 or 1 except while it moves.
        // The settings have a list of their own there.
        let settings = self.page == Page::Settings;
        let will_show = if (sidebar_hidden || is_list_block) && !settings { 0. } else { 1. };
        let list_moves = std::mem::replace(&mut self.list_will_show, will_show) != will_show;
        let shown = self.sidebar_shown.to(will_show, window, cx);
        // The page is a card, with a border, set into the window's frame.
        let beside_list = between(GAP, sidebar_width, shown);
        let (card_left, card_right) = if at_right { (GAP, beside_list) } else { (beside_list, GAP) };
        let has_strip = crate::frame::is_ours(window);
        let card_top = if has_strip { crate::frame::ROOM } else { GAP };
        // Without the sidebar, the title makes room for the buttons of the window.
        let beside_buttons = if at_right { LIGHTS + 66. * (1. - shown) } else { between(BUTTONS, 0., shown) };
        let page_left = card_left + 1.;
        // As much as there will be, so that nothing is laid out anew in each frame meanwhile.
        let room = f32::from(viewport.width) - GAP - between(GAP, sidebar_width, will_show) - 2.;
        self.mind_voice(window, cx);
        let is_chat = self.page == Page::Chat;
        let page_room = Rect::new(0., 0., room, f32::from(viewport.height) - card_top - GAP - 2.);
        let (bar, whole) = self.bar(page_room, &prefs);
        self.page_at = (page_left, card_top + 1.);
        let drawn = self.blocks.arrange(whole, gap, list_moves, window, cx);
        crate::clock::note(|| {
            let replica = &self.transcript.read(cx).replica;
            let places: Vec<_> = drawn
                .iter()
                .map(|one| one.stack.bounds)
                .map(|at| (at.x as i32, at.y as i32, at.w as i32, at.h as i32))
                .collect();
            format!(
                "connected={} chats={} messages={} list={sidebar_width:.0} blocks={places:?}",
                replica.connected,
                replica.sessions.len(),
                replica.messages.len()
            )
        });
        let has_cards = is_chat && gap > 0. && drawn.iter().filter(|one| one.stack.layer.is_none()).count() > 1;
        let used = (is_chat && (has_cards || dims > 0. || cx.global::<Prefs>().shows_keys))
            .then(|| self.block_in_use(window, cx));
        // The chat looked at, unless something else has its place.
        let looked_at = Block::Chat(self.active).id();
        let at = drawn.iter().find(|one| is_chat && one.stack.shown() == looked_at);
        let (place, now) = at.map_or((whole, whole), |one| (one.stack.bounds, one.now));
        let has_head = at.is_some_and(|one| one.stack.blocks.len() > 1 || one.stack.layer.is_some());
        let is_held = cx.has_active_drag();
        // What came over the page for a moment would lie below the views of the system.
        let is_over = self.shows_large(cx) || self.peeks.is_some() && (peeks_list || prefs.tabs_at != "top");
        let has_composer = at.is_some_and(|one| !one.covered) && !is_held && !is_over;
        let column_width = place.w;
        // Its text lines up with the messages above.
        let width = (column_width - 48.).min(COLUMN + 34.);
        let left = (column_width - width) / 2.;
        let transcript = self.transcript.read(cx);
        // A new chat starts with the composer in the middle; it moves down with
        // the first message.
        let welcome = self.page == Page::Chat && transcript.is_empty() && transcript.replica.connected;
        let meta = &transcript.replica.meta;
        let busy = meta.busy;
        let model = meta.model.as_ref().map_or_else(|| "Model".into(), |m| short_model(&m.label));
        let thinking = meta.thinking_level.as_deref().map(capitalized).unwrap_or_default();
        let access = meta.access.as_deref().map_or("", access_label);
        let welcoming = self.welcoming.to(if welcome { 1. } else { 0. }, window, cx);
        self.prepare_terminal(window, cx);
        self.prepare_pages(window, cx);
        // Views of the system are above all of ours, so they make way.
        let covered = self.palette.is_some() || self.row_menu.is_some() || self.icon_panel.is_some() || self.usage_open;
        let covered = covered
            || is_over
            || self.tab_menu.is_some()
            || self.block_menu.is_some()
            || is_held
            || !self.ssh_asked.is_empty();
        // A page can leave its picture there.
        let under = covered;
        let covered = covered || !is_chat;
        let sight = |tool| drawn.iter().find(|one| one.stack.shown() == Block::Tool(tool).id());
        let shows = |tool| !covered && sight(tool).is_some_and(|one| one.rests && !one.covered);
        if let Some(browser) = &self.browser {
            let own = drawn.iter().filter(|one| is_chat && one.rests && !one.covered);
            let own = own.filter_map(|one| match Block::parse(one.stack.shown()) {
                Some(Block::Page(page)) => Some(page),
                _ => None,
            });
            let views = drawn.iter().filter(|one| is_chat && one.rests && !one.covered);
            let views = views.filter_map(|one| one.stack.shown().strip_prefix("view:")).map(str::to_owned);
            let own = own.chain(self.held.whole_pages(views.collect()));
            browser.show(&own.collect::<Vec<_>>(), under);
        }
        if let Some(files) = &self.files {
            files.show_editor(shows(Tool::Files));
            if !is_chat || sight(Tool::Files).is_none() {
                files.viewer().into_iter().for_each(|viewer| viewer.rest());
            }
        }
        let views = drawn.iter().filter(|_| is_chat).filter_map(|one| match Block::parse(one.stack.shown()) {
            Some(Block::View(id)) => Some((id, one.stack.bounds.w >= crate::parts::WIDE)),
            _ => None,
        });
        self.prepare_views(views.collect(), window, cx);
        // Where the page of the chat ends.
        let bottom = self.page_at.1 + now.y + now.h + GAP + 1.;
        let mut composer_height = 0.;
        let mut regains = false;
        let mut below = MARGIN;
        if let Some(composer) = &self.composer {
            composer.set_dark(theme.dark);
            composer.set_text_size(cx.global::<Prefs>().text_size as f64);
            // It is always on top, so it makes room for a list in the middle.
            let covered =
                welcome && self.palette.as_ref().is_some_and(|p| matches!(p.kind, Kind::Commands | Kind::Rename(_)));
            composer.set_visible(has_composer && !covered && !self.has_voice_bar());
            regains = composer.lost_keyboard();
            composer.set_return_sends(return_sends);
            composer.set_labels(&model, &thinking, access);
            composer_height = if self.has_voice_bar() { crate::voice::HEIGHT } else { composer.height(width) };
            let middle = (place.h * 0.54 - composer_height / 2.).max(MARGIN);
            below = between(MARGIN, middle, welcoming);
            let top = bottom - (composer_height + below + GAP + 1.);
            self.composer_at = ComposerAt { left: page_left + now.x + (now.w - place.w) / 2. + left, top, width };
            let origin = point(px(page_left + now.x + (now.w - place.w) / 2. + left), px(top));
            composer.place(Bounds::new(origin, size(px(width), px(composer_height))), window);
            composer.set_busy(busy && self.attachments.is_empty());
        }
        // A button that was clicked meanwhile has no use for it.
        if regains && !self.types_elsewhere(window, cx) && !self.has_terminal_focus(window, cx) {
            self.focus_main(window, cx);
        }
        let above_composer = composer_height + below + 10.;
        let chips = self.render_attachments(theme, cx);
        let waiting = self.render_waiting(theme, cx);
        let chip_room = if chips.is_some() { 54. } else { 0. } + self.waiting_height(cx);
        // Where it will be once at rest: no use in moving messages meanwhile.
        let resting = composer_height + MARGIN + 10. + chip_room + 14.;
        self.transcript.update(cx, |t, _| t.set_bottom_inset(px(resting)));

        let typed = self.composer.as_ref().map(|composer| composer.text()).unwrap_or_default();
        let typed = typed.lines().next().unwrap_or_default().to_owned();
        let page = match self.page {
            Page::Chat => {
                let transcript = self.transcript.read(cx);
                let away = transcript.list.is_scrolled_to_end() == Some(false) && !transcript.list.is_following_tail();
                let greets = welcome && self.slash.is_none() && self.palette.is_none();
                let headline = greets.then(|| self.render_headline(theme, cx).into_any_element());
                let asks = self.transcript.read(cx).replica.meta.dialog.is_some();
                let recent = if greets && !asks { self.render_recent(theme, cx) } else { None };
                let recent = recent.map(|recent| {
                    let top = place.h - below - TITLE + 22.;
                    div().absolute().left(px(left)).w(px(width)).top(px(top)).opacity(welcoming).child(recent)
                });
                let floating = div()
                    .absolute()
                    .left(px(left))
                    .w(px(width))
                    .bottom(px(above_composer))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children(headline.map(|headline| div().opacity(welcoming).child(headline)))
                    .when(away && self.slash.is_none(), |d| {
                        let jump = ui::icon_button("jump", "arrow-down", &theme)
                            .occlude()
                            .size(px(32.))
                            .glass(Glass::Menu, 16., &theme)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.transcript.update(cx, |t, cx| {
                                    t.list.set_follow_mode(gpui::FollowMode::Tail);
                                    t.list.scroll_to_end();
                                    cx.notify();
                                });
                            }));
                        let jump = jump.with_animation("jump-in", motion::fade(), |d, t| d.opacity(t));
                        d.child(div().flex().justify_center().child(jump))
                    })
                    .children(self.render_slash_menu(theme, cx))
                    .children(waiting)
                    .children(chips);
                div()
                    .relative()
                    .size_full()
                    .child(self.transcript.clone())
                    .children(fades(&theme))
                    .children((at.is_some() && !has_composer).then(|| {
                        stand_in(typed, [model.clone(), thinking.clone(), access.to_owned()], busy, None, &theme)
                    }))
                    .children(recent)
                    .child(floating)
                    .into_any_element()
            }
            Page::Settings => {
                let tab = self.settings_tab as usize;
                let (phase, off) = self.settings_turn.to(&tab.to_string(), tab, window, cx);
                let settings = self.render_settings(theme, window, cx);
                div().relative().size_full().opacity(phase).top(px(off)).child(settings).into_any_element()
            }
            Page::Schedules => self.render_schedules(theme, cx).into_any_element(),
            Page::Agents => self.render_roster(theme, cx),
            Page::Welcome => self.render_welcome(theme, cx),
        };
        let toast = self.toast.as_ref().map(|(_, text)| {
            let act = self.toast_act.clone();
            let toast = div()
                .id("toast")
                .absolute()
                .top(px(HEADER + 8.))
                .right(px(20.))
                .max_w(px(440.))
                .max_h(px(320.))
                .overflow_y_scroll()
                .occlude()
                .px_4()
                .py_3()
                .glass(Glass::Menu, 14., &theme)
                .text_size(ui::words(13.))
                .line_height(ui::words(19.))
                .text_color(theme.text)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toast = None;
                    this.toast_act = None;
                    cx.notify();
                }))
                .child(text.clone())
                .children(act.map(|act| {
                    let label = match act {
                        ToastAct::Copy(_) => "Copy",
                        ToastAct::End(_) => "End it",
                        ToastAct::AllowNotices => "Allow notices of programs",
                        _ => "Undo",
                    };
                    div().mt_2().child(ui::button("toast-act", label, &theme).on_click(cx.listener(
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.toast = None;
                            this.toast_act = None;
                            match &act {
                                ToastAct::Copy(text) => {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
                                    this.show_toast("Copied".into(), cx);
                                }
                                ToastAct::Reopen(id) => this.undo_close(Some(id), window, cx),
                                ToastAct::AllowNotices => {
                                    this.request(json!({"type": "settings_set", "programsTell": true}), cx);
                                }
                                ToastAct::UndoClose => this.undo_close(None, window, cx),
                                ToastAct::End(id) => {
                                    this.request(json!({"type": "block_close", "block": id}), cx);
                                }
                                ToastAct::UndoProject(folder) => {
                                    this.request(json!({"type": "undo", "folder": folder}), cx);
                                }
                            }
                            cx.notify();
                        },
                    )))
                }));
            toast.with_animation("toast", motion::fade(), |d, t| d.opacity(t))
        });
        // The sidebar slides out to the left as the page takes its place.
        let sidebar = (shown > 0.).then(|| {
            let sidebar = match settings {
                true => self.render_settings_list(sidebar_width, theme, cx).into_any_element(),
                false => {
                    self.sidebar.update(cx, |sidebar, _| sidebar.fit(sidebar_width, theme));
                    let room = StyleRefinement::default().w(px(sidebar_width)).h_full();
                    // What is not drawn anew is not told to a screen reader either.
                    match window.is_a11y_active() {
                        true => div().size_full().child(self.sidebar.clone()).into_any_element(),
                        false => self.sidebar.clone().cached(room).into_any_element(),
                    }
                }
            };
            let left = px(sidebar_width * (shown - 1.));
            let place = div().absolute().top_0().bottom_0().opacity(shown);
            if at_right { place.right(left) } else { place.left(left) }.child(sidebar)
        });
        // Over the page, for as long as the mouse is there.
        let peeking = (peeks_list && shown == 0. && !is_list_block).then(|| {
            self.sidebar.update(cx, |sidebar, _| sidebar.fit(sidebar_width, theme));
            let list = div().w(px(sidebar_width)).h_full().child(self.sidebar.clone());
            let place = div().absolute().top_0().bottom_0().occlude().bg(theme.frame.alpha(1.)).shadow_xl();
            let place = if at_right { place.right_0() } else { place.left_0() };
            place.child(list).with_animation("peek", motion::fade(), |d, t| d.opacity(t))
        });
        let top_bar = (shown < 1. && !settings).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(GAP + BUTTONS))
                .h(px(HEADER))
                .pl(px(LIGHTS))
                .flex()
                .items_center()
                .gap_1()
                .opacity(1. - shown)
                .on_mouse_down(MouseButton::Left, drag_window)
                .child(self.render_toggle(theme, cx))
                .child(self.render_new_chat(theme, cx))
        });
        // Of the chats at the top, the one at the right has the button of the panel.
        let chats = drawn.iter().filter(|one| one.stack.shown().starts_with("chat:") && one.stack.layer.is_none());
        let last =
            chats.filter(|one| one.stack.bounds.y < whole.y + gap + 1.).max_by(|a, b| a.now.x.total_cmp(&b.now.x));
        let last = last.map(|one| one.stack.shown().to_owned());
        let is_corner =
            |one: &Drawn| one.stack.layer.is_none() && one.stack.bounds.x < gap + 1. && one.stack.bounds.y < gap + 1.;
        let is_first = !is_chat || at.is_some_and(is_corner);
        let is_last = last.as_ref() == Some(&looked_at);
        let header = (!has_head).then(|| {
            self.render_header(
                theme,
                welcome,
                if is_first { beside_buttons } else { 0. },
                is_last,
                column_width < 520.,
                4.,
                cx,
            )
        });
        // Another chat fades in where the last one was.
        let open = self.transcript.read(cx).replica.open.clone().unwrap_or_default();
        let (chat_phase, _) = self.chat_turn.to(&open, 0, window, cx);
        let looked = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .relative()
            .children(header)
            .child(div().flex_1().min_h_0().opacity(if is_chat { chat_phase } else { 1. }).child(page))
            .children(self.draw_usage(theme, window, cx))
            .children(self.render_find(theme, cx))
            .into_any_element();
        let (page_phase, _) = self.page_turn.to(&(self.page as usize).to_string(), 0, window, cx);
        let layout = &self.blocks.layout;
        let tab_at = layout.active();
        let (tab_phase, tab_off) = self.blocks.tab_turn.to(&tab_at.to_string(), tab_at, window, cx);
        let mut looked = Some(looked);
        let mut stacks = Vec::new();
        if !is_chat {
            stacks.push(placed(whole).id("page").flex().flex_col().opacity(page_phase).children(looked.take()));
        }
        let mut edges = Some(if is_chat { self.render_edges(&drawn, false, theme, cx) } else { Vec::new() });
        for (ix, one) in drawn.iter().enumerate().filter(|_| is_chat) {
            if one.stack.layer.is_some() {
                let below = edges.take().into_iter().flatten();
                stacks.extend(below.enumerate().map(|(ix, edge)| div().id(("below", ix)).child(edge)));
            }
            let beside = if is_corner(one) { beside_buttons } else { 0. };
            let block = Block::parse(one.stack.shown());
            let is_tool = !matches!(block, Some(Block::Chat(_)) | None);
            let has_head = is_tool || one.stack.blocks.len() > 1 || one.stack.layer.is_some();
            let (turned, off_side) = self.turned(one, window, cx);
            let head = has_head.then(|| self.render_head(one, beside, theme, window, cx));
            let is_tool_block = matches!(block, Some(Block::Tool(_)));
            let content = match block {
                Some(Block::Chat(id)) if id == self.active => looked.take(),
                Some(Block::Chat(id)) => {
                    let is_last = last.as_deref() == Some(one.stack.shown());
                    self.render_column(id, has_head, beside, is_last, theme, cx)
                }
                Some(Block::List) => {
                    let width = one.stack.bounds.w;
                    self.sidebar.update(cx, |sidebar, _| sidebar.fit(width, theme));
                    let room = StyleRefinement::default().w(px(width)).h_full();
                    let body = div().flex_1().min_h_0().relative().overflow_hidden().bg(theme.code);
                    let body = match window.is_a11y_active() {
                        true => body.child(self.sidebar.clone()),
                        false => body.child(self.sidebar.clone().cached(room)),
                    };
                    Some(body.into_any_element())
                }
                Some(Block::Pull) => {
                    let body = div().flex_1().min_h_0().flex().flex_col().bg(theme.code);
                    Some(body.child(self.render_pull(theme, cx)).into_any_element())
                }
                Some(Block::Tool(tool)) => {
                    let body = self.render_tool(tool, one.stack.bounds.w, theme, window, cx);
                    Some(div().flex_1().min_h_0().relative().overflow_hidden().child(body).into_any_element())
                }
                Some(Block::There(chat, tool)) => {
                    let body = self.render_there(chat, tool, one.stack.bounds.w, theme, window, cx);
                    let room = div().flex_1().min_h_0().relative().overflow_hidden().bg(theme.code);
                    Some(room.child(body).into_any_element())
                }
                Some(Block::Shell(shell)) => {
                    let body = div().flex_1().min_h_0().relative().overflow_hidden();
                    Some(body.children(self.shell_of(&shell)).into_any_element())
                }
                Some(Block::Page(page)) => {
                    let body = self.render_page_block(&page, theme, cx);
                    Some(div().flex_1().min_h_0().relative().overflow_hidden().child(body).into_any_element())
                }
                Some(Block::View(view)) => {
                    let body = self.render_view(&view, one.stack.bounds.w, theme, cx);
                    Some(div().flex_1().min_h_0().relative().overflow_hidden().child(body).into_any_element())
                }
                None => None,
            };
            let is_used = used.as_deref() == Some(one.stack.shown());
            let foot = self.render_foot(one.stack.shown(), is_used, one.stack.bounds.w, theme, cx);
            // One that is alone in its place may do without its head until the mouse is there.
            let hides = heads_hide && one.stack.layer.is_none() && one.stack.blocks.len() < 2 && beside == 0.;
            let hides = hides && !is_tool_block && !self.is_panel(&one.stack);
            let head = head.map(|head| match hides {
                false => head,
                true => div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(TITLE))
                    .group("head")
                    .child(
                        div().size_full().bg(theme.canvas).invisible().group_hover("head", |s| s.visible()).child(head),
                    )
                    .into_any_element(),
            });
            // Drawn after what it lies on.
            let (head, over) = if hides { (None, head) } else { (head, None) };
            let is_dim = dims > 0. && used.as_deref().is_some_and(|used| used != one.stack.shown());
            let to = one.stack.bounds;
            // It is laid out as large as it will be, and shows as much as there is room for.
            // What is in a chat is in its middle, and stays there while the room for it changes.
            let is_chat_block = matches!(Block::parse(one.stack.shown()), Some(Block::Chat(_)));
            let (off, tall) = if is_chat_block { ((one.now.w - to.w) / 2., one.now.h) } else { (0., to.h) };
            let inner = div()
                .absolute()
                .top_0()
                .left(px(off))
                .w(px(to.w))
                .h(px(tall))
                .flex()
                .flex_col()
                .children(head)
                .children(content.map(|content| match is_tool {
                    true => {
                        let content = div().relative().size_full().flex().flex_col().left(px(off_side)).child(content);
                        div().flex_1().min_h_0().overflow_hidden().opacity(turned).child(content).into_any_element()
                    }
                    false => content,
                }))
                .children(foot);
            let takes = Block::parse(one.stack.shown()) == Some(Block::Chat(self.active));
            let inner = inner.when(takes, |d| Self::takes_drops(d, theme, cx));
            // The message box is a view of the system, so a chat stays where it is.
            let side = if is_chat_block { 0. } else { tab_off };
            let shine = page_phase * tab_phase * if is_dim { 1. - dims } else { 1. };
            let inner = inner.relative().children(over).when(shine < 1., |d| d.opacity(shine));
            let inner = div().relative().size_full().left(px(side)).child(inner);
            let stack =
                placed(one.now).id(("stack", ix)).overflow_hidden().text_size(ui::words(13.)).text_color(theme.text);
            let stack = stack.when(has_cards && one.stack.layer.is_none(), |d| {
                d.rounded(px(RADIUS)).bg(theme.canvas.opacity(1. - page_through)).border_1().border_color(
                    if used.as_deref() == Some(one.stack.shown()) { theme.text.opacity(0.2) } else { theme.hairline },
                )
            });
            stacks.push(stack.child(inner).when(one.stack.layer.is_some(), |d| {
                d.occlude()
                    .rounded(px(RADIUS))
                    .bg(theme.canvas)
                    .border_1()
                    .border_color(theme.text.opacity(0.16))
                    .shadow_xl()
            }));
        }
        let below = edges.take().into_iter().flatten();
        stacks.extend(below.enumerate().map(|(ix, edge)| div().id(("below", ix)).child(edge)));
        if is_chat && drawn.is_empty() {
            stacks.push(placed(whole).id("empty").child(self.render_empty_tab(theme, cx)));
        }
        if let Some(at) = bar {
            let beside = if at.x == 0. && at.y == 0. { beside_buttons } else { 0. };
            let tabs = placed(at).id("tabs-of-project").child(self.render_tabs(beside, theme, cx));
            // Over the blocks if it hides otherwise.
            stacks.push(tabs.when(prefs.tabs_hide, |d| d.occlude().bg(theme.popover).shadow_xl()));
        }
        let frame = if is_chat { self.render_frame(&drawn, theme, cx) } else { Vec::new() };
        let main = div()
            .id("main")
            .role(gpui::Role::Main)
            .absolute()
            .left(px(card_left))
            .top(px(card_top))
            .right(px(card_right))
            .bottom(px(GAP))
            .flex()
            .flex_col()
            .rounded(px(RADIUS))
            // Cards lie on the frame itself.
            .when(!has_cards, |d| {
                d.bg(theme.canvas.opacity(1. - page_through)).border_1().border_color(theme.hairline).overflow_hidden()
            })
            // On the page and not on the root, which is covered by what lies on the glass.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.attach(paths.paths(), cx)))
            .children(stacks)
            .children(frame)
            .children(self.render_lost(theme, cx))
            .children(self.render_key_hints(theme, window, cx));
        let glass = self.sidebar_glass.clone().map(|glass| div().absolute().inset_0().child(glass));
        let root = div()
            .size_full()
            .relative()
            .font_family(crate::theme::SANS)
            .key_context("Workspace")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key_down));
        // On a Mac it is a view of the system, above the window.
        #[cfg(mac)]
        let composer = None::<gpui::AnyElement>;
        #[cfg(not(mac))]
        let composer = self.composer.as_ref().and_then(|composer| composer.element(&theme, window, cx));
        let voice = self.render_voice(theme, window, cx);
        let palette = self.draw_palette(theme, window, cx);
        let row_menu = menu!(self, row_menu, row, window, cx, self.render_row_menu(theme, window, cx));
        let tab_menu = menu!(self, tab_menu, tab, window, cx, self.render_tab_menu(theme, window, cx));
        let block_menu = menu!(self, block_menu, block, window, cx, self.render_block_menu(theme, window, cx));
        let message_menu = menu!(self, message_menu, message, window, cx, self.render_message_menu(theme, window, cx));
        let icon_panel = menu!(self, icon_panel, icon, window, cx, self.render_icon_panel(theme, window, cx));
        self.with_actions(root, cx)
            .children(glass)
            // The glass would otherwise swallow scrolling.
            .child(div().absolute().inset_0().occlude().bg(theme.frame))
            .children(sidebar)
            .child(main)
            .children(top_bar)
            .child(Self::listen_to_hand(cx))
            .children(peeking)
            .children(composer)
            .children(voice)
            .children((shown == 1.).then(|| self.render_edge(sidebar_width, cx)))
            .children(palette)
            .children(self.render_ssh_question(theme, cx))
            .children(row_menu)
            .children(tab_menu)
            .children(block_menu)
            .children(message_menu)
            .children(self.render_large(theme, window, cx))
            .children(icon_panel)
            .children(has_strip.then(|| crate::frame::strip(card_left, &theme)))
            .children(toast)
            .children(crate::frame::edges(window))
    }
}

impl Attachment {
    pub fn wire(&self) -> Value {
        json!({"name": self.name, "mimeType": self.mime, "data": self.data, "isText": self.preview.is_none()})
    }
}

pub fn image_attachment(name: &str, format: ImageFormat, bytes: Vec<u8>) -> Result<Attachment, &'static str> {
    let mime = match format {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Webp => "image/webp",
        ImageFormat::Gif => "image/gif",
        _ => return Err("use PNG, JPEG, WebP or GIF"),
    };
    if bytes.len() as u64 > MAX_ATTACHMENT {
        return Err("it is larger than 12 MB");
    }
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(Attachment { name: name.into(), mime, data, preview: Some(Arc::new(Image::from_bytes(format, bytes))) })
}

fn read_attachment(path: &std::path::Path) -> Result<Attachment, &'static str> {
    let info = std::fs::metadata(path).map_err(|_| "it cannot be read")?;
    if !info.is_file() {
        return Err("it is not a file");
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    let format = match extension.as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "webp" => Some(ImageFormat::Webp),
        "gif" => Some(ImageFormat::Gif),
        _ => None,
    };
    if format.is_none() && info.len() > MAX_TEXT_ATTACHMENT {
        return Err("text files can be up to 512 KB");
    }
    if info.len() > MAX_ATTACHMENT {
        return Err("it is larger than 12 MB");
    }
    let bytes = std::fs::read(path).map_err(|_| "it cannot be read")?;
    match format {
        Some(format) => image_attachment(&name, format, bytes),
        None => {
            let data = String::from_utf8(bytes).map_err(|_| "only images and text files work")?;
            Ok(Attachment { name, mime: "text/plain", data, preview: None })
        }
    }
}

/// The answers of a question as buttons, each of which says which question it is about.
fn notice_buttons(asks: &Dialog) -> Vec<gpui::SystemNotificationAction> {
    let button = |option: &String| gpui::SystemNotificationAction {
        id: format!("{}\n{option}", asks.id).into(),
        label: option.clone().into(),
    };
    asks.options.iter().map(button).collect()
}
