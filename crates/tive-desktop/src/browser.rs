//! A web page beside the chat: mostly the one that is being made.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{AnyElement, Context, Entity, FontWeight, ImageFormat, Subscription, Window, canvas, div, prelude::*, px};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::computers::Forwards;
use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::motion::Glide;
use crate::panel::{EDGE, Tool};
use crate::panes::{Visit, Web, Wish};
use crate::theme::Theme;
use crate::ui::{self, Reachable as _};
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

struct Tab {
    id: usize,
    /// There once it has been somewhere.
    web: Option<Rc<Web>>,
    visit: Visit,
    /// The tab with the link that led here, to return to.
    opener: Option<usize>,
    /// Where it could not go, and why.
    problem: Option<(String, String)>,
    /// It asks for pages as a phone does.
    phone: bool,
}

impl Tab {
    /// Without one, it shows what runs here.
    fn has_page(&self) -> bool {
        self.web.is_some() && self.problem.is_none() && (self.visit.loading || !self.visit.address.is_empty())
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

/// The tabs of a project. There is always one.
struct Tabs {
    all: Vec<Tab>,
    chosen: usize,
}

pub struct Browser {
    /// By folder. They stay as they are while another project is open.
    tabs: HashMap<String, Tabs>,
    folder: String,
    next_id: usize,
    address: Entity<TextInput>,
    servers: Vec<Server>,
    strip: ui::Strip,
    /// Where the servers of another computer are here.
    pub forwards: Forwards,
    wishes: UnboundedSender<Wish>,
    turn: RefCell<Turn>,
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

    /// Only the chosen page is in sight, if any.
    pub fn show(&self, visible: bool) {
        let chosen = self.tab().filter(|tab| visible && tab.has_page()).map(|tab| tab.id);
        for tab in self.tabs.values().flat_map(|tabs| &tabs.all) {
            if let Some(web) = &tab.web {
                web.set_visible(Some(tab.id) == chosen);
            }
        }
    }

    /// Adds a tab after the chosen one and chooses it.
    fn add(&mut self, web: Option<Web>) {
        let opener = self.tab().filter(|_| web.is_some()).map(|tab| tab.id);
        let tab = Tab {
            id: self.next_id,
            web: web.map(Rc::new),
            visit: Visit::default(),
            opener,
            problem: None,
            phone: false,
        };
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
    }

    fn write_address(&self, cx: &mut gpui::App) {
        let address = self.tab().map(|tab| self.forwards.there(&tab.visit.address)).unwrap_or_default();
        self.address.update(cx, |input, cx| input.set_text(&address, cx));
    }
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
            let input = cx.new(|cx| TextInput::new("Port, address or search", "", cx).selecting_all());
            let typed = cx.subscribe_in(&input, window, |this, input, event, window, cx| match event {
                InputEvent::Submit => {
                    if let Some(address) = address(input.read(cx).text()) {
                        this.visit(&address, window, cx);
                        if let Some(web) = this.browser.as_ref().and_then(Browser::web) {
                            web.focus();
                        }
                    }
                }
                InputEvent::Cancel => this.focus_main(window, cx),
                _ => {}
            });
            let (wishes, mut wished) = unbounded();
            self.browser = Some(Browser {
                tabs: HashMap::new(),
                folder: String::new(),
                next_id: 0,
                address: input,
                servers: Vec::new(),
                strip: ui::Strip::default(),
                forwards: Forwards::default(),
                wishes,
                turn: RefCell::default(),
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
    fn load(&mut self, id: usize, address: &str, window: &mut Window, cx: &mut Context<Self>) {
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
        if !self.shows_tool(Tool::Browser) {
            return;
        }
        let Some(browser) = &mut self.browser else { return };
        let Some(tabs) = browser.tabs.get_mut(&browser.folder) else { return };
        let (mut changed, mut moved) = (false, false);
        for (ix, tab) in tabs.all.iter_mut().enumerate() {
            let Some(web) = &tab.web else { continue };
            let visit = web.visit();
            if visit != tab.visit {
                changed = true;
                moved |= ix == tabs.chosen && visit.address != tab.visit.address;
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
        if changed {
            cx.notify();
        }
    }

    pub fn visit(&mut self, address: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        let Some(tabs) = browser.tabs.get_mut(&browser.folder) else { return };
        let Some(tab) = tabs.all.get_mut(tabs.chosen) else { return };
        if tab.web.is_none() {
            tab.web = Web::new(browser.wishes.clone(), window).map(Rc::new);
        }
        (tab.problem, tab.visit.loading) = (None, tab.web.is_some());
        let id = tab.id;
        browser.address.update(cx, |input, cx| input.set_text(address, cx));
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
                let web = Web::new(browser.wishes.clone(), window);
                let id = browser.next_id;
                browser.add(web);
                if let Some(tabs) = browser.tabs.get_mut(&browser.folder) {
                    tabs.chosen = before;
                }
                self.load(id, &address, window, cx);
                return cx.notify();
            }
            Wish::Failed(page, why) => {
                let typed = browser.address.read(cx).text().to_owned();
                let tabs = browser.tabs.values_mut().flat_map(|tabs| &mut tabs.all);
                for tab in tabs.filter(|tab| tab.web.as_ref().is_some_and(|web| web.is(&page))) {
                    tab.problem = Some((typed.clone(), why.clone()));
                    tab.visit.loading = false;
                }
                // What was typed stays, to be corrected.
                return cx.notify();
            }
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
            let tab = Tab { id: browser.next_id, web, visit, opener: None, problem: None, phone: false };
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

    /// Something for the page in sight, if the keyboard is in the browser.
    pub fn with_page(&self, window: &Window, cx: &Context<Self>, run: impl FnOnce(&Web)) {
        let browser = self.browser.as_ref().filter(|browser| browser.is_typing(window, cx));
        if let Some(web) = browser.and_then(Browser::web) {
            run(web);
        }
    }

    pub fn focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &self.browser else { return };
        crate::mac::take_keyboard(window);
        browser.address.update(cx, |input, cx| input.select_all(cx));
        window.focus(&gpui::Focusable::focus_handle(browser.address.read(cx), cx), cx);
    }

    fn toggle_phone(&mut self, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        let Some(tabs) = browser.tabs.get_mut(&browser.folder) else { return };
        let Some(tab) = tabs.all.get_mut(tabs.chosen) else { return };
        tab.phone = !tab.phone;
        if let Some(web) = &tab.web {
            web.set_phone(tab.phone);
        }
        cx.notify();
    }

    pub fn step_page(&mut self, by: isize, cx: &mut Context<Self>) {
        let tabs = self.browser.as_ref().and_then(|browser| browser.tabs.get(&browser.folder));
        if let Some(tabs) = tabs.filter(|tabs| !tabs.all.is_empty()) {
            let next = (tabs.chosen as isize + by).rem_euclid(tabs.all.len() as isize);
            self.choose_page(next as usize, cx);
        }
    }

    /// The tabs of a project, for an agent.
    pub fn pages_of(&self, folder: &str) -> Value {
        let tabs = self.browser.as_ref().and_then(|browser| browser.tabs.get(folder));
        let there = |address: &str| match &self.browser {
            Some(browser) => browser.forwards.there(address),
            None => address.to_owned(),
        };
        let pages = tabs.into_iter().flat_map(|tabs| {
            tabs.all.iter().enumerate().filter(|(_, tab)| tab.web.is_some()).map(|(ix, tab)| {
                let visit = &tab.visit;
                json!({"tab": tab.id, "address": there(&visit.address), "title": visit.title, "chosen": ix == tabs.chosen})
            })
        });
        Value::Array(pages.collect())
    }

    /// The page in a tab of a project, or in the chosen one.
    pub fn page_of(&self, folder: &str, tab: Option<usize>) -> Option<(usize, Rc<Web>)> {
        let tabs = self.browser.as_ref()?.tabs.get(folder)?;
        let tab = match tab {
            Some(id) => tabs.all.iter().find(|tab| tab.id == id)?,
            None => tabs.all.get(tabs.chosen)?,
        };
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
        let spare = |tab: &Tab| tab.web.is_none();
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
            let tab = Tab { id, web: None, visit: Visit::default(), opener: None, problem: None, phone: false };
            browser.insert(folder.to_owned(), tab);
            browser.tabs[folder].chosen
        });
        let wishes = browser.wishes.clone();
        let tabs = browser.tabs.get_mut(folder)?;
        tabs.chosen = at;
        let tab = tabs.all.get_mut(at)?;
        if tab.web.is_none() {
            tab.web = Web::new(wishes, window).map(Rc::new);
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

    pub fn close_page(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(browser) = &mut self.browser {
            let mut tabs = browser.tabs.values().flat_map(|tabs| &tabs.all);
            if let Some(web) = tabs.find(|tab| tab.id == id).and_then(|tab| tab.web.as_ref()) {
                web.close();
            }
            browser.remove(|tab| tab.id == id);
            browser.write_address(cx);
        }
        cx.notify();
    }

    /// Closes the chosen tab, or the panel if there is nothing left in it.
    pub fn close_this_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &self.browser else { return };
        let is_last = browser.tabs.get(&browser.folder).is_none_or(|tabs| tabs.all.len() < 2);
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
    fn quote_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.browser.as_ref().and_then(Browser::tab) else { return };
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
                this.blocks.layout.zoomed = None;
                this.focus_main(window, cx);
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
        let visit = &tab.visit;
        let pages = tabs.all.iter().enumerate().map(|(ix, tab)| {
            let id = tab.id;
            let close = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                this.close_page(id, cx);
            });
            ui::open_tab(("page-tab", id), tab.name(), ix == tabs.chosen, "Close this tab", close, &theme)
                .on_click(cx.listener(move |this, _, _, cx| this.choose_page(ix, cx)))
        });
        let plus = || {
            ui::icon_button("new-page", "plus", &theme)
                .size(px(26.))
                .flex_none()
                .tooltip(ui::tip_of(crate::sidebar::tip("new-tab", cx)))
                .on_click(cx.listener(|this, _, window, cx| this.new_page(window, cx)))
        };
        // One page needs no tab, and the tools above already have theirs.
        let several = tabs.all.len() > 1;
        let strip = div()
            .flex_none()
            .pl(px(EDGE))
            .pr(px(5.))
            .h(px(32.))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(px(12.))
            .child(ui::tabs("page-tabs", &browser.strip, tabs.chosen, pages.collect(), &theme, window, cx))
            .child(plus());
        let tool = |id: &'static str, icon: &'static str, tip: &'static str, enabled: bool| {
            ui::icon_button(id, icon, &theme).size(px(26.)).when(!enabled, |d| d.opacity(0.35)).tooltip(ui::tip_of(tip))
        };
        let go = |step: fn(&Web)| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, _| {
                this.browser.as_ref().and_then(Browser::web).into_iter().for_each(|web| step(web));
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
                    .child(ui::field(&browser.address, &theme).py(px(3.))),
            )
            .when(has_page, |d| {
                let phone =
                    tool("page-phone", "phone", if tab.phone { "As on a computer" } else { "As on a phone" }, true)
                        .when(tab.phone, |d| d.glass(Glass::Chosen, 9., &theme))
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_phone(cx)));
                d.child(phone)
                    .child(
                        tool("page-quote", "camera", "Add a picture of it to the message", true)
                            .on_click(cx.listener(|this, _, window, cx| this.quote_page(window, cx))),
                    )
                    .child(
                        tool("page-outside", "open", "Open in your browser", true)
                            .on_click(move |_, _, cx| cx.open_url(&outside)),
                    )
            })
            .when(!several && tab.web.is_some(), |d| d.child(plus()));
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
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child("This page did not load"))
                .child(div().text_size(px(12.5)).text_center().text_color(theme.faint).child(why.clone()))
                .child(ui::button("load-again", "Try again", &theme).mt_3().on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.visit(&again, window, cx);
                    },
                )))
                .into_any_element()
        } else {
            self.render_servers(browser, theme, cx)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(several, |d| d.child(strip))
            .child(bar)
            .child(div().flex_1().min_h_0().relative().left(px(left)).opacity(turned).flex().flex_col().child(body))
            .into_any_element()
    }

    /// Instead of an empty page: what runs here.
    fn render_servers(&self, browser: &Browser, theme: Theme, cx: &Context<Self>) -> AnyElement {
        let page = div().flex_1().flex().flex_col().items_center().justify_center().gap(px(4.)).p_6();
        if browser.servers.is_empty() {
            return page
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.soft).child("Nothing is running yet"))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_center()
                        .text_color(theme.faint)
                        .child("Start your app, in the terminal or by asking the agent, and it shows up here"),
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
                .h(px(40.))
                .px_3()
                .flex()
                .items_center()
                .gap_3()
                .cursor_pointer()
                .hover(move |s| s.bg(theme.hover))
                .active(move |s| s.bg(theme.pressed))
                .child(ui::dot(if server.ours { theme.added } else { theme.faint }))
                .child(div().font_weight(FontWeight::MEDIUM).child(format!("localhost:{}", server.port)))
                .child(div().flex_1())
                .child(div().text_size(px(12.)).text_color(theme.faint).child(server.name.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.visit(&address, window, cx)))
                .into_any_element()
        });
        page.child(div().pb_2().text_color(theme.muted).child("Running on this computer"))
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

#[cfg(test)]
mod tests {
    use super::{address, after_closing};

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
