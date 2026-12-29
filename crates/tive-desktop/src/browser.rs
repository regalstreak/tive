//! A web page beside the chat: mostly the one that is being made.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{
    AnyElement, Bounds, Context, Entity, FontWeight, ImageFormat, Pixels, Subscription, Window, canvas, div,
    prelude::*, px,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::blocks::Block;
use crate::computers::Forwards;
use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::lang::tr;
use crate::motion::Glide;
use crate::panel::{EDGE, Held, Tool};
use crate::panes::{Visit, Web, Wish};
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::Workspace;

/// A program on this machine that serves something.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Server {
    port: u16,
    name: String,
    /// It runs in the folder of the chat.
    ours: bool,
}

pub struct Tab {
    pub id: usize,
    /// What a layout calls it, also after a restart.
    key: String,
    /// There once it has been somewhere.
    pub web: Option<Rc<Web>>,
    pub visit: Visit,
    /// The tab with the link that led here, to return to.
    opener: Option<usize>,
    /// Where it could not go, and why.
    problem: Option<(String, String)>,
    /// The screen it is shown at, if not all of its room.
    pub screen: Option<Screen>,
    /// In sight as of the last time it was drawn, and when it last was or an agent used it.
    pub is_seen: Cell<bool>,
    pub used: Instant,
    /// Nobody looked at it for long. It has no `web` then.
    #[cfg(mac)]
    pub asleep: Option<crate::asleep::Asleep>,
}

impl Tab {
    fn new(id: usize, web: Option<Rc<Web>>) -> Self {
        let key = uuid::Uuid::new_v4().simple().to_string();
        Self {
            id,
            key,
            web,
            visit: Visit::default(),
            opener: None,
            problem: None,
            screen: None,
            is_seen: Cell::new(false),
            used: Instant::now(),
            #[cfg(mac)]
            asleep: None,
        }
    }

    #[cfg(mac)]
    fn sleeps(&self) -> bool {
        self.asleep.is_some()
    }

    /// Pages elsewhere are the bridge's, which looks after them.
    #[cfg(not(mac))]
    fn sleeps(&self) -> bool {
        false
    }

    /// It went somewhere, and is there or sleeps.
    fn is_open(&self) -> bool {
        self.web.is_some() || self.sleeps()
    }

    /// Without one, it shows what runs here.
    pub fn has_page(&self) -> bool {
        self.is_open() && self.problem.is_none() && (self.visit.loading || !self.visit.address.is_empty())
    }

    #[cfg(not(mac))]
    fn is_gone(&self, pages: &[tive_core::replica::Page]) -> bool {
        self.web.as_ref().is_some_and(|web| web.is_gone(pages))
    }

    fn name(&self) -> String {
        let address = self.visit.address.split_once("://").map_or("", |(_, rest)| rest);
        let host = address.split('/').next().unwrap_or_default();
        let name = if self.visit.title.trim().is_empty() { host } else { self.visit.title.trim() };
        if name.is_empty() { "New tab".into() } else { name.to_owned() }
    }
}

/// The screen of some device, that a page is shown at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub name: &'static str,
    pub width: f32,
    pub height: f32,
    /// It asks for pages as a phone does.
    pub phone: bool,
}

pub const SCREENS: [Screen; 5] = [
    Screen { name: "iPhone", width: 393., height: 852., phone: true },
    Screen { name: "Small phone", width: 360., height: 640., phone: true },
    Screen { name: "Large phone", width: 430., height: 932., phone: true },
    Screen { name: "Tablet", width: 820., height: 1180., phone: true },
    Screen { name: "Laptop", width: 1280., height: 800., phone: false },
];

impl Screen {
    pub fn of_own(width: f32, height: f32, phone: bool) -> Self {
        Self { name: "Own size", width: width.clamp(200., 4000.), height: height.clamp(200., 4000.), phone }
    }

    pub fn turned(self) -> Self {
        Self { width: self.height, height: self.width, ..self }
    }
}

/// The middle of the room, as large as the screen. One that is too wide is made smaller, by as much
/// as it says; of one that is too high there is less to see.
pub fn within(room: Bounds<Pixels>, screen: Option<(f32, f32)>) -> (Bounds<Pixels>, f32) {
    let Some((width, height)) = screen else { return (room, 1.) };
    let scale = (f32::from(room.size.width) / width).clamp(0.1, 1.);
    let size = gpui::size(px(width * scale), px(height * scale).min(room.size.height));
    let (left, top) = ((room.size.width - size.width) / 2., (room.size.height - size.height) / 2.);
    (Bounds::new(room.origin + gpui::point(left, top), size), scale)
}

/// The tabs of a project. There is always one.
pub struct Tabs {
    pub all: Vec<Tab>,
    chosen: usize,
}

pub struct Browser {
    /// By folder. They stay as they are while another project is open.
    pub tabs: HashMap<String, Tabs>,
    folder: String,
    next_id: usize,
    address: Entity<TextInput>,
    servers: Vec<Server>,
    strip: ui::Strip,
    /// Where the servers of another computer are here.
    pub forwards: Forwards,
    pub wishes: UnboundedSender<Wish>,
    turn: RefCell<Turn>,
    /// Pages that are blocks of their own, by what the layout calls them.
    out: HashSet<String>,
    /// The address of each of those.
    fields: HashMap<usize, (Entity<TextInput>, Subscription)>,
    /// Closed a moment ago, by folder.
    parked: Vec<(Instant, String, Tab)>,
    /// How often each was sent elsewhere by someone else, as far as this window went along.
    led: HashMap<String, u64>,
    /// Closed by themselves; their blocks go as well.
    gone: Vec<String>,
    /// The page on which someone points at a thing.
    pub pointing: Option<usize>,
    _typed: Subscription,
}

/// From one tab to the next, as between terminals.
#[derive(Default)]
struct Turn {
    folder: String,
    /// The tab in sight: which, and the how many-th.
    id: usize,
    at: usize,
    side: f32,
    done: Glide,
}

/// How far a page comes in from the side its tab is on.
const AWAY: f32 = 18.;

pub use tive_proto::address::of as address;

/// So many addresses are kept of pages that are blocks.
const MOST_KEPT: usize = 200;

/// For the next start.
fn remember_address(key: String, address: String, cx: &mut gpui::App) {
    Prefs::change(cx, |prefs| {
        if prefs.pages.len() >= MOST_KEPT && !prefs.pages.contains_key(&key) {
            prefs.pages.pop_first();
        }
        prefs.pages.insert(key, address);
    });
}

impl Browser {
    pub fn is_typing(&self, window: &Window, cx: &gpui::App) -> bool {
        gpui::Focusable::focus_handle(self.address.read(cx), cx).is_focused(window)
            || self.web().is_some_and(|web| web.has_keyboard())
    }

    fn tab(&self) -> Option<&Tab> {
        let tabs = self.tabs.get(&self.folder)?;
        tabs.all.get(tabs.chosen)
    }

    pub fn web(&self) -> Option<&Rc<Web>> {
        self.tab()?.web.as_ref()
    }

    /// What is in sight: the chosen page of the tool, and those that are blocks.
    /// `covered` are those that something of ours floats over: a picture takes their place.
    pub fn show(&self, tool: bool, pages: &[String], covered: bool) {
        let chosen = self.tab().filter(|_| tool).map(|tab| tab.id);
        for tab in self.all() {
            let is_seen = tab.has_page() && (Some(tab.id) == chosen || pages.contains(&tab.key));
            tab.is_seen.set(is_seen);
            if let Some(web) = &tab.web {
                web.set_covered(is_seen && covered);
                web.set_visible(is_seen);
            }
        }
    }

    fn all(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.values().flat_map(|tabs| &tabs.all)
    }

    fn in_folder(&self, folder: &str, tab: Option<usize>) -> Option<&Tab> {
        let tabs = self.tabs.get(folder)?;
        match tab {
            Some(id) => tabs.all.iter().find(|tab| tab.id == id),
            None => tabs.all.get(tabs.chosen),
        }
    }

    fn by_id(&self, id: usize) -> Option<&Tab> {
        self.all().find(|tab| tab.id == id)
    }

