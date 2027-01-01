//! Lists to choose from. What belongs to the message being written (models,
//! thinking, folders, things to add) opens right above the composer, next to
//! what was clicked; commands open over the window. Also asks for a line of text.

use std::cell::RefCell;

use gpui::{
    AnimationExt as _, Context, Entity, Focusable as _, FontWeight, ScrollStrategy, Subscription,
    UniformListScrollHandle, Window, div, prelude::*, px, uniform_list,
};
use serde_json::{Value, json};
use tive_core::layout::{Side, Spot};
use tive_core::replica::{Issue, Model};

use crate::glass::{Glass, Material as _, more_below};
use crate::input::{InputEvent, TextInput};
use crate::keys::{self, SHORTCUTS};
use crate::lang::tr;
use crate::mac::Control;
use crate::motion::{self, Glide, SHIFT};
use crate::prefs::{Choices, Prefs};
use crate::theme::Theme;
use crate::ui::{self, Hinted as _};
use crate::workspace::{Page, Workspace};

/// The height of a row, which grows with its words.
fn row_height() -> f32 {
    f32::from(ui::row(30.))
}
const FIELD: f32 = 42.;
/// The row of agents above their models.
const TABS: f32 = 44.;
/// Rows shown before a list scrolls; the half says that there are more.
const MOST_ROWS: f32 = 9.5;
/// How far the models of the next agent come in from its side.
const AWAY: f32 = 28.;
/// How the agent works, one line for each way, below its models.
const WAY: f32 = 32.;

