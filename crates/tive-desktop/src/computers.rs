//! The computers whose chats this app can show: the one it runs on, and others it
//! was connected with. Those let it in as they do a phone, by a code that works
//! once and then by its key, and all of it goes over one encrypted connection.
//!
//! A window looks at one of them. What needs files or programs of this computer
//! asks [`Workspace::is_here`] first.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use gpui::{App, Context, Entity, Global, Subscription, Window, div, prelude::*, px};
use serde_json::{Value, json};
use tive_core::client::{self, Client};
use tive_core::computers::{Book, Computer, command_ids};
use tive_core::remote::{self, Bridge, Shared, Tunnels};
use tive_core::ssh::{self, Place};
use tive_proto::link::Link;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;

use crate::input::{InputEvent, TextInput};
use crate::lang::tr;
use crate::theme::Theme;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::welcome::Progress;
use crate::workspace::{Page, Workspace};

#[derive(Default)]
pub struct Computers {
    stored: Book,
    shared: Shared,
    /// One `ssh` for each computer that is reached by it, for all windows and chats.
    by_ssh: HashMap<String, ssh::Shared>,
    /// What each looked like when it was left, to be there at once.
    kept: HashMap<Option<String>, Value>,
}

impl Global for Computers {}

fn path() -> PathBuf {
    crate::prefs::path().with_file_name("computers.json")
}

impl Computers {
    pub fn load() -> Self {
        Self { stored: Book::load(&path()), ..Self::default() }
    }

    /// What `tive computer` changed meanwhile.
    pub fn look_again(&mut self) {
        self.stored = Book::load(&path());
    }

    fn change(&mut self, change: impl Fn(&mut Book)) {
        change(&mut self.stored);
        match Book::change(&path(), &change) {
            Ok((book, ())) => self.stored = book,
            Err(error) => eprintln!("could not save the computers: {error}"),
        }
    }

    pub fn all(&self) -> &[Computer] {
        &self.stored.computers
    }

    pub fn find(&self, id: Option<&str>) -> Option<&Computer> {
        self.stored.computers.iter().find(|computer| Some(&*computer.id) == id)
    }

    pub fn current(&self) -> Option<String> {
        self.find(self.stored.current.as_deref()).map(|computer| computer.id.clone())
    }
}

/// What this one is called, by others and here.
pub fn own_name() -> String {
    let name = gethostname::gethostname().to_string_lossy().into_owned();
    let name = [".local", ".lan"].iter().find_map(|end| name.strip_suffix(end)).unwrap_or(&name).replace('-', " ");
    if name.trim().is_empty() { "Computer".into() } else { name }
}

/// A connection to one of them.
pub struct Connected {
    pub client: Client,
    /// Asks whether it still is one, as after sleep. The way to this computer
    /// needs no asking.
    pub wake: Option<UnboundedSender<()>>,
    pub tunnels: Option<Tunnels>,
}

pub fn name_of(computer: Option<&str>, cx: &App) -> String {
    cx.global::<Computers>().find(computer).map_or_else(own_name, |computer| computer.name.clone())
}

pub fn connect(computer: Option<&str>, cx: &mut App) -> Connected {
    connect_as(computer, false, cx)
}

/// The same for something that nobody asked for right now: what `ssh` would have to ask fails.
pub fn connect_quietly(computer: Option<&str>, cx: &mut App) -> Connected {
    connect_as(computer, true, cx)
}

fn connect_as(computer: Option<&str>, quietly: bool, cx: &mut App) -> Connected {
    let _inside = crate::runtime().enter();
    let computers = cx.global_mut::<Computers>();
    let Some(computer) = computers.find(computer).cloned() else {
        return Connected { client: client::connect(crate::endpoint()), wake: None, tunnels: None };
    };
    if let Some(place) = computer.ssh() {
        let shared = computers.by_ssh.entry(computer.id.clone()).or_default().clone();
        // One that does not answer must not keep whoever really wants to go there waiting.
        let shared = if quietly && !shared.is_open() { ssh::Shared::default() } else { shared };
        let asker = if quietly { ssh::Asker::Nobody } else { crate::ssh_asks::asker(cx) };
        let (client, wake, tunnels) = ssh::connect(place, own_name(), &shared, asker);
        return Connected { client, wake: Some(wake), tunnels: Some(tunnels) };
    }
    if computers.stored.key.is_none() {
        let key = remote::new_key();
        computers.change(|book| {
            book.key.get_or_insert(key);
        });
    }
    let key = computers.stored.key();
    let bridge = Bridge {
        id: computer.id,
        relay: computer.relay,
        key,
        name: own_name(),
        code: computer.code,
        from_computer: true,
        // `tive` talks to it as well, while the app does.
        also: command_ids(&key),
    };
    let (client, wake, tunnels) = remote::connect_sharing(bridge, &computers.shared);
    Connected { client, wake: Some(wake), tunnels: Some(tunnels) }
}