    fn by_key(&self, key: &str) -> Option<&Tab> {
        self.all().find(|tab| tab.key == key)
    }

    pub fn is_out(&self, id: usize) -> bool {
        self.by_id(id).is_some_and(|tab| self.out.contains(&tab.key))
    }

    /// The field with the address of a page.
    fn field(&self, id: usize) -> &Entity<TextInput> {
        self.fields.get(&id).filter(|_| self.is_out(id)).map_or(&self.address, |(field, _)| field)
    }

    /// The tool shows a page that is not a block of its own, or an empty one.
    fn settle(&mut self) {
        for tabs in self.tabs.values_mut() {
            let is_in = |tab: &Tab| !self.out.contains(&tab.key);
            if tabs.all.get(tabs.chosen).is_some_and(is_in) {
                continue;
            }
            let near = (0..tabs.all.len()).filter(|ix| is_in(&tabs.all[*ix])).min_by_key(|ix| ix.abs_diff(tabs.chosen));
            tabs.chosen = near.unwrap_or_else(|| {
                tabs.all.push(Tab::new(self.next_id, None));
                self.next_id += 1;
                tabs.all.len() - 1
            });
        }
    }

    /// Out of sight and quiet, for as long as it can be brought back.
    fn park(&mut self, id: usize) {
        for (folder, tabs) in &mut self.tabs {
            let Some(ix) = tabs.all.iter().position(|tab| tab.id == id) else { continue };
            let tab = tabs.all.remove(ix);
            let opener = tabs.all.iter().position(|one| Some(one.id) == tab.opener);
            tabs.chosen = match opener.filter(|_| ix == tabs.chosen) {
                Some(opener) => opener,
                None => after_closing(tabs.chosen, ix, tabs.all.len()),
            };
            if let Some(web) = &tab.web {
                web.set_visible(false);
                web.run("document.querySelectorAll('video,audio').forEach(one => one.pause())");
            }
            if tab.is_open() {
                self.parked.push((Instant::now(), folder.clone(), tab));
            }
            break;
        }
        self.fields.remove(&id);
        self.settle();
    }

    /// Whether it was still there.
    fn unpark(&mut self, key: &str) -> bool {
        let Some(at) = self.parked.iter().position(|(_, _, tab)| tab.key == key) else { return false };
        let (_, folder, tab) = self.parked.remove(at);
        self.insert(folder, tab);
        true
    }

    /// Ends those that nobody wanted back.
    fn forget_parked(&mut self, time: Duration) {
        self.parked.retain(|(at, _, tab)| {
            let stays = at.elapsed() < time;
            if !stays {
                tab.web.iter().for_each(|web| web.close());
            }
            stays
        });
    }

    /// Adds a tab after the chosen one and chooses it.
    fn add(&mut self, web: Option<Web>) {
        let opener = self.tab().filter(|_| web.is_some()).map(|tab| tab.id);
        let tab = Tab { opener, ..Tab::new(self.next_id, web.map(Rc::new)) };
        self.next_id += 1;
        self.insert(self.folder.clone(), tab);
    }

    fn insert(&mut self, folder: String, tab: Tab) {
        let tabs = self.tabs.entry(folder).or_insert(Tabs { all: Vec::new(), chosen: 0 });
        tabs.chosen = (tabs.chosen + 1).min(tabs.all.len());
        tabs.all.insert(tabs.chosen, tab);
    }

    /// Removes a tab, wherever it is. The one that opened it, or else the one next
    /// to it, takes its place.
    fn remove(&mut self, is_it: impl Fn(&Tab) -> bool) {
        for tabs in self.tabs.values_mut() {
            if let Some(ix) = tabs.all.iter().position(&is_it) {
                let gone = tabs.all.remove(ix);
                self.gone.push(gone.key.clone());
                self.fields.remove(&gone.id);
                let opener = tabs.all.iter().position(|tab| Some(tab.id) == gone.opener);
                tabs.chosen = match opener.filter(|_| ix == tabs.chosen) {
                    Some(opener) => opener,
                    None => after_closing(tabs.chosen, ix, tabs.all.len()),
                };
            }
        }
        if self.tab().is_none() {
            self.add(None);
        }
        self.settle();
    }

    fn write_address(&self, cx: &mut gpui::App) {
        let address = self.tab().map(|tab| self.forwards.there(&tab.visit.address)).unwrap_or_default();
        self.address.update(cx, |input, cx| input.set_text(&address, cx));
    }
}

/// What it looks like, or looked like when it fell asleep.
fn glance(tab: &Tab) -> Option<std::sync::Arc<gpui::RenderImage>> {
    #[cfg(mac)]
    if let Some(asleep) = &tab.asleep {
        return asleep.picture.clone();
    }
    tab.web.as_ref()?.glance()
}

/// Which tab is chosen once the one at `closed` is gone and `left` remain.
pub fn after_closing(chosen: usize, closed: usize, left: usize) -> usize {
    let chosen = if closed < chosen { chosen - 1 } else { chosen };
    chosen.min(left.saturating_sub(1))
}

