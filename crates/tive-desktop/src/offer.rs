//! The + beside the tabs of blocks: one list of whatever can be a block here, built in, made by
//! the user or an agent, or still to be got, and what runs without being in sight anywhere.

use std::time::{Duration, Instant};

use gpui::{Context, Div, Stateful, Window, prelude::*};
use serde_json::json;
use tive_core::layout::{Side, Spot};

use crate::blocks::Block;
use crate::palette::{Choice, Item, Kind};
use crate::panel::Tool;
use crate::theme::Theme;
use crate::ui;
use crate::workspace::{Page, Workspace};

/// So long something may take to start before nobody waits for it at that place any more.
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    Shell,
    Page,
    Tool(Tool),
    Chat,
    /// All chats, as a block.
    List,
    Pull,
    /// One view of a kind of the user's own.
    View(String, String),
    /// It is there and goes on, but nowhere in sight.
    Again(String),
    /// Lets one run that was not there before, and opens it.
    Allow(String),
    Fix(String, String),
    /// One of ours that is not there yet.
    Get(String),
    /// One of others, from an address.
    Add(String),
    Make,
}

/// Where the next block goes, and which kind is opened as soon as it is there.
#[derive(Default)]
pub struct Offered {
    beside: Option<(String, Instant)>,
    awaited: Option<(String, Instant)>,
}