/// Which computer a link or an address leads to, and what to compare or expect.
fn meant(text: &str) -> Option<(Computer, String)> {
    if let Some(link) = Link::parse(text) {
        let key = remote::fingerprint(&link.bridge)?;
        let said = format!("{} should show {key} beside its code.", link.name);
        return Some((Computer { id: link.bridge, name: link.name, relay: link.relay, code: Some(link.code) }, said));
    }
    // A word that is only begun is no computer yet.
    let place = Place::parse(text).filter(|_| text.contains(['@', '.', ':']) || text.trim().starts_with("ssh "))?;
    let computer = Computer::by_ssh(&place, None);
    let said = format!("Connects with {}, your keys and your settings of ssh.", computer.way());
    Some((computer, said))
}

/// Another computer on its way into the list.
pub struct Adding {
    input: Entity<TextInput>,
    /// What was pasted or typed, once it leads to a computer, and how to know that one.
    found: Option<(Computer, String)>,
    /// Others that the user could mean.
    near: Vec<tive_core::nearby::Near>,
    _typed: Subscription,
}

/// Ports of the other computer that are ports here, for its pages and for its links.
#[derive(Clone, Default)]
pub struct Forwards(Rc<RefCell<HashMap<u16, Forward>>>);

type Later = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Default)]
struct Forward {
    /// None while it is being opened.
    here: Option<u16>,
    serving: Option<Serving>,
    /// What goes on once it is open.
    waiting: Vec<Later>,
}

/// Ends when it is let go of.
struct Serving(JoinHandle<()>);

impl Drop for Serving {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The port an address of the machine itself names.
fn own_port(address: &str) -> Option<u16> {
    let (scheme, rest) = address.split_once("://")?;
    let place = rest.split(['/', '?', '#']).next()?;
    let (host, port) = match place.rsplit_once(':').filter(|(_, port)| port.parse::<u16>().is_ok()) {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (place, if scheme == "https" { 443 } else { 80 }),
    };
    ["localhost", "127.0.0.1", "0.0.0.0", "[::1]"].contains(&host).then_some(port)
}

fn with_port(address: &str, port: u16) -> String {
    let Some((scheme, rest)) = address.split_once("://") else { return address.to_owned() };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    format!("{scheme}://localhost:{port}{}", &rest[end..])
}

impl Forwards {
    fn here(&self, port: u16) -> Option<u16> {
        self.0.borrow().get(&port)?.here
    }

    /// As the other computer would write an address of here.
    pub fn there(&self, address: &str) -> String {
        let open = self.0.borrow();
        let found = own_port(address).and_then(|port| open.iter().find(|(_, forward)| forward.here == Some(port)));
        match found {
            Some((there, forward)) if forward.here != Some(*there) => with_port(address, *there),
            _ => address.to_owned(),
        }
    }
}

impl Workspace {
    /// The chats looked at are of the computer this runs on.
    pub fn is_here(&self) -> bool {
        self.computer.is_none()
    }

    /// Something would be cut off, or not be seen, if the app ended now.
    pub fn is_at_work(&self, cx: &App) -> bool {
        let chats = |column: &crate::beside::Column| {
            let replica = &column.transcript.read(cx).replica;
            replica.meta.busy || replica.sessions.iter().any(|row| row.busy)
        };
        self.columns.iter().any(chats) || self.voice.is_some()
    }

    pub fn is_by_ssh(&self, cx: &App) -> bool {
        cx.global::<Computers>().find(self.computer.as_deref()).is_some_and(|computer| computer.ssh().is_some())
    }

    /// The bridge is the one this app put in place.
    pub fn is_our_bridge(&self) -> bool {
        self.is_here() && std::env::var_os("TIVE_URL").is_none()
    }

    /// Of the one looked at.
    pub fn computer_name(&self, cx: &App) -> String {
        name_of(self.computer.as_deref(), cx)
    }