impl Workspace {
    pub fn show_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.start_browser(window, cx);
        self.refresh_browser(cx);
    }

    fn start_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.browser.is_none() {
            let (input, typed) = Self::address_field(None, window, cx);
            let (wishes, mut wished) = unbounded();
            self.browser = Some(Browser {
                tabs: HashMap::new(),
                folder: String::new(),
                next_id: 0,
                address: input,
                servers: Vec::new(),
                strip: ui::Strip::default(),
                forwards: self.forwards.clone(),
                wishes,
                turn: RefCell::default(),
                out: HashSet::new(),
                fields: HashMap::new(),
                parked: Vec::new(),
                led: HashMap::new(),
                gone: Vec::new(),
                pointing: None,
                _typed: typed,
            });
            cx.spawn_in(window, async move |this, cx| {
                while let Some(wish) = wished.next().await {
                    if this.update_in(cx, |this, window, cx| this.grant(wish, window, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
            // A page changes on its own, and nothing else would tell.
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_millis(400)).await;
                    if this.update_in(cx, |this, window, cx| this.look_at_pages(window, cx)).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    /// Where an address is typed: of one page, or of the one in the tool.
    fn address_field(
        id: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<TextInput>, Subscription) {
        let input = cx.new(|cx| TextInput::new("Port, address or search", "", cx).selecting_all());
        let typed = cx.subscribe_in(&input, window, move |this, input, event, window, cx| match event {
            InputEvent::Submit => {
                let Some(address) = address(input.read(cx).text()) else { return };
                let Some(id) = id.or_else(|| Some(this.browser.as_ref()?.tab()?.id)) else { return };
                this.visit_in(id, &address, window, cx);
                let tab = this.browser.as_ref().and_then(|browser| browser.by_id(id));
                tab.and_then(|tab| tab.web.as_ref()).into_iter().for_each(|web| web.focus());
            }
            InputEvent::Cancel => this.focus_main(window, cx),
            _ => {}
        });
        (input, typed)
    }

    /// Where a page is, for the next start and for all other devices.
    fn keep_page(&mut self, key: String, address: String, title: &str, cx: &mut Context<Self>) {
        let knows = self.columns.iter().find(|column| column.id == self.home);
        if knows.is_some_and(|home| home.transcript.read(cx).replica.can("board")) {
            let folder = self.transcript.read(cx).replica.meta.cwd.clone();
            let mut keep = json!({"type": "page_keep", "page": key, "folder": folder, "address": address});
            if !title.is_empty() {
                keep["title"] = title.into();
            }
            self.request_home(keep);
        }
        remember_address(key, address, cx);
    }

    /// Pages that someone else sent elsewhere go there here as well.
    pub fn board_told(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(home) = self.columns.iter().find(|column| column.id == self.home) else { return };
        let Some(browser) = &mut self.browser else { return };
        let mut goes = Vec::new();
        for tab in browser.tabs.values().flat_map(|tabs| &tabs.all).filter(|tab| browser.out.contains(&tab.key)) {
            let Some(card) = home.transcript.read(cx).replica.board.by_id(&tab.key).cloned() else { continue };
            let before = browser.led.insert(tab.key.clone(), card.led);
            // One that this window has nothing of yet, as another device opened it.
            let is_empty = !tab.has_page();
            let is_led = before.is_some_and(|before| before != card.led) || is_empty;
            goes.extend(card.address.filter(|address| is_led && !address.is_empty()).map(|address| (tab.id, address)));
        }
        for (id, address) in goes {
            self.visit_in(id, &address, window, cx);
        }
    }

    /// Every project has its own tabs.
    pub fn refresh_browser(&mut self, cx: &mut Context<Self>) {
        let folder = self.transcript.read(cx).replica.meta.cwd.clone();
        let Some((browser, folder)) = self.browser.as_mut().zip(folder) else { return };
        if browser.folder != folder {
            browser.folder = folder;
            browser.servers.clear();
            if browser.tab().is_none() {
                browser.add(None);
            }
            browser.write_address(cx);
        }
        self.command("servers", json!({}), cx);
        self.pages_listed(cx);
    }

    pub fn servers_found(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        browser.servers = Vec::deserialize(&frame["servers"]).unwrap_or_default();
        // The pages of a project ask its other servers for things, by their ports.
        // Those of others stay where they are until someone goes there.
        let ours: Vec<_> = browser.servers.iter().filter(|server| server.ours).map(|server| server.port).collect();
        if crate::panes::ARE_OURS && !self.is_here() {
            ours.into_iter().for_each(|port| self.forward(port, None, window, cx));
        }
        cx.notify();
    }

    /// Loads an address in a tab, once there is a way to it.
    pub fn load(&mut self, id: usize, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        let later = address.to_owned();
        let again =
            move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| this.load(id, &later, window, cx);
        let Some(address) = self.lead_here(address, window, cx, again) else { return };
        let tabs = self.browser.iter().flat_map(|browser| browser.tabs.values()).flat_map(|tabs| &tabs.all);
        if let Some(web) = tabs.filter(|tab| tab.id == id).find_map(|tab| tab.web.as_ref()) {
            web.load(&address);
        }
    }

    fn look_at_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_in_tool = self.shows_tool(Tool::Browser);
        let time = self.undo_time(cx);
        let Some(browser) = &mut self.browser else { return };
        browser.forget_parked(time);
        #[cfg(mac)]
        self.rest_pages(window, cx);
        let Some(browser) = &mut self.browser else { return };
        if !is_in_tool && browser.out.is_empty() {
            return;
        }
        let Some(tabs) = browser.tabs.get_mut(&browser.folder) else { return };
        let (mut changed, mut moved) = (false, false);
        let mut went = Vec::new();
        for (ix, tab) in tabs.all.iter_mut().enumerate() {
            let Some(web) = &tab.web else { continue };
            let visit = web.visit();
            if visit != tab.visit {
                changed = true;
                moved |= ix == tabs.chosen && visit.address != tab.visit.address;
                let is_elsewhere = visit.address != tab.visit.address;
                let is_named = !visit.loading && (visit.title != tab.visit.title || tab.visit.loading);
                if browser.out.contains(&tab.key) && !visit.address.is_empty() && (is_elsewhere || is_named) {
                    let address = browser.forwards.there(&visit.address);
                    went.push((tab.id, tab.key.clone(), address, visit.title.clone(), is_elsewhere));
                }
                if visit.loading {
                    tab.problem = None;
                }
                tab.visit = visit;
            }
        }
        if moved {
            let is_typing = gpui::Focusable::focus_handle(browser.address.read(cx), cx).is_focused(window);
            if !is_typing || browser.tab().is_some_and(|tab| !tab.visit.address.is_empty()) {
                browser.write_address(cx);
            }
        }
        for (id, _, address, ..) in went.iter().filter(|(.., is_elsewhere)| *is_elsewhere) {
            if let Some((field, _)) = browser.fields.get(id) {
                field.update(cx, |input, cx| input.set_text(address, cx));
            }
        }
        for (_, key, address, title, _) in went {
            self.keep_page(key, address, &title, cx);
        }
        if changed {
            cx.notify();
        }
    }

    /// In the page of the tool.
    pub fn visit(&mut self, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.browser.as_ref().and_then(Browser::tab).map(|tab| tab.id);
        id.into_iter().for_each(|id| self.visit_in(id, address, window, cx));
    }

    /// Shows an address next to a block: in the page that is there already, or in a new one.
    pub fn open_page_beside(&mut self, anchor: &str, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_pages(window, cx);
        let here = self.blocks.layout.tab().blocks();
        let same =
            |tab: &&Tab| tab.visit.address.starts_with(address) && here.contains(&Block::Page(tab.key.clone()).id());
        let known =
            self.browser.as_ref().and_then(|browser| browser.all().find(same)).map(|tab| (tab.id, tab.key.clone()));
        if let Some((id, key)) = known {
            self.choose_block(&Block::Page(key).id(), window, cx);
            return self.visit_in(id, address, window, cx);
        }
        let key = uuid::Uuid::new_v4().simple().to_string();
        let block = Block::Page(key.clone()).id();
        let spot = tive_core::layout::Spot::Beside(anchor.to_owned(), tive_core::layout::Side::Right);
        self.blocks.layout.place(&block, &spot);
        self.keep_layout(cx);
        self.prepare_pages(window, cx);
        let id = self.browser.as_ref().and_then(|browser| browser.by_key(&key)).map(|tab| tab.id);
        id.into_iter().for_each(|id| self.visit_in(id, address, window, cx));
    }

    fn visit_in(&mut self, id: usize, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        let wishes = browser.wishes.clone();
        let is_in = |tabs: &Tabs| tabs.all.iter().any(|tab| tab.id == id);
        let folder = browser.tabs.iter().find(|(_, tabs)| is_in(tabs)).map(|(folder, _)| folder.clone());
        let own = folder.filter(|folder| cx.global::<Prefs>().own_logins.contains(folder));
        let Some(tab) = browser.tabs.values_mut().flat_map(|tabs| &mut tabs.all).find(|tab| tab.id == id) else {
            return;
        };
        #[cfg(mac)]
        drop(tab.asleep.take());
        if tab.web.is_none() {
            tab.web = Web::new(wishes, own.as_deref(), window).map(Rc::new);
        }
        (tab.problem, tab.visit.loading) = (None, tab.web.is_some());
        browser.field(id).clone().update(cx, |input, cx| input.set_text(address, cx));
        self.load(id, address, window, cx);
        cx.notify();
    }

    fn grant(&mut self, wish: Wish, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        match wish {
            Wish::Open(page) => {
                let web = Web::of(page, browser.wishes.clone(), window);
                browser.add(web);
            }
            Wish::Close(page) => {
                browser.remove(|tab| tab.web.as_ref().is_some_and(|web| web.is(&page)));
            }
            Wish::Visit(address) => {
                // Behind the one that is read, as in other browsers.
                let Some(before) = browser.tabs.get(&browser.folder).map(|tabs| tabs.chosen) else { return };
                let own =
                    Some(browser.folder.as_str()).filter(|folder| cx.global::<Prefs>().own_logins.contains(*folder));
                let web = Web::new(browser.wishes.clone(), own, window);
                let id = browser.next_id;
                browser.add(web);
                if let Some(tabs) = browser.tabs.get_mut(&browser.folder) {
                    tabs.chosen = before;
                }
                self.load(id, &address, window, cx);
                return cx.notify();
            }
            Wish::Failed(page, why) => {
                let is_it = |tab: &Tab| tab.web.as_ref().is_some_and(|web| web.is(&page));
                let id = browser.all().find(|tab| is_it(tab)).map(|tab| tab.id);
                let field = id.map_or(&browser.address, |id| browser.field(id));
                let typed = field.read(cx).text().to_owned();
                for tab in browser.tabs.values_mut().flat_map(|tabs| &mut tabs.all).filter(|tab| is_it(tab)) {
                    tab.problem = Some((typed.clone(), why.clone()));
                    tab.visit.loading = false;
                }
                // What was typed stays, to be corrected.
                return cx.notify();
            }
            Wish::Draw => return cx.notify(),
            Wish::Say(text) => return self.show_toast(text, cx),
            Wish::Tell(command) => {
                let kind = command["type"].as_str().unwrap_or_default().to_owned();
                return self.command(&kind, command, cx);
            }
        }
        browser.write_address(cx);
        cx.notify();
    }

    /// Pages of the bridge's own browser. Here they are only cards: the app has
    /// a browser that is better.
    #[cfg(mac)]
    pub fn pages_listed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }

    #[cfg(mac)]
    pub fn page_said(&mut self, _: &Value, _: &mut Window, _: &mut Context<Self>) {}

    /// Shows a page that an agent opened, in ours.
    #[cfg(mac)]
    pub fn show_page_of_bridge(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.transcript.read(cx).replica.pages.iter().find(|page| page.id == id).cloned();
        let Some(page) = page else { return };
        self.show_tool(Tool::Browser, window, cx);
        self.new_page(window, cx);
        self.visit(&page.address, window, cx);
    }

    /// Pages of the bridge's own browser, which are the tabs here.
    #[cfg(not(mac))]
    pub fn pages_listed(&mut self, cx: &mut Context<Self>) {
        let pages = self.transcript.read(cx).replica.pages.clone();
        let Some(browser) = &mut self.browser else { return cx.notify() };
        for page in &pages {
            let mut tabs = browser.tabs.values().flat_map(|tabs| &tabs.all);
            if tabs.any(|tab| tab.web.as_ref().is_some_and(|web| web.heard(page))) {
                continue;
            }
            // One of an agent, or that another page opened.
            let web = Some(Rc::new(Web::known(page, browser.wishes.clone())));
            let visit = web.as_ref().map(|web| web.visit()).unwrap_or_default();
            let tab = Tab { visit, ..Tab::new(browser.next_id, web) };
            browser.next_id += 1;
            // The empty one that every project has makes room for it.
            let tabs = browser.tabs.entry(page.folder.clone()).or_insert(Tabs { all: Vec::new(), chosen: 0 });
            tabs.all.retain(|tab| tab.web.is_some());
            tabs.chosen = tabs.all.len();
            tabs.all.push(tab);
        }
        for tab in browser.tabs.values_mut().flat_map(|tabs| &mut tabs.all) {
            let page = tab.web.as_ref().and_then(|web| pages.iter().find(|page| web.is_called(&page.id)));
            let Some(page) = page else { continue };
            tab.problem = page.problem.as_ref().map(|why| (page.address.clone(), why.clone()));
        }
        while browser.tabs.values().flat_map(|tabs| &tabs.all).any(|tab| tab.is_gone(&pages)) {
            browser.remove(|tab| tab.is_gone(&pages));
        }
        cx.notify();
    }

    /// A picture of one, or that it is there now.
    #[cfg(not(mac))]
    pub fn page_said(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.browser.iter().flat_map(|browser| browser.tabs.values().flat_map(|tabs| &tabs.all));
        let web = tabs.filter_map(|tab| tab.web.clone()).find(|web| web.is_for(frame));
        let Some(web) = web else { return };
        if frame["type"] == "page_opened" {
            return web.opened(frame["page"].as_str().unwrap_or_default());
        }
        if frame["type"] == "page_asks" {
            let address = web.visit().address;
            let site =
                address.split("://").nth(1).and_then(|rest| rest.split('/').next()).unwrap_or_default().to_owned();
            let question = frame["text"].as_str().unwrap_or_default();
            let level = gpui::PromptLevel::Info;
            let answer = window.prompt(level, &format!("{site} asks"), Some(question), &["OK", "Cancel"], cx);
            return cx.spawn(async move |_, _| web.answer(answer.await == Ok(0))).detach();
        }
        if frame["type"] == "page_pointed" {
            return web.pointed(frame);
        }
        // Taking a picture apart takes longer than a frame may.
        let (data, frame) = (frame["data"].as_str().unwrap_or_default().to_owned(), frame.clone());
        cx.spawn_in(window, async move |this, cx| {
            let most = (4000., 4000.);
            let picture = cx.background_spawn(async move { crate::transcript::decode_picture(&data, most) }).await;
            this.update_in(cx, |_, window, cx| {
                web.shows(picture, &frame, window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Shows a page that an agent opened.
    #[cfg(not(mac))]
    pub fn show_page_of_bridge(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tool(Tool::Browser, window, cx);
        self.pages_listed(cx);
        let Some(browser) = &mut self.browser else { return };
        if let Some(tabs) = browser.tabs.get_mut(&browser.folder) {
            let at = tabs.all.iter().position(|tab| tab.web.as_ref().is_some_and(|web| web.is_called(id)));
            tabs.chosen = at.unwrap_or(tabs.chosen);
        }
        browser.write_address(cx);
        cx.notify();
    }

    pub fn new_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Pages may only be blocks here, and then this one goes with them.
        let here = self.blocks.layout.tab().blocks();
        if !here.contains(&Block::Tool(Tool::Browser).id()) {
            if let Some(page) = here.iter().find(|id| matches!(Block::parse(id), Some(Block::Page(_)))) {
                return self.new_page_with(page, window, cx);
            }
        }
        self.show_tool(Tool::Browser, window, cx);
        let Some(browser) = self.browser.as_mut().filter(|browser| !browser.folder.is_empty()) else { return };
        // One that is still empty will do.
        if browser.tab().is_none_or(|tab| tab.web.is_some()) {
            browser.add(None);
        }
        browser.write_address(cx);
        if let Some(composer) = &self.composer {
            composer.blur();
        }
        window.focus(&gpui::Focusable::focus_handle(browser.address.read(cx), cx), cx);
        cx.notify();
    }

    fn choose_page(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        if let Some(tabs) = browser.tabs.get_mut(&browser.folder) {
            tabs.chosen = ix.min(tabs.all.len().saturating_sub(1));
        }
        browser.write_address(cx);
        cx.notify();
    }

    /// Something for the page that has the keyboard.
    pub fn with_page(&self, window: &Window, cx: &Context<Self>, run: impl FnOnce(&Web)) {
        let Some(browser) = &self.browser else { return };
        let own = self.page_in_use(window, cx).and_then(|key| browser.by_key(&key)?.web.as_ref());
        if let Some(web) = own.or_else(|| browser.web().filter(|_| browser.is_typing(window, cx))) {
            run(web);
        }
    }

    /// The page with the keyboard, if it is a block of its own.
    pub fn page_in_use(&self, window: &Window, cx: &gpui::App) -> Option<String> {
        let browser = self.browser.as_ref()?;
        let here = self.blocks.layout.tab();
        let has_keys = |tab: &&Tab| {
            let field = browser.fields.get(&tab.id);
            field.is_some_and(|(field, _)| gpui::Focusable::focus_handle(field.read(cx), cx).is_focused(window))
                || tab.web.as_ref().is_some_and(|web| web.has_keyboard())
        };
        let out = browser.all().filter(|tab| here.has(&Block::Page(tab.key.clone()).id()));
        out.filter(has_keys).map(|tab| tab.key.clone()).next()
    }

    /// For the steps that test the app, which are in every build.
    pub fn describe_pages(&self) -> String {
        let Some(browser) = &self.browser else { return "none".into() };
        let one = |tab: &Tab| {
            let web = tab.web.as_ref().map(|web| (web.visit().address, web.visit().title, web.describe()));
            format!("{} out={} {web:?}", tab.id, browser.out.contains(&tab.key))
        };
        browser.all().map(one).collect::<Vec<_>>().join("; ")
    }

    /// The same of the page that the tool shows.
    pub fn still_of_browser(&self) -> Option<std::sync::Arc<gpui::RenderImage>> {
        let tab = self.browser.as_ref()?.tab().filter(|tab| tab.has_page())?;
        glance(tab)
    }

    pub fn stop_glancing(&self) {
        let pages = self.browser.iter().flat_map(Browser::all).filter_map(|tab| tab.web.as_ref());
        pages.for_each(|web| web.stop_glancing());
    }

    /// What a page looked like last, which is asked for if nobody has yet.
    pub fn still_of(&self, key: &str) -> Option<std::sync::Arc<gpui::RenderImage>> {
        glance(self.browser.as_ref()?.by_key(key)?)
    }

    pub fn page_name(&self, key: &str) -> String {
        let tab = self.browser.as_ref().and_then(|browser| browser.by_key(key));
        tab.map_or_else(|| "Page".into(), Tab::name)
    }

    /// The keyboard goes to the address of a page that is a block, or into the page.
    pub fn focus_page(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_pages(window, cx);
        let Some(browser) = &self.browser else { return };
        let Some(tab) = browser.by_key(key) else { return };
        if let Some(web) = tab.web.as_ref().filter(|_| tab.has_page()) {
            return web.focus();
        }
        let field = browser.field(tab.id).clone();
        self.focus_field(&field, window, cx);
    }

    fn focus_field(&mut self, field: &Entity<TextInput>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(composer) = &self.composer {
            composer.blur();
        }
        crate::mac::take_keyboard(window);
        field.update(cx, |input, cx| input.select_all(cx));
        window.focus(&gpui::Focusable::focus_handle(field.read(cx), cx), cx);
    }

    pub fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let own = self.page_in_use(window, cx);
        let Some(browser) = &self.browser else { return };
        let id = own.and_then(|key| browser.by_key(&key)).map(|tab| tab.id);
        let field = id.map_or(&browser.address, |id| browser.field(id)).clone();
        self.focus_field(&field, window, cx);
    }

    /// Every page in the layout has what it needs: also after a restart, from
    /// another device, or once it was brought back.
    pub fn prepare_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let gone = self.browser.as_mut().map(|browser| std::mem::take(&mut browser.gone)).unwrap_or_default();
        let gone = gone.into_iter().map(|key| Block::Page(key).id()).filter(|id| self.blocks.layout.has(id));
        let gone: Vec<_> = gone.collect();
        if !gone.is_empty() {
            gone.iter().for_each(|id| self.blocks.layout.remove(id));
            self.leave_empty(cx);
            self.keep_layout(cx);
        }
        let out: HashSet<_> = self
            .blocks
            .layout
            .blocks()
            .iter()
            .filter_map(|id| match Block::parse(id) {
                Some(Block::Page(key)) => Some(key),
                _ => None,
            })
            .chain(self.held.pages(None))
            .collect();
        if out.is_empty() && self.browser.as_ref().is_none_or(|browser| browser.out.is_empty()) {
            return;
        }
        let Some(folder) = self.transcript.read(cx).replica.meta.cwd.clone() else { return };
        self.start_browser(window, cx);
        if self.browser.as_ref().is_some_and(|browser| browser.folder != folder) {
            self.refresh_browser(cx);
        }
        let home = self.columns.iter().find(|column| column.id == self.home);
        let board = home.map(|home| &home.transcript.read(cx).replica.board);
        let card = |key: &String| Some((key.clone(), board?.by_id(key)?.address.clone()?));
        let known: HashMap<_, _> = out.iter().filter_map(card).filter(|(_, address)| !address.is_empty()).collect();
        let Some(browser) = &mut self.browser else { return };
        browser.out = out;
        let missing: Vec<_> = browser.out.iter().filter(|key| browser.by_key(key).is_none()).cloned().collect();
        let mut loads = Vec::new();
        for key in missing {
            if browser.unpark(&key) {
                continue;
            }
            // What the bridge has is what was last seen on any device.
            let known = known.get(&key).cloned();
            let address = known.or_else(|| cx.global::<Prefs>().pages.get(&key).cloned());
            // The bridge may have kept it open meanwhile.
            let forwards = &browser.forwards;
            let same = browser.tabs.get_mut(&folder).into_iter().flat_map(|tabs| &mut tabs.all).find(|tab| {
                tab.is_open()
                    && !browser.out.contains(&tab.key)
                    && address.as_ref().is_some_and(|address| forwards.there(&tab.visit.address) == *address)
            });
            if let Some(tab) = same {
                tab.key = key;
                continue;
            }
            let id = browser.next_id;
            browser.next_id += 1;
            browser.insert(folder.clone(), Tab { key, ..Tab::new(id, None) });
            loads.extend(address.map(|address| (id, address)));
        }
        browser.settle();
        let shown = browser.all().filter(|tab| browser.out.contains(&tab.key));
        let new = shown.filter(|tab| !browser.fields.contains_key(&tab.id));
        let new = new.map(|tab| (tab.id, tab.key.clone(), browser.forwards.there(&tab.visit.address)));
        let new: Vec<_> = new.collect();
        for (id, key, address) in new {
            let field = Self::address_field(Some(id), window, cx);
            field.0.update(cx, |input, cx| input.set_text(&address, cx));
            if !address.is_empty() {
                self.keep_page(key, address, "", cx);
            }
            if let Some(browser) = &mut self.browser {
                browser.fields.insert(id, field);
            }
        }
        for (id, address) in loads {
            self.visit_in(id, &address, window, cx);
        }
    }

    /// Takes a page out of the tool, to a place of its own.
    fn take_out(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.browser.as_ref().and_then(|browser| browser.by_id(id)) else { return };
        let block = Block::Page(tab.key.clone()).id();
        let anchor = Block::Tool(Tool::Browser).id();
        self.blocks.layout.replace(&anchor, &block);
        self.choose_block(&block, window, cx);
        self.tools_shown(window, cx);
    }

    /// Puts it back among the tabs of the browser.
    fn put_back(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        let Some(key) = browser.by_id(id).map(|tab| tab.key.clone()) else { return };
        browser.out.remove(&key);
        browser.fields.remove(&id);
        if let Some(tabs) = browser.tabs.get_mut(&browser.folder) {
            tabs.chosen = tabs.all.iter().position(|tab| tab.id == id).unwrap_or(tabs.chosen);
        }
        browser.write_address(cx);
        let (block, tool) = (Block::Page(key).id(), Block::Tool(Tool::Browser).id());
        if self.blocks.layout.has(&tool) {
            self.blocks.layout.remove(&block);
        } else {
            self.blocks.layout.replace(&block, &tool);
        }
        self.show_tool(Tool::Browser, window, cx);
    }

    /// A new page as a block, behind the same tabs as another one.
    pub fn new_page_with(&mut self, anchor: &str, window: &mut Window, cx: &mut Context<Self>) {
        let key = uuid::Uuid::new_v4().simple().to_string();
        let block = Block::Page(key).id();
        self.blocks.layout.place(&block, &tive_core::layout::Spot::With(anchor.to_owned()));
        self.choose_block(&block, window, cx);
    }

    pub fn screen_of(&self, id: usize) -> Option<Screen> {
        self.browser.as_ref()?.by_id(id)?.screen
    }

    pub fn set_screen(&mut self, id: usize, screen: Option<Screen>, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        let mut tabs = browser.tabs.values_mut().flat_map(|tabs| &mut tabs.all);
        let Some(tab) = tabs.find(|tab| tab.id == id) else { return };
        tab.screen = screen;
        if let Some(web) = &tab.web {
            let is_phone = screen.is_some_and(|screen| screen.phone);
            web.set_screen(screen.map(|screen| (screen.width, screen.height)), is_phone);
        }
        cx.notify();
    }

    pub fn step_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(browser) = &self.browser else { return };
        let Some(tabs) = browser.tabs.get(&browser.folder) else { return };
        let ours: Vec<_> = (0..tabs.all.len()).filter(|ix| !browser.out.contains(&tabs.all[*ix].key)).collect();
        let Some(at) = ours.iter().position(|ix| *ix == tabs.chosen) else { return };
        let next = ours[(at as isize + by).rem_euclid(ours.len() as isize) as usize];
        self.choose_page(next, cx);
    }

    /// The tabs of a project, for an agent.
    pub fn pages_of(&self, folder: &str) -> Value {
        let tabs = self.browser.as_ref().and_then(|browser| browser.tabs.get(folder));
        let there = |address: &str| match &self.browser {
            Some(browser) => browser.forwards.there(address),
            None => address.to_owned(),
        };
        let pages = tabs.into_iter().flat_map(|tabs| {
            tabs.all.iter().enumerate().filter(|(_, tab)| tab.is_open()).map(|(ix, tab)| {
                let visit = &tab.visit;
                json!({"tab": tab.id, "address": there(&visit.address), "title": visit.title, "chosen": ix == tabs.chosen})
            })
        });
        Value::Array(pages.collect())
    }

    pub fn page_sleeps(&self, folder: &str, tab: Option<usize>) -> bool {
        self.browser.as_ref().and_then(|browser| browser.in_folder(folder, tab)).is_some_and(Tab::sleeps)
    }

    /// The page in a tab of a project, or in the chosen one.
    pub fn page_of(
        &mut self,
        folder: &str,
        tab: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(usize, Rc<Web>)> {
        let id = self.browser.as_ref()?.in_folder(folder, tab)?.id;
        #[cfg(mac)]
        self.wake_page(id, window, cx);
        let _ = (window, cx);
        let tabs = self.browser.as_mut()?.tabs.get_mut(folder)?;
        let tab = tabs.all.iter_mut().find(|tab| tab.id == id)?;
        // One that an agent works with does not fall asleep under it.
        tab.used = Instant::now();
        Some((tab.id, tab.web.clone()?))
    }

    pub fn problem_of(&self, folder: &str, tab: usize) -> Option<String> {
        let tabs = self.browser.as_ref()?.tabs.get(folder)?;
        tabs.all.iter().find(|one| one.id == tab)?.problem.as_ref().map(|(_, why)| why.clone())
    }

    /// Loads an address in a tab of a project, or in a new one.
    pub fn agent_tab(
        &mut self,
        folder: &str,
        tab: Option<usize>,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.start_browser(window, cx);
        let browser = self.browser.as_mut()?;
        // An empty one will do.
        let spare = |tab: &Tab| !tab.is_open();
        let known = browser.tabs.get(folder).and_then(|tabs| match tab {
            Some(id) => tabs.all.iter().position(|tab| tab.id == id),
            None => tabs.all.iter().position(spare),
        });
        if tab.is_some() && known.is_none() {
            return None;
        }
        let at = known.unwrap_or_else(|| {
            let id = browser.next_id;
            browser.next_id += 1;
            let tab = Tab::new(id, None);
            browser.insert(folder.to_owned(), tab);
            browser.tabs[folder].chosen
        });
        let wishes = browser.wishes.clone();
        let tabs = browser.tabs.get_mut(folder)?;
        tabs.chosen = at;
        let tab = tabs.all.get_mut(at)?;
        #[cfg(mac)]
        drop(tab.asleep.take());
        if tab.web.is_none() {
            let own = Some(folder).filter(|folder| cx.global::<Prefs>().own_logins.contains(*folder));
            tab.web = Web::new(wishes, own, window).map(Rc::new);
        }
        tab.problem = None;
        tab.visit.loading = true;
        let id = tab.id;
        if browser.folder == folder {
            browser.write_address(cx);
        }
        self.load(id, address, window, cx);
        Some(id)
    }

    pub fn is_typing_somewhere(&self, window: &Window, cx: &Context<Self>) -> bool {
        self.has_terminal_focus(window, cx) || (self.shows_a_tool() && !self.shows_tool(Tool::Browser))
    }

    /// Closes one. For a minute it can be brought back as it was.
    pub fn close_page(&mut self, id: usize, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        let Some(tab) = browser.by_id(id) else { return };
        let (key, had_page) = (tab.key.clone(), tab.is_open());
        browser.park(id);
        browser.write_address(cx);
        let block = Block::Page(key.clone()).id();
        let before = self.blocks.kept(self.active);
        if before.has(&block) {
            self.blocks.layout.remove(&block);
            self.leave_empty(cx);
            self.keep_layout(cx);
        }
        if had_page {
            self.remember_page(before, key, cx);
        }
        cx.notify();
    }

    pub fn close_page_block(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.browser.as_ref().and_then(|browser| browser.by_key(key)).map(|tab| tab.id) {
            Some(id) => self.close_page(id, cx),
            None => {
                self.blocks.layout.remove(&Block::Page(key.to_owned()).id());
                self.leave_empty(cx);
                self.keep_layout(cx);
            }
        }
        self.focus_main(window, cx);
    }

    /// Brings back one that was closed a moment ago.
    pub fn reopen_page(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(browser) = &mut self.browser {
            browser.unpark(key);
            browser.write_address(cx);
        }
    }

    /// Closes the chosen tab, or the panel if there is nothing left in it.
    pub fn close_this_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.page_in_use(window, cx) {
            return self.close_page_block(&key, window, cx);
        }
        let Some(browser) = &self.browser else { return };
        let is_last = browser
            .tabs
            .get(&browser.folder)
            .is_none_or(|tabs| tabs.all.iter().filter(|tab| !browser.out.contains(&tab.key)).count() < 2);
        match browser.tab() {
            Some(tab) if !is_last || tab.web.is_some() => {
                self.close_page(tab.id, cx);
                // The next ⌘W is meant for the tabs as well.
                if let Some(browser) = &self.browser {
                    window.focus(&gpui::Focusable::focus_handle(browser.address.read(cx), cx), cx);
                }
            }
            _ => self.hide_tool(Tool::Browser, window, cx),
        }
    }

    /// Puts a picture of the page and its address into the message.
    fn quote_page(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.browser.as_ref().and_then(|browser| browser.by_id(id)) else { return };
        let Some(web) = &tab.web else { return };
        let (send, taken) = futures::channel::oneshot::channel();
        let send = std::cell::Cell::new(Some(send));
        web.picture(move |png| drop(send.take().map(|send| send.send(png))));
        let address = tab.visit.address.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(png) = taken.await else { return };
            this.update_in(cx, |this, window, cx| {
                this.attach_picture("Page", ImageFormat::Png, png, cx);
                if let Some(composer) = &this.composer {
                    composer.insert(&format!("{address} "));
                }
                this.blocks.layout.unzoom();
                this.focus_main(window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Cookies and sign-ins of its own for the pages of this project, as for a second account, or
    /// those that all others share. What is open loads anew.
    pub fn toggle_own_logins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.transcript.read(cx).replica.meta.cwd.clone() else { return };
        let was = cx.global::<Prefs>().own_logins.contains(&folder);
        let name = folder.trim_end_matches('/').rsplit('/').next().unwrap_or_default().to_owned();
        let changed = folder.clone();
        Prefs::change(cx, |prefs| {
            if was {
                prefs.own_logins.remove(&changed)
            } else {
                prefs.own_logins.insert(changed)
            };
        });
        // The bridge's own browser does the same, and closes what is open in it.
        self.request(json!({"type": "page_profile", "cwd": folder, "own": !was}), cx);
        self.start_browser(window, cx);
        let tabs = self.browser.as_mut().and_then(|browser| browser.tabs.get_mut(&folder));
        let again: Vec<_> = tabs
            .into_iter()
            .flat_map(|tabs| &mut tabs.all)
            .filter_map(|tab| {
                tab.web.take()?;
                Some((tab.id, tab.visit.address.clone())).filter(|(_, address)| !address.is_empty())
            })
            .collect();
        for (id, address) in again {
            self.visit_in(id, &address, window, cx);
        }
        self.show_toast(
            match was {
                true => format!("Pages of {name} share the sign-ins of the others again"),
                false => format!("Pages of {name} have sign-ins of their own now"),
            },
            cx,
        );
    }

    /// The user points at a thing on the page. What it is and what it looks like go into the message.
    pub fn point_at(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        let was = browser.pointing.take();
        let web = |browser: &Browser, id: usize| browser.by_id(id).and_then(|tab| tab.web.clone());
        if let Some(web) = was.and_then(|was| web(browser, was)) {
            web.point("unpick", |_| {});
        }
        let Some(web) = web(browser, id).filter(|_| was != Some(id)) else { return cx.notify() };
        browser.pointing = Some(id);
        web.focus();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let ask = async |what: &'static str| {
                let (send, said) = futures::channel::oneshot::channel();
                let send = std::cell::Cell::new(Some(send));
                web.point(what, move |answer| drop(send.take().map(|send| send.send(answer))));
                said.await.ok().and_then(Result::ok)
            };
            ask("pick").await;
            let said = loop {
                cx.background_executor().timer(Duration::from_millis(120)).await;
                let goes_on = this.update(cx, |this, _| this.browser.as_ref()?.pointing).ok().flatten() == Some(id);
                if !goes_on {
                    return;
                }
                match ask("picked").await {
                    Some(said) if said.is_empty() => {}
                    other => break other,
                }
            };
            this.update(cx, |this, cx| {
                this.browser.iter_mut().for_each(|browser| browser.pointing = None);
                cx.notify();
            })
            .ok();
            let thing: Value = said.and_then(|said| serde_json::from_str(&said).ok()).unwrap_or_default();
            // It was let go of, or the page went elsewhere.
            if !thing["way"].is_string() {
                return;
            }
            let (send, taken) = futures::channel::oneshot::channel();
            let send = std::cell::Cell::new(Some(send));
            web.picture(move |png| drop(send.take().map(|send| send.send(png))));
            let picture = taken.await.ok().and_then(|picture| cut_out(&picture, &thing));
            this.update_in(cx, |this, window, cx| {
                if let Some(picture) = picture {
                    this.attach_picture("What I point at", ImageFormat::Png, picture, cx);
                }
                let address = this
                    .browser
                    .as_ref()
                    .map(|browser| browser.forwards.there(thing["address"].as_str().unwrap_or_default()));
                let text = |key: &str| thing[key].as_str().unwrap_or_default().to_owned();
                let intro = format!("On {}, `{}`:", address.unwrap_or_default(), text("way"));
                let about = format!("{}\n/* {} */", text("html"), text("style"));
                this.quote(&intro, "html", &about, window, cx);
            })
            .ok();
        })
        .detach();
    }

    pub fn render_browser(&self, theme: Theme, window: &Window, cx: &Context<Self>) -> AnyElement {
        let Some(browser) = &self.browser else { return div().into_any_element() };
        let Some((tabs, tab)) = browser.tabs.get(&browser.folder).zip(browser.tab()) else {
            return div().into_any_element();
        };
        let mut turn = browser.turn.borrow_mut();
        if turn.folder != browser.folder {
            *turn = Turn { folder: browser.folder.clone(), id: tab.id, ..Turn::default() };
        } else if turn.id != tab.id {
            turn.side = if turn.at > tabs.chosen { -1. } else { 1. };
            (turn.id, turn.done) = (tab.id, Glide::from(0.));
        }
        turn.at = tabs.chosen;
        let turned = turn.done.to(1., window, cx).clamp(0., 1.);
        let left = turn.side * AWAY * (1. - turned);
        if let Some(web) = tab.web.as_ref().filter(|_| turned < 1.) {
            web.set_opacity(turned);
        }
        let ours = tabs.all.iter().enumerate().filter(|(_, tab)| !browser.out.contains(&tab.key));
        let several = ours.clone().count() > 1;
        let at = ours.clone().position(|(ix, _)| ix == tabs.chosen).unwrap_or(0);
        let pages = ours.map(|(ix, tab)| {
            let id = tab.id;
            let held = Held { id: Block::Page(tab.key.clone()).id(), title: tab.name(), icon: "globe" };
            let close = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                this.close_page(id, cx);
            });
            ui::open_tab(("page-tab", id), tab.name(), ix == tabs.chosen, "Close this tab", close, &theme)
                .on_drag(held, |held, _, _, cx| cx.new(|_| held.clone()))
                .on_click(cx.listener(move |this, _, _, cx| this.choose_page(ix, cx)))
        });
        let plus = || {
            ui::icon_button("new-page", "plus", &theme)
                .size(px(26.))
                .flex_none()
                .hint(crate::sidebar::tip("new-tab", cx))
                .on_click(cx.listener(|this, _, window, cx| this.new_page(window, cx)))
        };
        // One page needs no tab, and the tools above already have theirs.
        let strip = div()
            .flex_none()
            .pl(px(EDGE))
            .pr(px(5.))
            .h(ui::row(32.))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(ui::words(12.))
            .child(ui::tabs("page-tabs", &browser.strip, at, pages.collect(), &theme, window, cx))
            .child(plus());
        let more = (!several && tab.web.is_some()).then(|| plus().into_any_element());
        let (bar, body) = self.page_parts(browser, tab, more, theme, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(several, |d| d.child(strip))
            .child(bar)
            .child(div().flex_1().min_h_0().relative().left(px(left)).opacity(turned).flex().flex_col().child(body))
            .into_any_element()
    }

    /// What is above a page, and the page.
    fn page_parts(
        &self,
        browser: &Browser,
        tab: &Tab,
        more: Option<AnyElement>,
        theme: Theme,
        cx: &Context<Self>,
    ) -> (gpui::Div, AnyElement) {
        let (id, visit, is_out) = (tab.id, &tab.visit, browser.out.contains(&tab.key));
        let tool = |id: &'static str, icon: &'static str, tip: &'static str, enabled: bool| {
            ui::icon_button(id, icon, &theme).size(px(26.)).when(!enabled, |d| d.opacity(0.35)).hint(tip)
        };
        let go = |step: fn(&Web)| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, _| {
                let tab = this.browser.as_ref().and_then(|browser| browser.by_id(id));
                tab.and_then(|tab| tab.web.as_ref()).into_iter().for_each(|web| step(web));
            })
        };
        let has_page = tab.has_page();
        let outside = visit.address.clone();
        let bar = div()
            .flex_none()
            .px(px(EDGE))
            .pt(px(4.))
            .pb(px(EDGE))
            .flex()
            .items_center()
            .gap(px(2.))
            // There is nowhere to go from what was nowhere yet.
            .when(tab.web.is_some(), |d| {
                d.child(tool("page-back", "back", "Back", visit.can_go_back).on_click(go(Web::back)))
                    .child(tool("page-forward", "right", "Forward", visit.can_go_forward).on_click(go(Web::forward)))
                    .child(
                        tool("page-reload", if visit.loading { "clock" } else { "reload" }, "Reload", has_page)
                            .on_click(go(Web::reload)),
                    )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(tab.web.is_some(), |d| d.px_1())
                    .child(ui::field(browser.field(id), &theme).py(px(3.))),
            )
            .when(has_page, |d| {
                let phone = tool("page-phone", "phone", "Show it as on a phone or another screen", true)
                    .when(tab.screen.is_some(), |d| d.glass(Glass::Chosen, 9., &theme))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_palette(crate::palette::Kind::Screens(id), window, cx);
                    }));
                let points = browser.pointing == Some(id);
                d.child(phone)
                    .child(
                        tool("page-point", "target", "Point at something and tell the agent", true)
                            .when(points, |d| d.glass(Glass::Chosen, 9., &theme))
                            .on_click(cx.listener(move |this, _, window, cx| this.point_at(id, window, cx))),
                    )
                    .child(
                        tool("page-quote", "camera", "Add a picture of it to the message", true)
                            .on_click(cx.listener(move |this, _, window, cx| this.quote_page(id, window, cx))),
                    )
                    .child(
                        tool("page-outside", "open", "Open in your browser", true)
                            .on_click(move |_, _, cx| cx.open_url(&outside)),
                    )
            })
            .when(has_page, |d| {
                let (icon, tip) = match is_out {
                    true => ("dock", "Put it back into the browser"),
                    false => ("split-right", "Give it a place of its own"),
                };
                d.child(tool("page-out", icon, tip, true).on_click(cx.listener(move |this, _, window, cx| {
                    if is_out { this.put_back(id, window, cx) } else { this.take_out(id, window, cx) }
                })))
            })
            .children(more);
        let body = if let Some(web) = tab.web.clone().filter(|_| has_page) {
            let drawn = web.clone();
            let place = canvas(move |bounds, window, _| web.place(bounds, window), |_, (), _, _| {});
            div()
                .flex_1()
                .min_h_0()
                .border_t_1()
                .border_color(theme.hairline)
                .relative()
                .child(place.size_full())
                .children(crate::panes::page_field(&drawn))
                .into_any_element()
        } else if let Some((address, why)) = &tab.problem {
            let again = address.clone();
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(4.))
                .p_6()
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child(tr("This page did not load")))
                .child(div().text_size(ui::words(12.5)).text_center().text_color(theme.faint).child(why.clone()))
                .child(ui::button("load-again", "Try again", &theme).mt_3().on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.visit_in(id, &again, window, cx);
                    },
                )))
                .into_any_element()
        } else {
            self.render_servers(id, browser, theme, cx)
        };
        (bar, body)
    }

    /// A page that is a block of its own.
    pub fn render_page_block(&self, key: &str, theme: Theme, cx: &Context<Self>) -> AnyElement {
        let Some(browser) = &self.browser else { return div().into_any_element() };
        let Some(tab) = browser.by_key(key) else { return div().into_any_element() };
        let (bar, body) = self.page_parts(browser, tab, None, theme, cx);
        div().size_full().flex().flex_col().child(bar).child(body).into_any_element()
    }

    /// A page that lies in a view: itself where nothing is above it and all of it is in sight, and
    /// else its picture, as those of the system lie above all that we draw.
    pub fn render_held_page(&self, key: &str, is_free: bool, theme: &Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let tab = self.browser.as_ref()?.by_key(key)?;
        let web = tab.web.clone().filter(|_| tab.has_page())?;
        let whole = self.held.page(key)?;
        #[cfg(mac)]
        let picture = {
            if whole.get() {
                web.stop_glancing();
            }
            web.glance().filter(|_| !whole.get())
        };
        #[cfg(not(mac))]
        let picture = None::<std::sync::Arc<gpui::RenderImage>>;
        let (drawn, page) = (web.clone(), cx.entity().downgrade());
        let place = canvas(
            move |bounds, window, _| {
                let sight = window.content_mask().bounds.dilate(px(1.));
                let is_whole = is_free && sight.intersect(&bounds) == bounds;
                if cfg!(mac) {
                    let zoom = window.zoomed_by();
                    let real = Bounds::new(bounds.origin.map(|at| at * zoom), bounds.size.map(|side| side * zoom));
                    web.place_zoomed(real, zoom, window);
                } else {
                    web.place(bounds, window);
                }
                if whole.replace(is_whole) != is_whole {
                    window.on_next_frame(move |_, cx| drop(page.update(cx, |_, cx| cx.notify())));
                }
            },
            |_, (), _, _| {},
        );
        let picture = picture.map(|picture| gpui::img(picture).absolute().inset_0().size_full());
        let body = div().size_full().relative().bg(theme.canvas).child(place.size_full()).children(picture);
        Some(body.children(crate::panes::page_field(&drawn)).into_any_element())
    }

    /// Instead of an empty page: what runs here.
    fn render_servers(&self, id: usize, browser: &Browser, theme: Theme, cx: &Context<Self>) -> AnyElement {
        let page = div().flex_1().flex().flex_col().items_center().justify_center().gap(px(4.)).p_6();
        if browser.servers.is_empty() {
            return page
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child(tr("Nothing is running yet")))
                .child(
                    div()
                        .text_size(ui::words(12.5))
                        .text_center()
                        .text_color(theme.faint)
                        .child(tr("Start your app, in the terminal or by asking the agent, and it shows up here")),
                )
                .child(
                    ui::button("look-again", "Look again", &theme)
                        .mt_3()
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_browser(cx))),
                )
                .into_any_element();
        }
        let rows = browser.servers.iter().take(8).enumerate().map(|(ix, server)| {
            let address = format!("http://localhost:{}", server.port);
            div()
                .id(("server", ix))
                .reachable(&theme)
                .aria_label(address.clone())
                .h(px(40.))
                .px_3()
                .flex()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .hover(move |s| s.bg(theme.hover))
                .active(move |s| s.bg(theme.pressed))
                .child(ui::dot(if server.ours { theme.added } else { theme.faint }))
                .child(div().font_weight(FontWeight::MEDIUM).child(tr(format!("localhost:{}", server.port))))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .text_size(ui::words(12.))
                        .text_color(theme.faint)
                        .child(server.name.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.visit_in(id, &address, window, cx)))
                .into_any_element()
        });
        page.child(div().pb_2().text_color(theme.muted).child(tr("Running on this computer")))
            .child(div().w_full().max_w(px(380.)).child(ui::card(rows.collect::<Vec<_>>(), &theme)))
            .into_any_element()
    }

    fn attach_picture(&mut self, name: &str, format: ImageFormat, bytes: Vec<u8>, cx: &mut Context<Self>) {
        match crate::workspace::image_attachment(name, format, bytes) {
            Ok(attachment) => self.attachments.push(attachment),
            Err(why) => self.show_toast(format!("Could not attach the picture: {why}"), cx),
        }
        cx.notify();
    }
}