#[derive(Clone)]
pub enum Choice {
    Model(Model),
    Thinking(String),
    Access(&'static str),
    /// Of the agent of the chat; none is the usual one.
    Account(Option<String>),
    /// Look for agents, and ask them what they offer, again.
    Refresh,
    Folder(String),
    BrowseFolders,
    /// Goes on from there.
    Into(String),
    /// None is the one this runs on.
    Computer(Option<String>),
    AddComputer,
    /// A terminal of another computer, by its name, as a block here.
    ShellOn(String),
    Command(&'static str),
    /// Something the agent offers as `/name`.
    Skill(String),
    /// One that was saved, and what is typed, to be saved.
    Prompt(String),
    SavePrompt(String),
    /// To be one of those that do the same.
    Compare(String),
    StartCompare,
    /// None is the usual one.
    Look(Option<String>),
    ImportLook,
    /// None is the usual one.
    Font(Option<String>),
    Path(String),
    /// A file and what is to show it, now or from now on.
    OpenWith(String, String, bool),
    /// For the page in this tab.
    Screen(usize, Option<crate::browser::Screen>),
    Chat(String),
    /// One on another computer; none is the one this runs on.
    ChatThere(Option<String>, String),
    /// One in the layout, in whichever tab.
    Block(String),
    Tab(usize),
    /// A block that runs and is nowhere yet, by what a layout calls it.
    Unseen(String),
    /// One with nothing to see: its id and title.
    Quiet(String, String),
    File(String),
    SavedTab(String),
    /// A view of a plugin.
    View(String, String),
    /// A command of a plugin.
    Method(String, String),
    /// A block to open, to get or to have made.
    Offer(crate::offer::Offer),
}

#[derive(Clone)]
pub struct Item {
    pub label: String,
    pub detail: String,
    /// Icon in front.
    pub icon: Option<&'static str>,
    pub current: bool,
    pub choice: Choice,
}

#[derive(Clone, PartialEq)]
pub enum Kind {
    Commands,
    /// Chats, blocks, tabs, files and commands.
    Anywhere,
    /// Whatever can go into a message.
    Add,
    /// Whatever can be a block.
    Blocks,
    Models,
    /// A model for the schedule being edited.
    ScheduleModel,
    Thinking,
    Access,
    Accounts,
    Folders,
    /// Folders of another computer, one after the other.
    Browse,
    Computers,
    /// Of the project, on GitHub.
    Issues,
    /// Agents to give the same task to.
    Compare,
    /// Colors of terminals, for the dark or the light.
    Looks(bool),
    /// Of terminals.
    Fonts,
    /// Tabs that were saved, to open one.
    SavedTabs,
    /// A name for the tab that is to be saved.
    SaveTab,
    /// Text for a chat's new name.
    Rename(String),
    /// The same for the tab of a terminal.
    RenameTerminal(String),
    /// And for one of the project.
    RenameTab(usize),
    /// The program of new terminals, and what is set for what runs in them.
    TerminalShell,
    TerminalEnv,
    /// Words of the user that dictation has to spell right.
    SpokenWords,
    /// A command that may start again after a restart of the computer.
    ReturnsAdd,
    /// The size of a page, by its tab.
    Screens(usize),
    /// A file, and what can show it: ids and names.
    OpenWith(String, Vec<(String, String)>),
    /// A path to put where one types.
    Paths,
}

pub struct Palette {
    pub kind: Kind,
    /// The agent whose models are listed.
    agent: String,
    input: Entity<TextInput>,
    items: Vec<Item>,
    /// Indices into `items` that match the query.
    shown: Vec<usize>,
    selected: usize,
    scroll: UniformListScrollHandle,
    turn: Turn,
    _events: Subscription,
}

/// From the models of one agent to those of the next, as between tools.
#[derive(Default)]
struct Turn {
    slide: ui::Slide,
    /// How far the list has come in, and from which side.
    done: RefCell<Glide>,
    side: f32,
    height: RefCell<Glide>,
}

/// Matches every word anywhere. Best is what the label begins with, then where
/// words begin, then the middle of words; the label counts more than the detail.
pub fn search<'a>(query: &str, items: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let words: Vec<_> = query.split_whitespace().collect();
    let begins = |text: &str, word: &str| {
        text.match_indices(word).any(|(ix, _)| !text[..ix].ends_with(|c: char| c.is_alphanumeric()))
    };
    let mut found: Vec<_> = items
        .enumerate()
        .filter_map(|(ix, (label, detail))| {
            let (label, detail) = (label.to_lowercase(), detail.to_lowercase());
            let rank = match () {
                () if label.starts_with(&query) => 0,
                () if words.iter().all(|w| begins(&label, w)) => 1,
                () if words.iter().all(|w| begins(&label, w) || begins(&detail, w)) => 2,
                () if words.iter().all(|w| label.contains(w)) => 3,
                () if words.iter().all(|w| label.contains(w) || detail.contains(w)) => 4,
                () => return None,
            };
            Some((rank, ix))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, ix)| ix).collect()
}

/// What to choose from in a folder: itself, the one it is in, and those in it.
fn folders_of(listing: &Value) -> Vec<Item> {
    let text = |key: &str| listing[key].as_str().unwrap_or_default().to_owned();
    let (path, parent) = (text("path"), text("parent"));
    let item =
        |label: String, detail: String, icon, choice| Item { label, detail, icon: Some(icon), current: false, choice };
    let own = item(format!("Use {}", folder_name(&path)), path.clone(), "check", Choice::Folder(path.clone()));
    let up = (parent != path).then(|| item("..".into(), parent.clone(), "folder-open", Choice::Into(parent.clone())));
    let end = if path.contains('\\') { '\\' } else { '/' };
    let inside = listing["entries"].as_array().into_iter().flatten().filter_map(|entry| {
        let name = entry["name"].as_str()?;
        let into = format!("{}{end}{name}", path.trim_end_matches(end));
        Some(item(name.to_owned(), String::new(), "folder", Choice::Into(into)))
    });
    [own].into_iter().chain(up).chain(inside).collect()
}

impl Palette {
    fn lists_models(&self) -> bool {
        matches!(self.kind, Kind::Models | Kind::ScheduleModel)
    }
}

impl Workspace {
    pub fn show_palette(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.as_ref().is_some_and(|p| p.kind == kind) {
            return self.close_palette(window, cx);
        }
        let (placeholder, text) = match &kind {
            Kind::Commands => ("Search commands", String::new()),
            Kind::Anywhere => ("Go to a chat, block, file or command", String::new()),
            Kind::Add => ("Search files, skills and commands", String::new()),
            Kind::Blocks => ("Open a block, or paste where to get one", String::new()),
            Kind::Models | Kind::ScheduleModel => ("Search models", String::new()),
            Kind::Thinking => ("Thinking level", String::new()),
            Kind::Access => ("Access", String::new()),
            Kind::Accounts => ("Choose an account, or name a new one", String::new()),
            Kind::Folders => ("Choose a folder, or type a path", String::new()),
            Kind::Browse => ("Search folders", String::new()),
            Kind::Computers => ("Switch computer", String::new()),
            Kind::Issues => ("Search issues", String::new()),
            Kind::Compare => ("Which agents do it?", String::new()),
            Kind::Fonts => ("Search fonts", String::new()),
            Kind::OpenWith(..) => ("Open with", String::new()),
            Kind::SavedTabs => ("Open a saved layout", String::new()),
            Kind::SaveTab => {
                ("Name this layout, to use it in any project", self.tab_name(self.blocks.layout.active(), cx))
            }
            Kind::Looks(dark) => (if *dark { "Search dark themes" } else { "Search light themes" }, String::new()),
            Kind::Rename(sid) => {
                let sessions = &self.transcript.read(cx).replica.sessions;
                let title = sessions.iter().find(|s| s.sid == *sid).map(|s| s.title().to_owned());
                ("Name this chat", title.unwrap_or_default())
            }
            Kind::RenameTab(at) => {
                let tab = self.blocks.layout.tabs().get(*at);
                ("Name this tab", tab.map(|tab| tab.name.clone()).unwrap_or_default())
            }
            Kind::Paths => ("Insert the path of a file", String::new()),
            Kind::Screens(_) => ("A device, or a size such as 390x844", String::new()),
            Kind::TerminalShell => {
                let usual = &self.transcript.read(cx).replica.usual_terminal;
                ("A program, such as /bin/zsh. Empty for the usual one", usual.program.clone())
            }
            Kind::ReturnsAdd => ("A command, such as npm run dev", String::new()),
            Kind::SpokenWords => {
                let words = self.transcript.read(cx).replica.speech.as_ref().map(|speech| speech.words.join(", "));
                ("Names and terms, with commas between them", words.unwrap_or_default())
            }
            Kind::TerminalEnv => {
                let usual = &self.transcript.read(cx).replica.usual_terminal;
                ("NAME=value, with spaces between several", usual.env_line())
            }
            Kind::RenameTerminal(id) => {
                let shells = &self.transcript.read(cx).replica.terminals;
                let name = shells.iter().find(|shell| shell.id == *id).and_then(|shell| shell.name.clone());
                ("Name this terminal", name.unwrap_or_default())
            }
        };
        if kind == Kind::Access && self.transcript.read(cx).replica.meta.access.is_none() {
            return self.show_toast("Pi never asks, so there is nothing to choose".into(), cx);
        }
        if kind == Kind::Accounts {
            let replica = &self.transcript.read(cx).replica;
            if !replica.with_accounts.contains(&replica.meta.agent) {
                return self.show_toast("Only Claude Code and Codex can have several accounts here".into(), cx);
            }
        }
        let input = cx.new(|cx| TextInput::new(placeholder, &text, cx).keeping_tab());
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Changed => this.filter_palette(cx),
            InputEvent::Up => this.move_palette(-1, cx),
            InputEvent::Down => this.move_palette(1, cx),
            InputEvent::Submit => this.accept_palette(window, cx),
            InputEvent::Cancel => {
                this.offered = Default::default();
                this.close_palette(window, cx);
            }
            InputEvent::Tab => this.next_agent(cx),
        });
        if let Some(composer) = &self.composer {
            composer.blur();
        }
        window.focus(&input.focus_handle(cx), cx);
        let agent = self.transcript.read(cx).replica.current_agent().map_or("pi", |agent| &agent.id).to_owned();
        let items = self.palette_items(&kind, &agent, cx);
        let selected = items.iter().position(|i| i.current).unwrap_or(0);
        self.palette = Some(Palette {
            kind,
            agent,
            input,
            shown: (0..items.len()).collect(),
            items,
            selected,
            scroll: UniformListScrollHandle::new(),
            turn: Turn::default(),
            _events: events,
        });
        cx.notify();
    }

    /// The file that is chosen in the list, for a quick look.
    pub fn path_at_cursor(&self) -> Option<String> {
        let palette = self.palette.as_ref()?;
        match &palette.items.get(*palette.shown.get(palette.selected)?)?.choice {
            Choice::File(path) | Choice::Path(path) => Some(path.clone()),
            _ => None,
        }
    }

    pub fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.palette.as_ref().map(|palette| &palette.kind), Some(Kind::RenameTerminal(_))) {
            self.return_to_terminal();
        }
        self.palette_gone = self.palette.take().map(|palette| (palette, std::time::Instant::now()));
        if self.palette_gone.is_some() {
            self.focus_main(window, cx);
        }
        cx.notify();
    }

    /// Lists the models of another agent.
    fn show_agent(&mut self, agent: &str, cx: &mut Context<Self>) {
        let Some(kind) = self.palette.as_ref().map(|palette| palette.kind.clone()) else { return };
        let items = self.palette_items(&kind, agent, cx);
        let agents = &self.transcript.read(cx).replica.agents;
        let place = |id: &str| agents.iter().position(|agent| agent.id == id);
        if let Some(palette) = &mut self.palette {
            if palette.agent != agent {
                palette.turn.side = if place(&palette.agent) > place(agent) { -1. } else { 1. };
                palette.turn.done.replace(Glide::from(0.));
            }
            palette.agent = agent.to_owned();
            palette.items = items;
        }
        self.filter_palette(cx);
        if let Some(palette) = &mut self.palette {
            let current = palette.shown.iter().position(|ix| palette.items[*ix].current);
            palette.selected = current.unwrap_or(0);
            palette.scroll.scroll_to_item(palette.selected, ScrollStrategy::Nearest);
        }
    }

    /// There is more to choose from than when it was opened.
    pub fn list_again(&mut self, kind: &Kind, cx: &mut Context<Self>) {
        let Some(agent) = self.palette.as_ref().filter(|p| p.kind == *kind).map(|p| p.agent.clone()) else { return };
        let items = self.palette_items(kind, &agent, cx);
        if let Some(palette) = &mut self.palette {
            palette.items = items;
        }
        self.filter_palette(cx);
    }

    fn next_agent(&mut self, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.as_ref().filter(|p| p.lists_models()) else { return };
        let agents = &self.transcript.read(cx).replica.agents;
        let at = agents.iter().position(|agent| agent.id == palette.agent).unwrap_or(0);
        if let Some(next) = agents.get((at + 1) % agents.len().max(1)).map(|agent| agent.id.clone()) {
            self.show_agent(&next, cx);
        }
    }

    fn palette_items(&self, kind: &Kind, agent: &str, cx: &Context<Self>) -> Vec<Item> {
        let replica = &self.transcript.read(cx).replica;
        let prefs = cx.global::<Prefs>();
        match kind {
            Kind::Anywhere => {
                let item = |label: String, detail: String, icon: &'static str, choice| Item {
                    label,
                    detail,
                    icon: Some(icon),
                    current: false,
                    choice,
                };
                let layout = &self.blocks.layout;
                let several = layout.tabs().len() > 1;
                let mut all = Vec::new();
                for (at, tab) in layout.tabs().iter().enumerate() {
                    let of = if several { self.tab_name(at, cx) } else { "Open here".to_owned() };
                    if several && at != layout.active() {
                        all.push(item(of.clone(), "Tab".into(), "panel", Choice::Tab(at)));
                    }
                    let blocks = tab.blocks().into_iter().map(|id| {
                        let (name, icon) = self.name_of(&id, cx);
                        item(name, of.clone(), icon, Choice::Block(id))
                    });
                    all.extend(blocks);
                }
                // What runs without being anywhere on the page can be put there.
                all.extend(self.unseen(cx).into_iter().map(|card| {
                    let icon = match &*card.kind {
                        "terminal" => "terminal",
                        "page" | "forward" => "globe",
                        "copy" => "copy",
                        _ => "puzzle",
                    };
                    if matches!(&*card.kind, "forward" | "copy") {
                        let how = card.progress.map_or_else(|| "goes on".into(), |part| format!("{part}%"));
                        return item(card.title.clone(), how, icon, Choice::Quiet(card.id, card.title));
                    }
                    let detail =
                        if card.state == "open" { "not shown".into() } else { format!("not shown · {}", card.state) };
                    item(card.title, detail, icon, Choice::Unseen(card.place))
                }));
                let chats = replica.sessions.iter().filter(|row| !row.archived && row.by.is_none());
                let mut chats: Vec<_> = chats.filter(|row| Some(&row.sid) != replica.open.as_ref()).collect();
                // What needs the user is what they look for most.
                chats.sort_by(|a, b| {
                    (b.blocked, b.unread).cmp(&(a.blocked, a.unread)).then(b.mtime.total_cmp(&a.mtime))
                });
                all.extend(chats.into_iter().take(300).map(|row| {
                    let folder = row.project.as_deref().or(row.cwd.as_deref()).unwrap_or_default();
                    let how = match () {
                        () if row.blocked => "needs you",
                        () if row.busy => "working",
                        () if row.unread => "unread",
                        () => "",
                    };
                    let detail = [folder_name(folder), how].into_iter().filter(|part| !part.is_empty());
                    let detail = detail.collect::<Vec<_>>().join(" · ");
                    item(tidy_title(row.title()), detail, "chat", Choice::Chat(row.sid.clone()))
                }));
                if let Some(everywhere) = cx.try_global::<crate::everywhere::Everywhere>() {
                    let computers = cx.global::<crate::computers::Computers>();
                    let there = everywhere.others(&self.computer).filter(|(_, row)| {
                        !row.archived && row.by.is_none() && (row.name.is_some() || row.preview.is_some())
                    });
                    all.extend(there.take(600).map(|(computer, row)| {
                        let at = computers.find(computer.as_deref()).map(|computer| computer.name.clone());
                        let folder = row.project.as_deref().or(row.cwd.as_deref()).unwrap_or_default();
                        let how = if row.blocked { "needs you" } else { "" };
                        let at = at.unwrap_or_else(crate::computers::own_name);
                        let detail = [&at, folder_name(folder), how].into_iter().filter(|part| !part.is_empty());
                        let detail = detail.collect::<Vec<_>>().join(" · ");
                        let choice = Choice::ChatThere(computer.clone(), row.sid.clone());
                        item(tidy_title(row.title()), detail, "laptop", choice)
                    }));
                }
                let computers = cx.global::<crate::computers::Computers>().all().iter();
                let computers = computers.map(|computer| (Some(computer.id.clone()), computer.name.clone()));
                let computers = [(None, crate::computers::own_name())].into_iter().chain(computers);
                all.extend(
                    computers
                        .filter(|(id, _)| *id != self.computer)
                        .map(|(id, name)| item(name, "Switch to this computer".into(), "laptop", Choice::Computer(id))),
                );
                all.extend(self.found_files.iter().map(|path| {
                    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                    item(name.to_owned(), folder.to_owned(), "file", Choice::File(path.clone()))
                }));
                all.extend(self.palette_items(&Kind::Commands, agent, cx));
                all
            }
            Kind::Blocks => self.offers(cx),
            Kind::Commands => {
                let own = SHORTCUTS.iter().filter(|s| s.id != "commands").map(|s| Item {
                    label: crate::lang::tr(s.label).to_string(),
                    detail: s.display(prefs),
                    icon: Some(s.icon()),
                    current: false,
                    choice: Choice::Command(s.id),
                });
                let plugins = replica.plugins.iter().filter(|plugin| plugin.state == "on");
                let offered = plugins.flat_map(|plugin| {
                    let views = plugin.views.iter().filter(|view| !view.hidden).map(|view| {
                        let choice = Choice::View(plugin.id.clone(), view.name.clone());
                        (format!("Open {}", view.title), &view.icon, choice)
                    });
                    let commands = plugin.commands.iter().map(|command| {
                        let choice = Choice::Method(plugin.id.clone(), command.method.clone());
                        (command.title.clone(), &command.icon, choice)
                    });
                    views.chain(commands).map(|(label, icon, choice)| Item {
                        label,
                        detail: plugin.name.clone(),
                        icon: Some(ui::known_icon(if icon.is_empty() { &plugin.icon } else { icon })),
                        current: false,
                        choice,
                    })
                });
                own.chain(offered).collect()
            }
            Kind::Add => {
                let own =
                    [("attach", "Attach files"), ("folder", "Work in another folder"), ("issues", "Work on an issue")];
                let own = own.into_iter().filter_map(|(id, label)| {
                    let shortcut = keys::find(id)?;
                    Some(Item {
                        label: label.into(),
                        detail: shortcut.display(prefs),
                        icon: Some(shortcut.icon()),
                        current: false,
                        choice: Choice::Command(id),
                    })
                });
                let is_skill =
                    |c: &tive_core::replica::SlashCommand| c.name.starts_with("skill:") || c.source == "skill";
                let commands = replica.current_agent().map(|agent| &agent.commands).into_iter().flatten();
                let offered = commands.filter(|c| own_command(&c.name).is_none());
                let (skills, commands): (Vec<_>, Vec<_>) = offered.partition(|c| is_skill(c));
                let offered = skills.into_iter().chain(commands);
                let offered = offered.map(|c| Item {
                    label: c.name.strip_prefix("skill:").unwrap_or(&c.name).to_owned(),
                    detail: c.description.lines().next().unwrap_or_default().to_owned(),
                    icon: Some(if is_skill(c) { "spark" } else { "terminal" }),
                    current: false,
                    choice: Choice::Skill(c.name.clone()),
                });
                let typed = self.composer.as_ref().map(|composer| composer.text()).unwrap_or_default();
                let save = (!typed.trim().is_empty()).then(|| Item {
                    label: "Save what is typed as a prompt".into(),
                    detail: String::new(),
                    icon: Some("star"),
                    current: false,
                    choice: Choice::SavePrompt(typed),
                });
                let prompts = replica.prompts.iter().map(|one| Item {
                    label: one.name.clone(),
                    detail: one.text.split_whitespace().collect::<Vec<_>>().join(" "),
                    icon: Some("star"),
                    current: false,
                    choice: Choice::Prompt(one.text.clone()),
                });
                own.chain(save).chain(prompts).chain(offered).collect()
            }
            Kind::Models | Kind::ScheduleModel => {
                let chosen = replica.meta.model.as_ref().filter(|_| *kind == Kind::Models);
                let Some(agent) = replica.agent(agent) else { return Vec::new() };
                if agent.problem.is_some() {
                    return vec![Item {
                        label: "Check again".into(),
                        detail: String::new(),
                        icon: Some("clock"),
                        current: false,
                        choice: Choice::Refresh,
                    }];
                }
                let mut models: Vec<_> = agent.models.iter().collect();
                let key = |m: &Model| format!("{}/{}", m.provider, m.model_id);
                models.sort_by_key(|m| {
                    let is_chosen = chosen.is_some_and(|c| c.model_id == m.model_id && c.provider == m.provider);
                    let recent = prefs.recent_models.iter().position(|r| *r == key(m));
                    (!is_chosen, recent.unwrap_or(usize::MAX))
                });
                let is_chosen =
                    |m: &Model| chosen.is_some_and(|c| c.model_id == m.model_id && c.provider == m.provider);
                let label = |m: &Model| m.label.rsplit_once(": ").map_or(&*m.label, |(_, model)| model).to_owned();
                let labels: Vec<_> = models.iter().map(|m| (m.provider.clone(), label(m))).collect();
                models
                    .into_iter()
                    // "X (latest)" is X, when that is there too.
                    .filter(|m| {
                        let label = label(m);
                        let twin = label.strip_suffix(" (latest)").map(|x| (m.provider.clone(), x.to_owned()));
                        is_chosen(m) || !twin.is_some_and(|twin| labels.contains(&twin))
                    })
                    .map(|m| Item {
                        label: label(m),
                        detail: if m.provider == m.agent { String::new() } else { m.provider.clone() },
                        icon: None,
                        current: is_chosen(m),
                        choice: Choice::Model(m.clone()),
                    })
                    .collect()
            }
            // Until the agent has said which its model has, those of its default
            // model have to do; it settles for the nearest one.
            Kind::Thinking => ["off", "minimal", "low", "medium", "high", "xhigh", "max"]
                .map(str::to_owned)
                .iter()
                .filter(|level| {
                    if let Some(levels) = &replica.meta.thinking_levels {
                        return levels.contains(level);
                    }
                    let agent = replica.current_agent();
                    let is_pi = agent.is_none_or(|agent| agent.id == "pi");
                    let usual = is_pi && ["off", "low", "medium", "high"].contains(&level.as_str());
                    usual
                        || agent.is_some_and(|agent| agent.thinking_levels.contains(level))
                        || replica.meta.thinking_level.as_ref() == Some(level)
                })
                .map(|level| Item {
                    label: capitalized(level),
                    detail: String::new(),
                    icon: None,
                    current: replica.meta.thinking_level.as_ref() == Some(level),
                    choice: Choice::Thinking(level.clone()),
                })
                .collect(),
            Kind::Access => ACCESS
                .iter()
                .map(|(id, label, detail)| Item {
                    label: (*label).into(),
                    detail: (*detail).into(),
                    icon: None,
                    current: replica.meta.access.as_deref() == Some(id),
                    choice: Choice::Access(id),
                })
                .collect(),
            Kind::Accounts => {
                let agent = &replica.meta.agent;
                let now = chrono::Utc::now().timestamp_millis();
                let item = |label: &str, id: Option<&str>| Item {
                    label: label.to_owned(),
                    detail: replica.plan_of(agent, id).and_then(|plan| plan.left(now)).unwrap_or_default(),
                    icon: Some("user"),
                    current: replica.meta.account.as_deref() == id,
                    choice: Choice::Account(id.map(str::to_owned)),
                };
                let more = replica.accounts.iter().filter(|one| one.agent == *agent);
                std::iter::once(item("Usual account", None))
                    .chain(more.map(|one| item(&one.name, Some(&one.id))))
                    .collect()
            }
            Kind::Folders => {
                let mut folders = vec![replica.default_cwd.clone()];
                folders.extend(replica.sessions.iter().filter_map(|s| s.cwd.clone()));
                let mut seen = std::collections::HashSet::new();
                // Hidden folders are where tools keep one-off chats.
                folders.retain(|f| !f.is_empty() && !f.contains("/.") && seen.insert(f.clone()));
                let browse = Item {
                    label: "Browse…".into(),
                    detail: String::new(),
                    icon: Some("folder-open"),
                    current: false,
                    choice: Choice::BrowseFolders,
                };
                let folders = folders.into_iter().map(|path| Item {
                    label: folder_name(&path).to_owned(),
                    detail: short_path(&path),
                    icon: Some("folder"),
                    current: replica.meta.cwd.as_ref() == Some(&path),
                    choice: Choice::Folder(path),
                });
                let none = Item {
                    label: "No project".into(),
                    detail: "An empty folder of its own".into(),
                    icon: Some("spark"),
                    current: false,
                    choice: Choice::Folder(tive_core::replica::NO_PROJECT.into()),
                };
                [browse, none].into_iter().chain(folders).collect()
            }
            Kind::Browse => self.browsing.as_ref().map(folders_of).unwrap_or_default(),
            Kind::Computers => {
                let own = (None, crate::computers::own_name(), "This computer".to_owned());
                let others = cx.global::<crate::computers::Computers>().all().iter();
                let others = others.map(|computer| {
                    let way = if computer.ssh().is_some() { computer.way() } else { String::new() };
                    (Some(computer.id.clone()), computer.name.clone(), way)
                });
                let known = std::iter::once(own).chain(others).map(|(id, label, detail)| Item {
                    label,
                    detail,
                    icon: Some("laptop"),
                    current: self.computer == id,
                    choice: Choice::Computer(id),
                });
                // Beside what is here, in a block of its own.
                let shells = cx.global::<crate::computers::Computers>().all().iter().filter(|_| self.is_here());
                let shells = shells.map(|computer| Item {
                    label: format!("Terminal on {}", computer.name),
                    detail: "Beside this, in a block of its own".into(),
                    icon: Some("terminal"),
                    current: false,
                    choice: Choice::ShellOn(computer.name.clone()),
                });
                let add = Item {
                    label: "Connect another computer…".into(),
                    detail: String::new(),
                    icon: Some("plus"),
                    current: false,
                    choice: Choice::AddComputer,
                };
                known.chain(shells).chain([add]).collect()
            }
            Kind::SavedTabs => {
                let all = replica.saved_tabs.iter().map(|tab| Item {
                    label: tab.name.clone(),
                    detail: if tab.runs.is_empty() { String::new() } else { format!("runs {}", tab.runs.join(", ")) },
                    icon: Some("panel"),
                    current: false,
                    choice: Choice::SavedTab(tab.name.clone()),
                });
                all.collect()
            }
            Kind::OpenWith(path, ways) => self.ways_to_open(path, ways, cx),
            Kind::Paths => {
                let recent = self.recent_paths(cx);
                let found = self.found_files.iter().filter(|path| !recent.contains(path));
                let item = |path: &String, detail: &str| {
                    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
                    let detail = [folder, detail].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>();
                    Item {
                        label: name.to_owned(),
                        detail: detail.join(" · "),
                        icon: Some("file"),
                        current: false,
                        choice: Choice::Path(path.clone()),
                    }
                };
                recent.iter().map(|path| item(path, "used before")).chain(found.map(|path| item(path, ""))).collect()
            }
            Kind::Screens(id) => {
                let used = self.screen_of(*id);
                let item = |label: String, detail: String, icon, current, choice| Item {
                    label,
                    detail,
                    icon: Some(icon),
                    current,
                    choice,
                };
                let sides = |screen: crate::browser::Screen| format!("{} × {}", screen.width, screen.height);
                let all =
                    item("All of its room".into(), String::new(), "laptop", used.is_none(), Choice::Screen(*id, None));
                let mut all = vec![all];
                if let Some(used) = used {
                    let turned = used.turned();
                    all.push(item("Turned".into(), sides(turned), "rotate", false, Choice::Screen(*id, Some(turned))));
                }
                all.extend(crate::browser::SCREENS.into_iter().map(|screen| {
                    let icon = if screen.phone { "phone" } else { "laptop" };
                    item(
                        screen.name.into(),
                        sides(screen),
                        icon,
                        used == Some(screen),
                        Choice::Screen(*id, Some(screen)),
                    )
                }));
                all
            }
            Kind::SaveTab | Kind::TerminalShell | Kind::TerminalEnv | Kind::SpokenWords | Kind::ReturnsAdd => {
                Vec::new()
            }
            Kind::Fonts => {
                let system = cx.text_system();
                // All letters are as wide as each other, or it is none for a terminal.
                let is_even = |name: &String| {
                    let font = system.resolve_font(&gpui::font(gpui::SharedString::from(name.clone())));
                    let wide =
                        |letter| system.advance(font, px(20.), letter).map(|advance| f32::from(advance.width)).ok();
                    wide('i').zip(wide('m')).is_some_and(|(i, m)| i > 0. && (i - m).abs() < 0.05)
                };
                let words = [
                    "mono", "code", "courier", "menlo", "monaco", "consol", "hack", "iosevka", "term", "nerd", "fixed",
                    "pt m",
                ];
                let names = system.all_font_names().into_iter().filter(|name| {
                    let small = name.to_lowercase();
                    !name.starts_with('.') && words.iter().any(|word| small.contains(word)) && is_even(name)
                });
                let item = |label: String, current, choice| Item {
                    label,
                    detail: String::new(),
                    icon: Some("file-font"),
                    current,
                    choice,
                };
                let usual = item("The usual one".into(), prefs.terminal_font.is_empty(), Choice::Font(None));
                let names = names.map(|name| item(name.clone(), prefs.terminal_font == name, Choice::Font(Some(name))));
                let mut all = vec![usual];
                all.extend(names);
                all.dedup_by(|a, b| a.label == b.label);
                all
            }
            Kind::Looks(dark) => {
                let used = if *dark { &replica.look_dark } else { &replica.look_light };
                let item = |label: &str, detail: &str, icon, current, choice| Item {
                    label: label.to_owned(),
                    detail: detail.to_owned(),
                    icon,
                    current,
                    choice,
                };
                let own = [
                    item("Tive", "The usual one", Some("terminal"), used.is_none(), Choice::Look(None)),
                    item(
                        "Bring one…",
                        "A file of Ghostty, iTerm or VS Code",
                        Some("folder-open"),
                        false,
                        Choice::ImportLook,
                    ),
                ];
                let all = replica.looks.iter().flatten().filter(|look| look.is_dark() == *dark);
                let all = all.map(|look| {
                    let current = used.as_ref().is_some_and(|used| used.name == look.name);
                    item(&look.name, "", Some("circle"), current, Choice::Look(Some(look.name.clone())))
                });
                own.into_iter().chain(all).collect()
            }
            Kind::Compare => {
                let chosen = &self.comparing;
                let start = (chosen.len() > 1).then(|| Item {
                    label: format!("Start {} agents", chosen.len()),
                    detail: "Each in a copy of the project; you keep the best".into(),
                    icon: Some("send"),
                    current: false,
                    choice: Choice::StartCompare,
                });
                let agents = replica.agents.iter().filter(|agent| agent.problem.is_none()).map(|agent| Item {
                    label: agent.name.clone(),
                    detail: String::new(),
                    icon: Some(ui::known_icon(&format!("agent-{}", agent.id))),
                    current: chosen.contains(&agent.id),
                    choice: Choice::Compare(agent.id.clone()),
                });
                start.into_iter().chain(agents).collect()
            }
            Kind::Issues => {
                let issues = self.issues.iter().flat_map(|(issues, _)| issues);
                issues
                    .map(|one| Item {
                        label: format!("#{}  {}", one.number, one.title),
                        detail: if one.labels.is_empty() { one.by.clone() } else { one.labels.join(", ") },
                        icon: None,
                        current: false,
                        choice: Choice::Prompt(one.task.clone()),
                    })
                    .collect()
            }
            Kind::Rename(_) | Kind::RenameTerminal(_) | Kind::RenameTab(_) => Vec::new(),
        }
    }

    /// Tabs to use again are kept by the bridge, which knows what their terminals run.
    pub fn about_saved(&mut self, kind: &str, name: &str, cx: &mut Context<Self>) {
        let folder = self.transcript.read(cx).replica.meta.cwd.clone();
        self.request(json!({"type": kind, "name": name, "folder": folder}), cx);
    }

    /// More is known of what one can go to.
    pub fn refill_anywhere(&mut self, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.as_ref().filter(|palette| palette.kind == Kind::Anywhere) else { return };
        let (query, agent) = (palette.input.read(cx).text().to_owned(), palette.agent.clone());
        let items = self.palette_items(&Kind::Anywhere, &agent, cx);
        if let Some(palette) = &mut self.palette {
            palette.items = items;
            palette.shown = search(&query, palette.items.iter().map(|i| (i.label.as_str(), i.detail.as_str())));
            palette.selected = palette.selected.min(palette.shown.len().saturating_sub(1));
        }
        cx.notify();
    }

    /// Files are looked up as one types; the answer comes a moment later.
    pub fn files_for_palette(&mut self, query: &str, files: &[String], cx: &mut Context<Self>) {
        let looks = |palette: &&Palette| matches!(palette.kind, Kind::Anywhere | Kind::Paths);
        let Some(palette) = self.palette.as_ref().filter(looks) else { return };
        if palette.input.read(cx).text().trim() != query {
            return;
        }
        self.found_files = files.iter().filter(|path| !path.ends_with('/')).take(40).cloned().collect();
        let agent = palette.agent.clone();
        let items = self.palette_items(&palette.kind.clone(), &agent, cx);
        if let Some(palette) = &mut self.palette {
            let chosen = palette.selected;
            palette.items = items;
            palette.shown = search(query, palette.items.iter().map(|i| (i.label.as_str(), i.detail.as_str())));
            palette.selected = chosen.min(palette.shown.len().saturating_sub(1));
        }
        cx.notify();
    }

    fn filter_palette(&mut self, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.palette else { return };
        let query = palette.input.read(cx).text().to_owned();
        let least = if palette.kind == Kind::Paths { 0 } else { 1 };
        if matches!(palette.kind, Kind::Anywhere | Kind::Paths) && query.trim().len() > least {
            self.command("files", json!({"query": query.trim()}), cx);
        }
        let Some(palette) = &mut self.palette else { return };
        if palette.kind == Kind::Blocks {
            palette.items.retain(|item| !matches!(item.choice, Choice::Offer(crate::offer::Offer::Add(_))));
            palette.items.extend(Self::offer_of(&query));
        }
        palette.shown = search(&query, palette.items.iter().map(|i| (i.label.as_str(), i.detail.as_str())));
        palette.selected = 0;
        palette.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn move_palette(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(palette) = self.palette.as_mut().filter(|p| !p.shown.is_empty()) else { return };
        palette.selected = (palette.selected as isize + by).rem_euclid(palette.shown.len() as isize) as usize;
        // The keyboard stays in the field, so nothing else would say it.
        let item = &palette.items[palette.shown[palette.selected]];
        crate::mac::announce(&[&*item.label, &*item.detail].join(". "));
        palette.scroll.scroll_to_item(palette.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn accept_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(palette) = &self.palette else { return };
        let typed = palette.input.read(cx).text().trim().to_owned();
        if let Kind::Rename(sid) = &palette.kind {
            if !typed.is_empty() {
                let rename = json!({"type": "set_session_name", "sid": sid, "name": typed});
                self.request(rename, cx);
            }
            return self.close_palette(window, cx);
        }
        if palette.kind == Kind::Accounts && palette.shown.is_empty() {
            if !typed.is_empty() {
                let agent = self.transcript.read(cx).replica.meta.agent.clone();
                self.command("account_add", json!({"agent": agent, "name": typed}), cx);
                self.show_tool(crate::panel::Tool::Terminal, window, cx);
                self.show_toast(format!("Sign in as {typed} in the terminal"), cx);
            }
            return self.close_palette(window, cx);
        }
        if palette.kind == Kind::SpokenWords {
            self.request(json!({"type": "speech_set", "words": typed}), cx);
            return self.close_palette(window, cx);
        }
        if palette.kind == Kind::SaveTab {
            if !typed.is_empty() {
                self.about_saved("tab_save", &typed, cx);
                self.show_toast(format!("Saved. “Open a saved layout” brings {typed} into any project"), cx);
            }
            return self.close_palette(window, cx);
        }
        if let Kind::RenameTab(at) = palette.kind {
            self.rename_tab(at, &typed, cx);
            return self.close_palette(window, cx);
        }
        // Sides that someone typed.
        if let Kind::Screens(id) = palette.kind
            && let Some((width, height)) = typed.split_once(['x', '×', ' '])
            && let Some((width, height)) = width.trim().parse().ok().zip(height.trim().parse().ok())
        {
            let screen = crate::browser::Screen::of_own(width, height, width < 900.);
            self.set_screen(id, Some(screen), cx);
            return self.close_palette(window, cx);
        }
        if palette.kind == Kind::ReturnsAdd {
            let line = palette.input.read(cx).text().trim().to_owned();
            let returns = self.transcript.read(cx).replica.returns.clone().unwrap_or_default();
            let programs: Vec<_> = returns.programs.into_iter().chain([line]).filter(|line| !line.is_empty()).collect();
            self.request(json!({"type": "returns_set", "programs": programs}), cx);
            return self.close_palette(window, cx);
        }
        if let Some(key) = match palette.kind {
            Kind::TerminalShell => Some("program"),
            Kind::TerminalEnv => Some("env"),
            _ => None,
        } {
            self.request(json!({"type": "settings_set", "terminals": {key: typed}}), cx);
            return self.close_palette(window, cx);
        }
        if let Kind::RenameTerminal(id) = &palette.kind {
            let id = id.clone();
            self.rename_block(&id, &typed, cx);
            return self.close_palette(window, cx);
        }
        let kind = palette.kind.clone();
        let chosen = palette.shown.get(palette.selected).map(|ix| palette.items[*ix].choice.clone());
        // A typed path wins over a folder that merely resembles it.
        let path = (kind == Kind::Folders && typed.starts_with(['/', '~'])).then(|| {
            let home = std::env::home_dir().unwrap_or_default();
            Choice::Folder(typed.replacen('~', &home.to_string_lossy(), 1))
        });
        if let Some(choice) = path.or(chosen) {
            // It goes on in the same list.
            if let Choice::Into(path) = &choice {
                return self.list_folders(path, cx);
            }
            if let Choice::Compare(agent) = choice {
                return self.toggle_compared(agent, cx);
            }
            self.close_palette(window, cx);
            self.choose(kind, choice, window, cx);
        }
    }

    fn choose(&mut self, kind: Kind, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        match choice {
            Choice::SavePrompt(text) => {
                self.request(json!({"type": "prompt_save", "prompt": {"text": text}}), cx);
                self.show_toast("Saved. It is under + from now on.".into(), cx);
            }
            Choice::Prompt(text) => {
                if let Some(composer) = &self.composer {
                    let typed = composer.text();
                    let typed = typed.trim_end();
                    composer.set_text(&if typed.is_empty() { text } else { format!("{typed}\n\n{text}") });
                }
            }
            Choice::Skill(name) => {
                if let Some(composer) = &self.composer {
                    composer.set_text(&format!("/{name} {}", composer.text().trim_start()));
                }
            }
            Choice::Command(id) => {
                if let Some(shortcut) = keys::find(id) {
                    window.dispatch_action((shortcut.action)(), cx);
                }
            }
            Choice::View(plugin, name) => self.open_view_of(&plugin, &name, cx),
            Choice::Method(plugin, method) => self.call_plugin(&plugin, &method, cx),
            Choice::Offer(offer) => self.take_offer(offer, window, cx),
            Choice::Account(account) => {
                self.command("account_use", json!({"account": account}), cx);
                self.show_toast("This chat goes on with it, and so do new ones of this project".into(), cx);
            }
            Choice::Model(model) if kind == Kind::ScheduleModel => self.set_schedule_model(model, cx),
            Choice::Model(model) => {
                Prefs::change(cx, |prefs| {
                    prefs.used_model(format!("{}/{}", model.provider, model.model_id));
                    prefs.agent = model.agent.clone();
                    // pi keeps its own default.
                    if model.agent != "pi" {
                        let chosen = (model.provider.clone(), model.model_id.clone(), model.label.clone());
                        prefs.choices.entry(model.agent.clone()).or_default().model = Some(chosen);
                    }
                });
                let transcript = self.transcript.read(cx);
                let same = transcript.replica.current_agent().is_none_or(|agent| agent.id == model.agent);
                if !same && !transcript.is_empty() {
                    let name = transcript.replica.agent(&model.agent).map_or("It", |agent| &agent.name).to_owned();
                    self.show_toast(format!("{name} goes on from here, and knows what was said"), cx);
                }
                let fields = json!({"agent": model.agent, "provider": model.provider, "modelId": model.model_id,
                    "label": model.label});
                self.command("set_model", fields, cx);
            }
            Choice::Thinking(level) => {
                // pi keeps its own default.
                if !matches!(&*self.transcript.read(cx).replica.meta.agent, "" | "pi") {
                    self.remember(cx, |choices| choices.thinking = Some(level.clone()));
                }
                self.command("set_thinking", json!({"level": level}), cx);
            }
            Choice::Access(access) => {
                self.remember(cx, |choices| choices.access = Some(access.to_owned()));
                self.command("set_access", json!({"access": access}), cx);
            }
            Choice::Refresh => {
                self.request(json!({"type": "models", "refresh": true}), cx);
                self.show_toast("Asking your agents again…".into(), cx);
            }
            Choice::Folder(path) if self.set_schedule_folder(&path, cx) => {}
            Choice::Folder(path) => self.set_folder(&path, window, cx),
            Choice::BrowseFolders => self.browse_folders(window, cx),
            Choice::Into(path) => self.list_folders(&path, cx),
            Choice::Compare(_) => {}
            Choice::StartCompare => self.start_compare(cx),
            Choice::Look(name) => {
                let dark = matches!(kind, Kind::Looks(true));
                self.request(json!({"type": "look_use", "name": name, "dark": dark}), cx);
            }
            Choice::ImportLook => self.import_look(window, cx),
            Choice::Chat(sid) if window.modifiers().shift => self.open_beside(Some(&sid), window, cx),
            Choice::Chat(sid) => self.open(&sid, window, cx),
            Choice::ChatThere(computer, sid) if window.modifiers().shift => self.open_there(computer, &sid, window, cx),
            Choice::ChatThere(computer, sid) => {
                self.look_at_computer(computer, window, cx);
                self.want(sid);
            }
            Choice::Block(id) => {
                self.page = Page::Chat;
                self.go_to_block(&id, window, cx);
                self.tools_shown(window, cx);
            }
            Choice::Quiet(id, title) => self.show_toast_end(title, id, cx),
            Choice::Unseen(id) => {
                let from = self.blocks.layout.tab().blocks().first().cloned();
                let spot = from.map_or(Spot::Edge(Side::Left), |from| Spot::Beside(from, Side::Right));
                self.blocks.layout.place(&id, &spot);
                self.go_to_block(&id, window, cx);
                self.tools_shown(window, cx);
            }
            Choice::Tab(at) => self.show_tab(at, window, cx),
            Choice::File(path) => self.open_path(&path, window, cx),
            Choice::SavedTab(name) => self.about_saved("tab_use", &name, cx),
            Choice::Path(path) => self.path_chosen(path, window, cx),
            Choice::OpenWith(path, with, always) => self.opened_with(&path, &with, always, cx),
            Choice::Screen(id, screen) => self.set_screen(id, screen, cx),
            Choice::Font(name) => Prefs::change(cx, |prefs| prefs.terminal_font = name.unwrap_or_default()),
            Choice::Computer(id) => self.look_at_computer(id, window, cx),
            Choice::AddComputer => self.add_computer(window, cx),
            Choice::ShellOn(name) => {
                let name = name.replace('\'', r"'\''");
                self.run_beside(&format!("tive terminal new --attach --on '{name}'"), cx);
            }
        }
    }

    pub fn show_looks(&mut self, dark: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.request(json!({"type": "looks"}), cx);
        self.show_palette(Kind::Looks(dark), window, cx);
    }

    pub fn looks_listed(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.palette.as_ref().map(|p| p.kind.clone()).filter(|kind| matches!(kind, Kind::Looks(_)))
        else {
            return;
        };
        let items = self.palette_items(&kind, "", cx);
        if let Some(palette) = &mut self.palette {
            palette.items = items;
        }
        self.filter_palette(cx);
        if let Some(palette) = &mut self.palette {
            palette.selected = palette.shown.iter().position(|ix| palette.items[*ix].current).unwrap_or(0);
            palette.scroll.scroll_to_item(palette.selected, ScrollStrategy::Center);
        }
    }

    /// From a file of this computer.
    fn import_look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options =
            gpui::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Use".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            this.update(cx, |this, cx| {
                this.request(json!({"type": "look_import", "name": name, "text": text}), cx);
            })
            .ok();
        })
        .detach();
    }

    /// Asks which agents are to do what is typed, each for itself.
    pub fn choose_compared(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.composer.as_ref().map(|composer| composer.text()).unwrap_or_default();
        if typed.trim().is_empty() {
            return self.show_toast("Type first what they are to do".into(), cx);
        }
        self.show_palette(Kind::Compare, window, cx);
    }

    fn toggle_compared(&mut self, agent: String, cx: &mut Context<Self>) {
        let chosen = &mut self.comparing;
        match chosen.iter().position(|one| *one == agent) {
            Some(at) => drop(chosen.remove(at)),
            None => chosen.push(agent.clone()),
        }
        let items = self.palette_items(&Kind::Compare, "", cx);
        if let Some(palette) = &mut self.palette {
            // The next one is looked for anew; the mark stays on this one.
            let is_it = |item: &Item| matches!(&item.choice, Choice::Compare(one) if *one == agent);
            palette.input.update(cx, |input, cx| input.set_text("", cx));
            palette.shown = (0..items.len()).collect();
            palette.selected = items.iter().position(is_it).unwrap_or(0);
            palette.items = items;
        }
        cx.notify();
    }

    fn start_compare(&mut self, cx: &mut Context<Self>) {
        let Some(text) = self.composer.as_ref().map(|composer| composer.text()) else { return };
        let files: Vec<_> = self.attachments.iter().map(crate::workspace::Attachment::wire).collect();
        let agents = self.comparing.clone();
        let mut is_sent = false;
        self.replica(cx, |r| {
            is_sent = r.compare(&text, &files, &agents);
            Vec::new()
        });
        if !is_sent {
            return self.show_toast("Not now: the bridge cannot be reached".into(), cx);
        }
        if let Some(composer) = &self.composer {
            composer.set_text("");
        }
        self.drop_attachments(cx);
        self.all_blocks = true;
        self.flush(cx);
    }

    /// Asks for the issues of the project, and lists them once they are here.
    pub fn show_issues(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.issues = None;
        self.command("issues", json!({}), cx);
        self.show_palette(Kind::Issues, window, cx);
    }

    pub fn issues_listed(&mut self, issues: Vec<Issue>, problem: Option<String>, cx: &mut Context<Self>) {
        self.issues = Some((issues, problem));
        let Some(agent) = self.palette.as_ref().filter(|p| p.kind == Kind::Issues).map(|p| p.agent.clone()) else {
            return;
        };
        let items = self.palette_items(&Kind::Issues, &agent, cx);
        if let Some(palette) = &mut self.palette {
            palette.items = items;
        }
        self.filter_palette(cx);
    }

    /// The folders in a folder of another computer.
    pub fn folders_listed(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        if !frame["path"].is_string() {
            return;
        }
        self.browsing = Some(frame.clone());
        if self.palette.as_ref().is_some_and(|palette| palette.kind == Kind::Browse) {
            self.palette = None;
        }
        self.show_palette(Kind::Browse, window, cx);
    }

    /// Keeps a choice for the next chat with this agent.
    fn remember(&self, cx: &mut Context<Self>, change: impl FnOnce(&mut Choices)) {
        let agent = self.transcript.read(cx).replica.meta.agent.clone();
        if !agent.is_empty() {
            Prefs::change(cx, |prefs| change(prefs.choices.entry(agent).or_default()));
        }
    }

    /// Left edge, width, and whether it sits on the composer.
    fn palette_place(&self, kind: &Kind, viewport: f32) -> (f32, f32, bool) {
        let at = self.composer_at;
        let end = |control| at.left + self.composer.as_ref().map_or(at.width, |c| c.end_of(control)) + 8.;
        match kind {
            _ if self.page != Page::Chat => ((viewport - 460.) / 2., 460., false),
            Kind::Models => ((end(Control::Model) - 400.).max(at.left), 400., true),
            Kind::Access => (end(Control::Access) - 340., 340., true),
            Kind::Thinking => (end(Control::Thinking) - 180., 180., true),
            Kind::Folders => (at.left, 380_f32.min(at.width), true),
            Kind::Add => (at.left, at.width, true),
            _ => ((viewport - 460.) / 2., 460., false),
        }
    }

    /// Agents to choose from, unless there is only one.
    fn render_agents(
        &self,
        palette: &Palette,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<gpui::AnyElement> {
        let agents = &self.transcript.read(cx).replica.agents;
        if agents.len() < 2 {
            return None;
        }
        let tabs = agents.iter().map(|agent| {
            let (id, is_chosen) = (agent.id.clone(), agent.id == palette.agent);
            let color = match () {
                () if is_chosen => theme.text,
                () if agent.problem.is_some() => theme.faint,
                () => theme.muted,
            };
            let name = agent.name.clone();
            let tab = div()
                .id(gpui::ElementId::Name(format!("agent {id}").into()))
                .relative()
                .h(ui::row(28.))
                .px(px(8.))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .rounded(px(8.))
                .cursor_pointer()
                .text_size(ui::words(12.5))
                .child(ui::agent_icon(&id, &theme).size(px(15.)).text_color(color))
                .on_click(cx.listener(move |this, _, _, cx| this.show_agent(&id, cx)));
            match is_chosen {
                true => tab.child(palette.turn.slide.chosen(cx.entity_id())).child(name),
                false => tab.hover(move |s| s.bg(theme.hover)).hint(name),
            }
        });
        Some(
            div()
                .h(px(TABS))
                .px(px(8.))
                .pt(px(4.))
                .flex()
                .items_center()
                .child(
                    div()
                        .relative()
                        .flex()
                        .gap(px(2.))
                        .child(palette.turn.slide.mark(&theme, window, cx))
                        .children(tabs),
                )
                .into_any_element(),
        )
    }

    /// Below the models: how long the agent thinks, and what it may do without asking.
    fn render_ways(&self, palette: &Palette, theme: Theme, cx: &Context<Self>) -> Vec<gpui::AnyElement> {
        // Of this chat, so not beside the models of another agent.
        let replica = &self.transcript.read(cx).replica;
        let own = replica.current_agent().map_or("pi", |agent| &agent.id);
        if palette.kind != Kind::Models || palette.agent != own {
            return Vec::new();
        }
        let ways = [("Thinking", Kind::Thinking), ("Access", Kind::Access)].into_iter();
        let ways = ways.filter(|(_, kind)| *kind != Kind::Access || replica.meta.access.is_some());
        ways.filter_map(|(title, kind)| {
            let items = self.palette_items(&kind, own, cx);
            let chips = items.into_iter().enumerate().map(|(ix, item)| {
                let (choice, kind) = (item.choice, kind.clone());
                div()
                    .id(gpui::ElementId::NamedInteger(title.into(), ix as u64))
                    .h(ui::row(24.))
                    .px(px(8.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(ui::words(12.))
                    .when(item.current, |d| d.glass(Glass::Row, 7., &theme))
                    .when(!item.current, |d| d.text_color(theme.muted).hover(|s| s.bg(theme.hover)))
                    .when(!item.detail.is_empty(), |d| d.hint(item.detail))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose(kind.clone(), choice.clone(), window, cx);
                        cx.notify();
                    }))
                    .child(item.label)
            });
            let chips: Vec<_> = chips.collect();
            let line = div().h(px(WAY)).pl(px(14.)).pr(px(6.)).flex().items_center().gap(px(2.));
            let title = div().w(px(62.)).flex_none().text_size(ui::words(12.)).text_color(theme.faint).child(title);
            (!chips.is_empty()).then(|| line.child(title).children(chips).into_any_element())
        })
        .collect()
    }

    pub fn render_palette(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let palette = self.palette.as_ref()?;
        let count = palette.shown.len();
        let kind = palette.kind.clone();
        let models = matches!(kind, Kind::Models | Kind::ScheduleModel);
        let beside = matches!(kind, Kind::Add);
        let rows = uniform_list(
            "palette",
            count,
            cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                // One that fades still has its rows.
                let gone = || this.palette_gone.as_ref().map(|(palette, _)| palette);
                let Some(palette) = this.palette.as_ref().or_else(gone) else { return Vec::new() };
                let rows: Vec<_> = range
                    .filter_map(|ix| Some((ix, palette.items[*palette.shown.get(ix)?].clone())))
                    .map(|(ix, item)| {
                        // Who offers a model only matters when several do.
                        let twins = || palette.items.iter().filter(|i| i.label == item.label).count() > 1;
                        let detailed = !models || ix == palette.selected || twins();
                        (ix, item, ix == palette.selected, detailed)
                    })
                    .collect();
                rows.into_iter()
                    .map(|(ix, item, selected, detailed)| {
                        let project = match &item.choice {
                            Choice::Folder(path) => Some(this.project_icon(path, 18., &theme, cx)),
                            _ => None,
                        };
                        // Its own colors say more than its name.
                        let swatch = match &item.choice {
                            Choice::Look(Some(name)) => {
                                let looks = &this.transcript.read(cx).replica.looks;
                                looks.iter().flatten().find(|look| look.name == *name).map(|look| {
                                    let dot = |color: u32| div().size(px(8.)).rounded_full().bg(gpui::rgb(color));
                                    div()
                                        .flex_none()
                                        .h(px(20.))
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .gap(px(3.))
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(theme.hairline)
                                        .bg(gpui::rgb(look.background))
                                        .children([1, 2, 3, 4, 5, 6].map(|ix| dot(look.ansi[ix])))
                                })
                            }
                            _ => None,
                        };
                        let icon = item.icon.filter(|_| project.is_none() && swatch.is_none()).map(|name| {
                            let tint = if name == "spark" { theme.accent } else { theme.muted };
                            ui::icon(name, &theme).size(px(14.)).text_color(tint)
                        });
                        let detail = div().min_w_0().truncate().text_size(ui::words(12.5)).text_color(theme.faint);
                        let said = [&*item.label, &*item.detail].join(". ");
                        let detail = detail.when(detailed, |d| d.child(item.detail));
                        let label = div().min_w_0().truncate().child(item.label);
                        div()
                            .w_full()
                            .px(px(5.))
                            .child(
                                div()
                                    .id(ix)
                                    // The keyboard stays in the field, but this is what Return takes.
                                    .role(gpui::Role::ListBoxOption)
                                    .aria_label(said)
                                    .aria_selected(selected)
                                    .when(selected, |d| d.aria_active_descendant())
                                    .h(px(row_height()))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .rounded(px(8.))
                                    .cursor_pointer()
                                    .when(selected, |d| d.glass(Glass::Row, 9., &theme))
                                    .when(!selected, |d| d.hover(|s| s.bg(theme.hover)))
                                    .active(|s| s.bg(theme.pressed))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(palette) = &mut this.palette {
                                            palette.selected = ix;
                                        }
                                        this.accept_palette(window, cx);
                                    }))
                                    .children(project)
                                    .children(swatch)
                                    .children(icon)
                                    .map(|d| match beside {
                                        // What it does reads on from its name.
                                        true => d.child(label.flex_none()).child(detail.flex_1()),
                                        false => d.child(label.flex_1()).child(detail.flex_none().max_w(px(200.))),
                                    })
                                    .when(item.current, |d| {
                                        d.child(ui::icon("check", &theme).size(px(13.)).text_color(theme.text))
                                    }),
                            )
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(&palette.scroll);

        let viewport = window.viewport_size();
        let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
        let (left, wide, docked) = self.palette_place(&kind, width);
        let renames = matches!(
            kind,
            Kind::Rename(_)
                | Kind::RenameTerminal(_)
                | Kind::RenameTab(_)
                | Kind::SaveTab
                | Kind::TerminalShell
                | Kind::TerminalEnv
                | Kind::SpokenWords
                | Kind::ReturnsAdd
        );
        let searches = !matches!(kind, Kind::Thinking | Kind::Access);
        let hint = (count == 0 && !renames).then(|| match (&kind, &self.issues) {
            (Kind::Accounts, _) => "Return adds this account, and lets you sign in".to_owned(),
            (Kind::Issues, None) => "Asking GitHub…".to_owned(),
            (Kind::Issues, Some((_, Some(why)))) => why.clone(),
            (Kind::SavedTabs, _) if palette.items.is_empty() => {
                "Nothing is saved yet: “Save this tab as a layout” does that".into()
            }
            (Kind::Issues, Some((issues, _))) if issues.is_empty() => "There are no open issues".to_owned(),
            _ => "Nothing matches".to_owned(),
        });
        // Never under the composer, which is always on top.
        let tabs = palette.lists_models().then(|| self.render_agents(palette, theme, window, cx)).flatten();
        let problem = palette.lists_models().then(|| {
            let agent = self.transcript.read(cx).replica.agent(&palette.agent)?;
            agent.problem.clone()
        });
        let field_height = if searches { FIELD } else { 0. } + if tabs.is_some() { TABS } else { 0. };
        let ways = self.render_ways(palette, theme, cx);
        let ways_height = if ways.is_empty() { 0. } else { ways.len() as f32 * WAY + 11. };
        let top = if docked { 60. } else { 96. };
        let floor = if self.page == Page::Chat { self.composer_at.top - 8. } else { height - 24. };
        let list = (count as f32 * row_height())
            .min(row_height() * MOST_ROWS)
            .min(floor - top - field_height - ways_height - 12.)
            .max(row_height());

        let input = palette.input.clone();
        let field = match searches {
            true => div()
                .h(px(FIELD))
                .px(px(14.))
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(if renames { gpui::transparent_black() } else { theme.hairline })
                .child(div().flex_1().min_w_0().child(input))
                .when(renames, |d| {
                    d.child(div().text_size(ui::words(12.)).text_color(theme.faint).child(tr("↩ to save")))
                }),
            // Out of sight, but it still takes the arrow keys.
            false => div().absolute().size(px(1.)).overflow_hidden().opacity(0.).child(input),
        };
        let menu = div()
            .id("palette-box")
            .absolute()
            .left(px(left.max(8.)))
            .w(px(wide))
            .glass(Glass::Menu, 13., &theme)
            .overflow_hidden()
            .text_size(ui::words(13.))
            .line_height(ui::words(20.))
            .text_color(theme.text)
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(tabs)
            .child(field)
            .children(problem.flatten().map(|problem| {
                div().px(px(14.)).pt(px(10.)).text_size(ui::words(12.5)).text_color(theme.muted).child(problem)
            }))
            .children(hint.map(|hint| div().px(px(14.)).py(px(10.)).text_color(theme.muted).child(hint)))
            .when(count > 0, |d| {
                // The next list comes in from the side of its agent.
                let done = if models { palette.turn.done.borrow_mut().to(1., window, cx).clamp(0., 1.) } else { 1. };
                let high = if models { palette.turn.height.borrow_mut().to(list, window, cx) } else { list };
                let left = palette.turn.side * AWAY * (1. - done);
                let rows = div().relative().left(px(left)).opacity(done).child(rows.h(px(list)));
                d.child(div().h(px(high)).my(px(5.)).overflow_hidden().child(rows))
            })
            .when(ways.is_empty() && count as f32 * row_height() > list + 1., |d| {
                d.child(more_below(&palette.scroll, &theme))
            })
            .when(!ways.is_empty(), |d| {
                d.child(div().border_t_1().border_color(theme.hairline).py(px(5.)).children(ways))
            });
        // Rises out of the composer, or drops into place.
        let menu = menu.with_animation("palette-in", motion::fade(), move |d, t| {
            let off = SHIFT * (1. - t);
            let d = d.opacity(t);
            if docked { d.bottom(px(height - floor - off)) } else { d.top(px(top - off)) }
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .when(!docked, |d| d.bg(gpui::black().opacity(if theme.dark { 0.25 } else { 0.06 })))
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_palette(window, cx)),
                )
                .child(menu)
                .into_any_element(),
        )
    }

    // --- the menu above the composer ---

    /// Follows what is typed: a lone `/word` lists matching commands.
    pub fn update_slash_menu(&mut self, cx: &mut Context<Self>) {
        let Some(composer) = &self.composer else { return };
        let word = composer.word();
        if let Some(query) = word.strip_prefix('@') {
            // The menu stays as it is until the answer comes.
            if !self.slash.as_ref().is_some_and(|menu| menu.files) {
                self.slash = None;
                composer.set_menu_open(false);
            }
            return self.command("files", json!({"query": query}), cx);
        }
        let text = composer.text();
        let query = text.strip_prefix('/').filter(|q| !q.contains(char::is_whitespace));
        self.slash = query.map(|query| {
            let own = SHORTCUTS.iter().filter_map(|s| Some((s.slash?.to_owned(), s.label.to_owned(), Some(s.id))));
            let agent = self.transcript.read(cx).replica.current_agent();
            let theirs = agent.map(|agent| &agent.commands).into_iter().flatten();
            let theirs = theirs.filter(|c| own_command(&c.name).is_none());
            let theirs = theirs.map(|c| (c.name.clone(), c.description.clone(), None));
            let all: Vec<_> = own.chain(theirs).collect();
            // Descriptions mention everything, so they only count when no name fits.
            let mut found = search(query, all.iter().map(|(name, ..)| (name.as_str(), "")));
            if found.is_empty() {
                found = search(query, all.iter().map(|(name, label, _)| (name.as_str(), label.as_str())));
            }
            let items = found.into_iter().map(|ix| all[ix].clone()).collect();
            SlashMenu { items, files: false, selected: 0, scroll: UniformListScrollHandle::new() }
        });
        self.slash.take_if(|menu| menu.items.is_empty());
        composer.set_menu_open(self.slash.is_some());
        cx.notify();
    }

    /// Files for the `@` being typed, if it still is.
    pub fn show_files(&mut self, query: &str, files: Vec<String>, cx: &mut Context<Self>) {
        let Some(composer) = &self.composer else { return };
        if composer.word().strip_prefix('@') != Some(query) {
            return;
        }
        let items: Vec<_> = files
            .into_iter()
            .map(|path| {
                let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
                (name.to_owned(), folder.to_owned(), None)
            })
            .collect();
        self.slash = (!items.is_empty()).then(|| SlashMenu {
            items,
            files: true,
            selected: 0,
            scroll: UniformListScrollHandle::new(),
        });
        composer.set_menu_open(self.slash.is_some());
        cx.notify();
    }

    pub fn move_slash_menu(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(menu) = &mut self.slash {
            menu.selected = (menu.selected as isize + by).rem_euclid(menu.items.len() as isize) as usize;
            menu.scroll.scroll_to_item(menu.selected, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    pub fn close_slash_menu(&mut self, cx: &mut Context<Self>) {
        self.slash = None;
        if let Some(composer) = &self.composer {
            composer.set_menu_open(false);
        }
        cx.notify();
    }

    /// Runs the selected command, or only fills it in so it can be given more.
    pub fn accept_slash_menu(&mut self, run: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.slash.take() else { return };
        let Some((name, detail, _)) = menu.items.into_iter().nth(menu.selected) else { return };
        self.close_slash_menu(cx);
        let Some(composer) = &self.composer else { return };
        if menu.files {
            let path = if detail.is_empty() { name } else { format!("{detail}/{name}") };
            return composer.replace_word(&format!("@{path} "));
        }
        if run {
            composer.set_text("");
            self.send(&format!("/{name}"), window, cx);
        } else {
            composer.set_text(&format!("/{name} "));
        }
    }

    pub fn render_slash_menu(&self, theme: Theme, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let menu = self.slash.as_ref()?;
        let count = menu.items.len();
        let rows = uniform_list(
            "slash",
            count,
            cx.processor(move |this: &mut Self, range: std::ops::Range<usize>, _, cx| {
                let Some(menu) = &this.slash else { return Vec::new() };
                let (selected, files) = (menu.selected, menu.files);
                let rows: Vec<_> = range.filter_map(|ix| Some((ix, menu.items.get(ix)?.clone()))).collect();
                rows.into_iter()
                    .map(|(ix, (name, label, _))| {
                        div()
                            .w_full()
                            .px(px(5.))
                            .child(
                                div()
                                    .id(ix)
                                    .h(px(row_height()))
                                    .px(px(9.))
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .rounded(px(8.))
                                    .cursor_pointer()
                                    .when(ix == selected, |d| d.glass(Glass::Row, 9., &theme))
                                    .when(ix != selected, |d| d.hover(|s| s.bg(theme.hover)))
                                    .active(|s| s.bg(theme.pressed))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(menu) = &mut this.slash {
                                            menu.selected = ix;
                                        }
                                        this.accept_slash_menu(true, window, cx);
                                    }))
                                    .children(files.then(|| ui::file_icon(&name, &theme).size(px(14.))))
                                    .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(match files {
                                        true => name,
                                        false => format!("/{name}"),
                                    }))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .text_size(ui::words(12.5))
                                            .text_color(theme.faint)
                                            .child(label.lines().next().unwrap_or_default().to_owned()),
                                    ),
                            )
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(&menu.scroll);
        Some(
            div()
                .occlude()
                .glass(Glass::Menu, 13., &theme)
                .overflow_hidden()
                .text_size(ui::words(13.))
                .text_color(theme.text)
                .child(rows.h(px((count as f32 * row_height()).min(row_height() * 8.5))).my(px(5.)))
                .when(count > 8, |d| d.child(more_below(&menu.scroll, &theme))),
        )
    }
}

pub struct SlashMenu {
    /// Name, description, and our shortcut id if it is one of ours.
    items: Vec<(String, String, Option<&'static str>)>,
    /// It lists files for an `@`, not commands for a `/`.
    files: bool,
    selected: usize,
    scroll: UniformListScrollHandle,
}

/// What an agent may do: id, name, and what it means.
const ACCESS: [(&str, &str, &str); 3] = [
    ("ask", "Ask first", "Before every edit and command"),
    ("edits", "Allow edits", "Asks before running commands"),
    ("full", "Full access", "Never asks"),
];

pub fn access_label(id: &str) -> &'static str {
    ACCESS.iter().find(|(access, ..)| *access == id).map_or("", |(_, label, _)| label)
}

/// The app's own command behind a slash name.
pub fn own_command(name: &str) -> Option<&'static keys::Shortcut> {
    SHORTCUTS.iter().find(|s| s.slash == Some(name))
}

/// Most chats are named after the first thing typed in them, so tidy that up:
/// no protocol in front of links, and a capital letter.
pub fn tidy_title(title: &str) -> String {
    let title = title.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("New chat");
    let bare = title.strip_prefix("https://").or(title.strip_prefix("http://"));
    match bare {
        Some(link) => link.strip_prefix("www.").unwrap_or(link).to_owned(),
        None => capitalized(without_preamble(title)),
    }
}

/// "hey can you please fix the tests" is about fixing the tests. What is left
/// must still say something.
fn without_preamble(title: &str) -> &str {
    const PREAMBLE: &[&str] = &[
        "hey",
        "hi",
        "ok",
        "okay",
        "cool",
        "so",
        "please",
        "pls",
        "can you",
        "can u",
        "can we",
        "could you",
        "could we",
        "lets",
        "let's",
        "i want to",
        "i want you to",
        "i need to",
        "we need to",
        "help me",
    ];
    let mut rest = title;
    while let Some(after) = PREAMBLE.iter().find_map(|words| {
        let (start, after) = rest.split_at_checked(words.len())?;
        let ends = after.starts_with([' ', ',']);
        (ends && start.eq_ignore_ascii_case(words)).then(|| after.trim_start_matches([' ', ',']))
    }) {
        rest = after;
    }
    if rest.split_whitespace().count() >= 2 { rest } else { title }
}

pub fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// "Anthropic: Claude Opus 5 (latest)" is just "Opus 5" once chosen.
pub fn short_model(label: &str) -> String {
    let label = label.rsplit_once(": ").map_or(label, |(_, model)| model);
    let label = label.split(" (").next().unwrap_or(label);
    label.strip_prefix("Claude ").unwrap_or(label).to_owned()
}

pub fn folder_name(path: &str) -> &str {
    // Also as Windows writes them.
    let ends = ['/', '\\'];
    path.trim_end_matches(ends).rsplit(ends).next().unwrap_or(path)
}

pub fn short_path(path: &str) -> String {
    let home = std::env::home_dir().unwrap_or_default();
    let home = home.to_string_lossy();
    path.strip_prefix(&*home).filter(|_| !home.is_empty()).map_or_else(|| path.to_owned(), |rest| format!("~{rest}"))
}

#[cfg(test)]
mod tests {
    use super::{search, short_model, tidy_title};

    #[test]
    fn model_names_lose_their_vendor() {
        assert_eq!(short_model("DeepSeek: DeepSeek V4.1 Flash"), "DeepSeek V4.1 Flash");
        assert_eq!(short_model("Claude Haiku 4.5 (latest)"), "Haiku 4.5");
    }

    #[test]
    fn titles_are_tidied() {
        assert_eq!(tidy_title("\n can u look at this\nand that"), "Look at this");
        assert_eq!(tidy_title("https://www.github.com/a/b what is it"), "github.com/a/b what is it");
        assert_eq!(tidy_title("/status"), "/status");
        assert_eq!(tidy_title(" "), "New chat");
    }

    #[test]
    fn prefixes_come_before_mentions() {
        let items = [("Fix the model", ""), ("Model picker", ""), ("Other", "about a model"), ("Unrelated", "")];
        assert_eq!(search("model", items.into_iter()), [1, 0, 2]);
        assert_eq!(search("fix model", items.into_iter()), [0]);
        assert_eq!(search("", items.into_iter()).len(), 4);
    }

    #[test]
    fn titles_skip_the_pleasantries() {
        assert_eq!(tidy_title("hey can u please fix the tests"), "Fix the tests");
        assert_eq!(tidy_title("can we add hosts"), "Add hosts");
        assert_eq!(tidy_title("hey"), "Hey");
        assert_eq!(tidy_title("can you help"), "Can you help");
        assert_eq!(tidy_title("sort the list"), "Sort the list");
        assert_eq!(tidy_title("h\u{e9} d\u{e9}j\u{e0} vu"), "H\u{e9} d\u{e9}j\u{e0} vu");
    }

    #[test]
    fn beginnings_of_words_come_before_their_middles() {
        let chats = [("a native viewer", "neil"), ("fix it", "tivecode"), ("the tive app", "x"), ("nothing", "here")];
        assert_eq!(search("tive", chats.into_iter()), [2, 1, 0]);
    }
}