    pub fn look_at_computer(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if self.computer == id {
            return;
        }
        self.stop_pairing(cx);
        self.stash_draft(cx);
        self.leave_computer(cx);
        self.computer = id.clone();
        cx.update_global(|computers: &mut Computers, _| {
            computers.change(|book| book.current = id.clone());
        });
        self.connect_anew(window, cx);
    }

    /// Lets go of all that belongs to the computer looked at.
    fn leave_computer(&mut self, cx: &mut Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        if !replica.sessions.is_empty() {
            let (computer, kept) = (self.computer.clone(), replica.keep());
            cx.global_mut::<Computers>().kept.insert(computer, kept);
        }
        self.drop_attachments(cx);
        self.forget_computer();
        self.arranged.clear();
        self.aside.clear();
        self.staying.clear();
        self.blocks.restore(None, self.active);
        self.chat_changed();
    }

    /// The same, but for the chats and where they are.
    pub fn forget_computer(&mut self) {
        self.forget_terminals();
        self.forget_views();
        self.logos = Default::default();
        self.forwards = Forwards::default();
        (self.browser, self.changes, self.files, self.find) = (None, None, None, None);
        (self.palette, self.slash, self.row_menu, self.icon_panel, self.form) = (None, None, None, None, None);
        (self.editing, self.filter, self.refused, self.removing_phone) = (None, None, None, None);
        (self.bridge_stopped, self.stopping_bridge) = (false, false);
        self.heard = Default::default();
        self.unseen.clear();
        self.unfolded.clear();
    }

    /// Makes the one connection of this window again: to another computer, or
    /// because there was no bridge when it was made.
    pub fn connect_anew(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.progress, self.lost_since) = (Progress::Idle, None);
        let kept = cx.global::<Computers>().kept.get(&self.computer).cloned();
        let transcript = cx.new(|cx| {
            let mut transcript = crate::transcript::Transcript::new(cx);
            if let Some(kept) = kept {
                transcript.update(
                    |replica| {
                        replica.restore(kept);
                        vec![tive_core::replica::Change::Reset]
                    },
                    cx,
                );
            }
            transcript
        });
        let open = transcript.read(cx).replica.open.clone();
        self.columns_made += 1;
        let id = self.columns_made;
        let connected = connect(self.computer.as_deref(), cx);
        let column = Self::new_column(id, self.computer.clone(), transcript.clone(), connected, window, cx);
        // The chat of the new connection takes the place of the old one, and the layout is
        // that of the other bridge, also for a folder of the same name.
        let layout = self.blocks.kept(self.active);
        self.followed = Default::default();
        (self.active, self.home, self.transcript) = (id, id, transcript);
        self.blocks.bring_back(layout, id);
        self.columns = vec![column];
        if let Some(composer) = &self.composer {
            composer.set_text(open.and_then(|sid| self.drafts.get(&sid)).map_or("", String::as_str));
        }
        self.focus_main(window, cx);
        cx.notify();
    }

    /// The connection says how it is.
    pub fn computer_answered(&mut self, refused: Option<&String>, cx: &mut Context<Self>) {
        self.refused = refused.cloned();
        let Some(id) = self.computer.clone().filter(|_| refused.is_none()) else { return };
        cx.update_global(|computers: &mut Computers, _| {
            // The code has done what it is for.
            if computers.find(Some(&id)).is_some_and(|computer| computer.code.is_some()) {
                computers.change(|book| {
                    book.computers.iter_mut().filter(|computer| computer.id == id).for_each(|one| one.code = None);
                });
            }
        });
    }

    /// What was asleep may have lost its connection without noticing.
    pub fn wake_connections(&self) {
        for wake in self.columns.iter().filter_map(|column| column.wake.as_ref()) {
            wake.send(()).ok();
        }
    }

    /// Before the list is shown, as `tive computer` may have changed it.
    pub fn look_at_computers_again(&self, cx: &mut Context<Self>) {
        cx.update_global(|computers: &mut Computers, _| computers.look_again());
    }