/// The thing with a little around it, from a picture of the page.
fn cut_out(picture: &[u8], thing: &Value) -> Option<Vec<u8>> {
    const AROUND: f32 = 24.;
    let number = |list: &str, ix: usize| thing[list][ix].as_f64().map(|n| n as f32);
    let picture = image::load_from_memory(picture).ok()?;
    let (across, down) = (picture.width() as f32 / number("room", 0)?, picture.height() as f32 / number("room", 1)?);
    let (x, y) = (number("box", 0)? - AROUND, number("box", 1)? - AROUND);
    let (right, bottom) = (x + number("box", 2)? + 2. * AROUND, y + number("box", 3)? + 2. * AROUND);
    let left = (x.max(0.) * across) as u32;
    let top = (y.max(0.) * down) as u32;
    let width = ((right * across) as u32).min(picture.width()).checked_sub(left).filter(|n| *n > 0)?;
    let height = ((bottom * down) as u32).min(picture.height()).checked_sub(top).filter(|n| *n > 0)?;
    let mut out = std::io::Cursor::new(Vec::new());
    picture.crop_imm(left, top, width, height).write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::{address, after_closing, cut_out, within};

    #[test]
    fn a_screen_is_in_the_middle_of_its_room() {
        let room =
            gpui::Bounds::new(gpui::point(gpui::px(10.), gpui::px(20.)), gpui::size(gpui::px(500.), gpui::px(400.)));
        assert_eq!(within(room, None), (room, 1.));
        let (phone, scale) = within(room, Some((300., 800.)));
        assert_eq!(scale, 1.);
        let (laptop, scale) = within(room, Some((1000., 700.)));
        assert_eq!((laptop.size.width, laptop.size.height, scale), (gpui::px(500.), gpui::px(350.), 0.5));
        assert_eq!((phone.origin.x, phone.origin.y), (gpui::px(110.), gpui::px(20.)));
        assert_eq!((phone.size.width, phone.size.height), (gpui::px(300.), gpui::px(400.)));
    }

    #[test]
    fn what_is_pointed_at_is_cut_out_of_the_picture() {
        let mut page = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(400, 200).write_to(&mut page, image::ImageFormat::Png).unwrap();
        let cut = |place: serde_json::Value| {
            let thing = serde_json::json!({"room": [200, 100], "box": place});
            let cut = cut_out(page.get_ref(), &thing)?;
            image::load_from_memory(&cut).ok().map(|cut| (cut.width(), cut.height()))
        };
        assert_eq!(cut(serde_json::json!([50, 40, 20, 10])), Some((136, 116)));
        assert_eq!(cut(serde_json::json!([0, 0, 500, 500])), Some((400, 200)));
        assert_eq!(cut(serde_json::json!([0, 300, 5, 5])), None);
    }

    #[test]
    fn closing_a_tab_keeps_or_moves_to_the_neighbour() {
        // Before it, itself, itself at the end, after it, and the only one.
        assert_eq!(after_closing(2, 0, 3), 1);
        assert_eq!(after_closing(1, 1, 3), 1);
        assert_eq!(after_closing(3, 3, 3), 2);
        assert_eq!(after_closing(0, 2, 3), 0);
        assert_eq!(after_closing(0, 0, 0), 0);
    }

    #[test]
    fn what_is_typed_becomes_an_address() {
        let is = |typed: &str, wanted: &str| assert_eq!(address(typed).as_deref(), Some(wanted));
        is("3000", "http://localhost:3000");
        is("localhost:5173/a?b", "http://localhost:5173/a?b");
        is("192.168.1.4:80", "http://192.168.1.4:80");
        is("example.com/x", "https://example.com/x");
        is("google.com", "https://www.google.com");
        is("https://a.b", "https://a.b");
        is("how to center", "https://duckduckgo.com/?q=how%20to%20center");
        assert_eq!(address("file:///etc/passwd"), None);
        assert_eq!(address("  "), None);
    }
}