impl Workspace {
    /// The + at the end of the tabs of a stack.
    pub fn render_offer(&self, shown: &str, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let anchor = shown.to_owned();
        ui::icon_button("add-block", "plus", theme)
            .tooltip(ui::tip_of(crate::sidebar::tip("plugins", cx)))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.offer_blocks(Some(anchor.clone()), window, cx)))
    }

    /// Lists what can be opened. It comes to the tabs of `beside`, or where such things usually go.
    pub fn offer_blocks(&mut self, beside: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.show_plugins(cx);
        self.offered.beside = beside.map(|beside| (beside, Instant::now()));
        self.show_palette(Kind::Blocks, window, cx);
    }

    pub fn offers(&self, cx: &gpui::App) -> Vec<Item> {
        let replica = &self.transcript.read(cx).replica;
        let layout = &self.blocks.layout;
        let item = |label: String, detail: String, icon: &'static str, offer| Item {
            label,
            detail,
            icon: Some(icon),
            current: false,
            choice: Choice::Offer(offer),
        };
        let own = |label: &str, detail: &str, icon, offer| item(label.into(), detail.into(), icon, offer);
        let mut all = vec![
            own("Terminal", "", "terminal", Offer::Shell),
            own("Web page", "", "globe", Offer::Page),
            own("Files", "Of this project", "folder", Offer::Tool(Tool::Files)),
            own("Changes", "What is not committed, and its pull request", "changes", Offer::Tool(Tool::Changes)),
        ];
        if !layout.tab().has(&Block::Chat(self.active).id()) {
            all.push(own("The chat", "", "chat", Offer::Chat));
        }
        if !self.has_pull_block() {
            all.push(own("Pull request", "Of this branch, with its checks and what others say", "branch", Offer::Pull));
        }
        if !self.has_list_block() {
            all.push(own("List of chats", "", "sidebar", Offer::List));
        }

        let project = self.project(cx);
        let is_here = |of: Option<&str>| of.is_none_or(|of| of == project);
        let kinds: Vec<_> = replica.plugins.iter().filter(|one| is_here(one.project.as_deref())).collect();
        for kind in kinds.iter().filter(|kind| kind.state == "on") {
            for view in kind.views.iter().filter(|view| !view.hidden) {
                let icon = ui::known_icon(if view.icon.is_empty() { &kind.icon } else { &view.icon });
                let title = if view.title.is_empty() { &kind.name } else { &view.title };
                let offer = Offer::View(kind.id.clone(), view.name.clone());
                let about = [&kind.description, kind.terminal.as_ref().unwrap_or(&kind.description)];
                let about = about.into_iter().find(|about| !about.is_empty()).cloned().unwrap_or_default();
                all.push(item(title.clone(), kind.lacks.clone().unwrap_or(about), icon, offer));
            }
        }
        all.push(own("Make your own…", "Say what you want to see, and an agent builds it", "sparkle", Offer::Make));

        // What was closed only in the layout, or started by an agent, goes on unseen.
        let unseen = |id: &String| !layout.has(id);
        let shells = replica.terminals.iter().filter(|shell| shell.folder == project);
        let shells = shells.map(|shell| Block::Shell(shell.id.clone()).id());
        let in_tool = layout.has(&Block::Tool(Tool::Terminal).id());
        let views = replica.views.iter().filter(|view| view.folder == project);
        let views = views.map(|view| Block::View(view.id.clone()).id());
        for id in views.chain(shells.filter(|_| !in_tool)).filter(unseen) {
            let (name, icon) = self.name_of(&id, cx);
            all.push(item(name, "Runs, but is not in sight".into(), icon, Offer::Again(id)));
        }

        for (id, name) in self.pages_unseen() {
            all.push(item(name, "Runs, but is not in sight".into(), "globe", Offer::Again(id)));
        }

        for kind in &kinds {
            let icon = ui::known_icon(&kind.icon);
            match &*kind.state {
                "new" => {
                    let by = if kind.by.is_empty() { String::new() } else { format!(" By {}.", kind.by) };
                    let detail = format!("New. {}{by} {}", kind.asks(), kind.description);
                    all.push(item(format!("Allow {}", kind.name), detail, icon, Offer::Allow(kind.id.clone())));
                }
                "broken" => {
                    let why = kind.problem.clone().unwrap_or_default();
                    let detail = why.lines().next().unwrap_or_default().to_owned();
                    all.push(item(format!("Have {} fixed", kind.name), detail, icon, Offer::Fix(kind.id.clone(), why)));
                }
                _ => {}
            }
        }
        let others = replica.gallery.iter().filter(|one| replica.plugins.iter().all(|known| known.id != one.id));
        all.extend(others.map(|one| {
            let icon = ui::known_icon(&one.icon);
            item(format!("Get {}", one.name), one.description.clone(), icon, Offer::Get(one.id.clone()))
        }));
        all
    }

    /// What was typed at the + is where a block of others lies, as far as one can tell.
    pub fn offer_of(typed: &str) -> Option<Item> {
        let typed = typed.trim();
        let is_place = typed.contains('/') && !typed.contains(char::is_whitespace) && typed.len() > 3;
        is_place.then(|| Item {
            label: format!("Get {typed}"),
            detail: "Made by someone else. You are told what it may do before it runs".into(),
            icon: Some("download"),
            current: false,
            choice: Choice::Offer(Offer::Add(typed.to_owned())),
        })
    }

    pub fn take_offer(&mut self, offer: Offer, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        match offer {
            Offer::Shell => match self.offered_place() {
                Some(beside) => self.new_shell(Some(beside), None, cx),
                None => self.new_shell(None, Some(Side::Right), cx),
            },
            Offer::Page => match self.offered_place() {
                Some(beside) => self.new_page_with(&beside, window, cx),
                None => drop(self.new_page(window, cx)),
            },
            Offer::Tool(tool) => {
                let id = Block::Tool(tool).id();
                let place = self.offered_place().filter(|_| !self.blocks.layout.has(&id));
                match place {
                    Some(beside) => {
                        self.blocks.layout.place(&id, &Spot::With(beside));
                        self.choose_block(&id, window, cx);
                    }
                    None => self.show_tool(tool, window, cx),
                }
            }
            Offer::Chat => {
                self.blocks.layout.place(&Block::Chat(self.active).id(), &Spot::Edge(Side::Left));
                self.tools_shown(window, cx);
                self.keep_layout(cx);
            }
            Offer::List => self.toggle_list_block(window, cx),
            Offer::Pull => self.show_pull_block(window, cx),
            Offer::View(kind, name) => self.open_view_of(&kind, &name, cx),
            Offer::Again(id) => match Block::parse(&id) {
                Some(Block::View(view)) => self.show_view(&view, window, cx),
                Some(Block::Shell(shell)) => self.show_shell(&shell, window, cx),
                Some(Block::Page(page)) => self.show_web_page(&page, window, cx),
                _ => {}
            },
            Offer::Allow(kind) => self.ask_to_allow(&kind, window, cx),
            Offer::Get(kind) => {
                self.offered.awaited = Some((kind.clone(), Instant::now()));
                self.request(json!({"type": "plugin_get", "plugin": kind}), cx);
            }
            Offer::Fix(kind, why) => self.compose(&format!("Fix the Tive block “{kind}”: {why}"), window, cx),
            Offer::Add(from) => {
                self.show_toast("Getting it…".into(), cx);
                self.request(json!({"type": "plugin_add", "from": from}), cx);
            }
            Offer::Make => self.compose("Make a Tive block (see `tive block guide`) that shows ", window, cx),
        }
        cx.notify();
    }

    /// All of what it may do, which a line in a list may cut off.
    pub fn ask_to_allow(&mut self, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let plugins = &self.transcript.read(cx).replica.plugins;
        let Some(plugin) = plugins.iter().find(|one| one.id == kind) else { return };
        let (yes, question) = (plugin.allowed(), format!("Let “{}” run?", plugin.name));
        let place = plugin.folder.as_deref().map(crate::palette::short_path).unwrap_or_default();
        let detail = format!("{}\n\nIt is in {place}", plugin.asks());
        let answer = window.prompt(gpui::PromptLevel::Info, &question, Some(&detail), &["Allow", "Cancel"], cx);
        let kind = kind.to_owned();
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                this.update(cx, |this, cx| {
                    this.offered.awaited = Some((kind, Instant::now()));
                    this.request(yes, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Shows a terminal as a block, where it is or where the next one goes, as a view.
    pub fn show_shell(&mut self, shell: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = Block::Shell(shell.to_owned()).id();
        self.page = Page::Chat;
        match self.offered_place().filter(|_| !self.blocks.layout.has(&id)) {
            Some(beside) => {
                self.blocks.layout.place(&id, &Spot::With(beside));
            }
            None => {
                let share = cx.global::<crate::prefs::Prefs>().changes_width / self.blocks.room().w.max(1.);
                self.blocks.show(id.clone(), self.active, share.clamp(0.2, 0.6));
            }
        }
        self.choose_block(&id, window, cx);
        self.tools_shown(window, cx);
    }

    /// Those that were just got or allowed are there now, and are shown.
    pub fn kinds_changed(&mut self, cx: &mut Context<Self>) {
        self.list_again(&Kind::Blocks, cx);
        let Some((awaited, since)) = &self.offered.awaited else { return };
        let is_it = |id: &str| id == awaited || id.split('@').next() == Some(awaited);
        let plugins = &self.transcript.read(cx).replica.plugins;
        let ready = plugins.iter().find(|one| is_it(&one.id) && one.state == "on");
        let first =
            ready.and_then(|one| Some((one.id.clone(), one.views.iter().find(|view| !view.hidden)?.name.clone())));
        let is_over = since.elapsed() > PATIENCE;
        if let Some((kind, view)) = first.clone().filter(|_| !is_over) {
            self.open_view_of(&kind, &view, cx);
        }
        if first.is_some() || is_over {
            self.offered.awaited = None;
        }
    }

    /// The block whose tabs the next one joins, if someone just pressed + there.
    pub fn offered_place(&mut self) -> Option<String> {
        let (beside, since) = self.offered.beside.take()?;
        (since.elapsed() < PATIENCE && self.blocks.layout.tab().has(&beside)).then_some(beside)
    }
}