    fn start_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| TextInput::new("user@host, or the link it shows", "", cx));
        let typed = cx.subscribe_in(&input, window, |this, input, event, window, cx| match event {
            InputEvent::Changed => {
                let found = meant(input.read(cx).text());
                if let Some(adding) = &mut this.adding {
                    adding.found = found;
                }
                cx.notify();
            }
            InputEvent::Submit => this.finish_adding(window, cx),
            InputEvent::Cancel => {
                this.adding = None;
                this.focus_main(window, cx);
                cx.notify();
            }
            _ => {}
        });
        window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx), cx);
        self.adding = Some(Adding { input, found: None, near: Vec::new(), _typed: typed });
        let looking = cx.background_executor().spawn(async { tive_core::nearby::all() });
        cx.spawn(async move |this, cx| {
            let near = looking.await;
            this.update(cx, |this, cx| {
                let known = cx.global::<Computers>().all();
                let is_new = |near: &tive_core::nearby::Near| {
                    let is_it = |one: &Computer| one.ssh().is_some_and(|place| place.host.ends_with(&near.address));
                    near.is_on != Some(false) && !known.iter().any(is_it)
                };
                let near: Vec<_> = near.into_iter().filter(is_new).take(10).collect();
                if let Some(adding) = &mut this.adding {
                    adding.near = near;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// To where another computer can be added.
    pub fn add_computer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_tab = crate::settings::SettingsTab::Devices;
        if self.page != Page::Settings {
            self.show_page(Page::Settings, window, cx);
        }
        self.start_adding(window, cx);
    }

    /// As if it had been pasted, for tests.
    pub fn paste_link(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.add_computer(window, cx);
        if let Some(adding) = &self.adding {
            adding.input.update(cx, |input, cx| input.set_text(link, cx));
        }
    }

    fn finish_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((computer, _)) = self.adding.as_mut().and_then(|adding| adding.found.take()) else {
            return self.show_toast("That is neither a link of Tive nor an address for ssh".into(), cx);
        };
        self.adding = None;
        let id = computer.id.clone();
        cx.update_global(|computers: &mut Computers, _| {
            computers.change(|book| book.add(computer.clone()));
        });
        // Paired once more, as it no longer let us in.
        if self.computer.as_ref() == Some(&id) {
            self.leave_computer(cx);
            self.connect_anew(window, cx);
        }
        self.look_at_computer(Some(id), window, cx);
    }

    fn remove_computer(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.computer.as_deref() == Some(id) {
            self.look_at_computer(None, window, cx);
        }
        cx.update_global(|computers: &mut Computers, _| {
            computers.change(|book| book.computers.retain(|computer| computer.id != id));
            computers.kept.remove(&Some(id.to_owned()));
            crate::kept::forget(id);
            computers.by_ssh.remove(id);
        });
        cx.notify();
    }

    // --- its servers ---

    /// An address as the browser of this computer has to load it. None if a way to
    /// it is still being made, after which `again` goes on.
    pub fn lead_here(
        &mut self,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        again: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Option<String> {
        // Elsewhere than on a Mac, pages are loaded by the bridge and so are there already.
        let own = own_port(address);
        let port = own.or_else(|| tive_core::links::returns_to(address));
        let port = port.filter(|_| crate::panes::ARE_OURS && !self.is_here());
        let Some(port) = port else { return Some(address.to_owned()) };
        if let Some(here) = self.forwards.here(port) {
            return Some(if own.is_some() { with_port(address, here) } else { address.to_owned() });
        }
        self.forward(port, Some(Box::new(again)), window, cx);
        None
    }

    /// Makes a port of the other computer one of this.
    pub fn forward(&mut self, port: u16, then: Option<Later>, window: &mut Window, cx: &mut Context<Self>) {
        let home = self.columns.iter().find(|column| column.id == self.home);
        let tunnels = home.and_then(|column| column.tunnels.clone());
        let Some(tunnels) = tunnels else { return };
        if let Some(forward) = self.forwards.0.borrow_mut().get_mut(&port) {
            return forward.waiting.extend(then.filter(|_| forward.here.is_none()));
        }
        let forward = Forward { waiting: then.into_iter().collect(), ..Forward::default() };
        self.forwards.0.borrow_mut().insert(port, forward);
        // Those of a computer that was left meanwhile are nobody's.
        let forwards = self.forwards.clone();
        let opening = crate::runtime().spawn(async move { tunnels.open(port).await });
        cx.spawn_in(window, async move |this, cx| {
            let opened = opening.await;
            this.update_in(cx, |this, window, cx| {
                if !Rc::ptr_eq(&this.forwards.0, &forwards.0) {
                    return;
                }
                let Ok(Ok((here, serving))) = opened else {
                    forwards.0.borrow_mut().remove(&port);
                    return this.show_toast(format!("Could not reach port {port} there"), cx);
                };
                let waiting = {
                    let mut open = forwards.0.borrow_mut();
                    let forward = open.entry(port).or_default();
                    (forward.here, forward.serving) = (Some(here), Some(Serving(serving)));
                    std::mem::take(&mut forward.waiting)
                };
                for then in waiting {
                    then(this, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Opens a link of the computer looked at in the browser of this one. Its own ports
    /// are made ports here first, and so are those that a sign-in comes back to.
    pub fn follow_there(&mut self, target: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (own, back) = (own_port(target), tive_core::links::returns_to(target));
        let Some(port) = own.or(back).filter(|_| !self.is_here()) else { return cx.open_url(target) };
        let Some(here) = self.forwards.here(port) else {
            let target = target.to_owned();
            let again: Later = Box::new(move |this, window, cx| this.follow_there(&target, window, cx));
            return self.forward(port, Some(again), window, cx);
        };
        match own {
            Some(_) => cx.open_url(&with_port(target, here)),
            // What it comes back to is written into it, so no other port will do.
            None if here != port => {
                let why = format!("This sign-in comes back to port {port}, which something else uses on this computer");
                self.show_toast(why, cx);
            }
            None => cx.open_url(target),
        }
    }

    // --- drawing ---

    /// Which computer it is, once there are several; opens the list of them.
    pub fn render_computer(&self, theme: Theme, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if cx.global::<Computers>().all().is_empty() {
            return None;
        }
        let connected = self.transcript.read(cx).replica.connected;
        let color = match connected {
            true => theme.added,
            false if self.refused.is_some() => theme.removed,
            false => theme.working,
        };
        let button = div()
            .id("computer")
            .reachable(&theme)
            .aria_label(self.computer_name(cx))
            .min_w_0()
            .h(ui::row(26.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(7.))
            .rounded(px(8.))
            .cursor_pointer()
            .text_size(ui::words(12.))
            .text_color(theme.muted)
            .hover(move |s| s.bg(theme.hover).text_color(theme.text))
            .hint("Switch computer")
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::keys::ChooseComputer), cx))
            .child(ui::dot(color))
            .child(div().min_w_0().truncate().child(self.computer_name(cx)));
        Some(button)
    }

    pub fn render_devices(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let computers = cx.global::<Computers>().all().to_vec();
        let connected = self.transcript.read(cx).replica.connected;
        let own = (None, own_name(), "This computer".to_owned());
        let others = computers.into_iter().map(|computer| {
            let is_current = self.computer.as_ref() == Some(&computer.id);
            let detail = match () {
                () if !is_current && computer.ssh().is_some() => format!("Reached by {}", computer.way()),
                () if !is_current => "Its chats, agents and terminals, from here".to_owned(),
                () if computer.ssh().is_some() && self.refused.is_some() => self.refused.clone().unwrap_or_default(),
                () if self.refused.is_some() => "It does not let this computer in. Connect it again".to_owned(),
                () if connected => "Connected".to_owned(),
                () => "Connecting…".to_owned(),
            };
            (Some(computer.id), computer.name, detail)
        });
        let rows = std::iter::once(own).chain(others).map(|(id, name, detail)| {
            let is_current = self.computer == id;
            let key = id.clone().unwrap_or_else(|| "own".into());
            let wanted = id.clone();
            let choose = match is_current {
                true => div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(tr("In use"))
                    .child(ui::icon("check", &theme).size(px(13.)).text_color(theme.accent))
                    .into_any_element(),
                false => ui::button(gpui::ElementId::Name(format!("switch to {key}").into()), "Switch", &theme)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.look_at_computer(wanted.clone(), window, cx);
                    }))
                    .into_any_element(),
            };
            let remove = id.map(|id| {
                let confirming = self.removing_phone.as_ref() == Some(&id);
                let label = if confirming { "Click again to remove" } else { "Remove" };
                ui::button(gpui::ElementId::Name(format!("remove {id}").into()), label, &theme)
                    .text_color(theme.removed)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.removing_phone.replace(id.clone()).as_ref() == Some(&id) {
                            this.removing_phone = None;
                            this.remove_computer(&id, window, cx);
                        }
                        cx.notify();
                    }))
            });
            let control = div().flex_none().flex().items_center().gap_2().child(choose).children(remove);
            crate::settings::row(
                ui::icon("laptop", &theme),
                name,
                detail,
                control.into_any_element(),
                is_current,
                theme,
            )
        });
        let rows: Vec<_> = rows.collect();
        let page = ui::page("Devices", &theme)
            .child(div().mt(px(-8.)).mb(px(18.)).text_color(theme.muted).child(tr("Work on your other computers from this one, and on this one from your phone. They talk to each other directly where they can, and always encrypted.")))
            .child(ui::card(rows.into_iter().chain([self.render_adding(theme, cx)]).collect::<Vec<_>>(), &theme));
        let phones = match self.is_here() {
            true => self.render_paired(theme, cx),
            false => div()
                .text_color(theme.muted)
                .child(tr(format!("That is decided on {}, in its own settings.", self.computer_name(cx)))),
        };
        page.child(ui::section(
            if self.is_here() { "What can connect to this computer" } else { "What can connect to it" },
            &theme,
        ))
        .child(phones)
        .children(self.render_connected(theme, cx))
        .when(self.is_here(), |d| d.child(self.render_guests(theme, cx)))
    }

    fn render_adding(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(adding) = &self.adding else {
            return ui::setting(
                "Connect another computer",
                Some("One with Tive on it, wherever it is".into()),
                ui::primary("add-computer", "Connect…", &theme)
                    .on_click(cx.listener(|this, _, window, cx| this.start_adding(window, cx))),
                &theme,
            )
            .into_any_element();
        };
        let said = match &adding.found {
            Some((_, how)) => how.clone(),
            None if adding.input.read(cx).text().trim().is_empty() => {
                "By ssh, with your own keys: user@host. Or open Settings, Devices, Show code there, and copy the link, which works once, for five minutes.".into()
            }
            None => "That is neither an address for ssh nor a link of Tive.".into(),
        };
        let ready = adding.found.is_some();
        let near = adding.near.iter().map(|near| {
            let address = near.address.clone();
            ui::button(gpui::ElementId::Name(format!("near {address}").into()), near.name.clone(), &theme)
                .hint(format!("{address}, from {}", near.from))
                .on_click(cx.listener(move |this, _, _, cx| {
                    // A name alone could be one that is only begun, so it is said whole.
                    let text = format!("ssh {address}");
                    if let Some(adding) = &this.adding {
                        adding.input.update(cx, |input, cx| input.set_text(&text, cx));
                    }
                }))
        });
        let near: Vec<_> = near.collect();
        div()
            .px_4()
            .py(px(12.))
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(div().font_weight(gpui::FontWeight::MEDIUM).child(tr("Connect another computer")))
            .child(ui::field(&adding.input, &theme))
            .when(!near.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(6.)).children(near)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().min_w_0().text_size(ui::words(12.)).text_color(theme.muted).child(said))
                    .child(ui::button("cancel-adding", "Cancel", &theme).on_click(cx.listener(|this, _, _, cx| {
                        this.adding = None;
                        cx.notify();
                    })))
                    .child(
                        ui::primary("finish-adding", "Connect", &theme)
                            .when(!ready, |d| d.opacity(0.45))
                            .on_click(cx.listener(|this, _, window, cx| this.finish_adding(window, cx))),
                    ),
            )
            .into_any_element()
    }

    /// Folders of the other computer, whose own dialog nobody could see here.
    pub fn list_folders(&mut self, path: &str, cx: &mut Context<Self>) {
        self.command("list_dir", json!({"path": path}), cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_and_an_address_both_lead_to_a_computer() {
        let (mini, how) = meant("ann@mini.local").unwrap();
        assert_eq!((&*mini.name, how.contains("ssh ann@mini.local")), ("mini", true));
        assert!(meant("ssh mini").is_some() && meant("mini").is_none() && meant("tive://pair?x").is_none());
    }

    #[test]
    fn addresses_of_the_other_computer_lead_to_ports_here() {
        assert_eq!(own_port("http://localhost:3000/a?b"), Some(3000));
        assert_eq!(own_port("http://127.0.0.1"), Some(80));
        assert_eq!(own_port("https://[::1]:8443#x"), Some(8443));
        assert_eq!(own_port("https://example.com:3000"), None);
        assert_eq!(with_port("http://localhost:3000/a?b=http://c", 41000), "http://localhost:41000/a?b=http://c");
        assert_eq!(with_port("http://127.0.0.1?q", 5), "http://localhost:5?q");

        let forwards = Forwards(Rc::new(RefCell::new(HashMap::from([
            (3000, Forward { here: Some(41000), ..Forward::default() }),
            (5173, Forward { here: Some(5173), ..Forward::default() }),
        ]))));
        assert_eq!(forwards.there("http://localhost:41000/a"), "http://localhost:3000/a");
        assert_eq!(forwards.there("http://localhost:5173/a"), "http://localhost:5173/a");
        assert_eq!(forwards.there("https://example.com/"), "https://example.com/");
    }
}
