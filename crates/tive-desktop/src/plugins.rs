//! Plugins: their views in the panel, what there is to open, and the page in the settings.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, ClipboardItem, Context, Div, Entity, EntityId, Focusable as _, FontWeight, SharedString, Subscription,
    Window, div, prelude::*, px,
};
use serde_json::{Value, json};
use tive_core::gate::{self, Gate, Way};
use tive_core::layout::{Rect, Side, Spot};
use tive_core::parts::{OpenView, Plugin};

use crate::blocks::Block;
use crate::glass::{Glass, Material as _};
use crate::lang::tr;
use crate::panel::EDGE;
use crate::parts::{Parts, PartsEvent};
use crate::settings::tile;
use crate::theme::Theme;
use crate::ui::{self, Reachable as _};
use crate::workspace::Workspace;

#[derive(Default)]
pub struct Views {
    /// What draws those on the page, by their id.
    shown: HashMap<String, Shown>,
    /// What the bridge was told we look at, and over which connection.
    looked: Option<(HashMap<String, bool>, EntityId)>,
    /// Those in sight on the page.
    on_page: HashMap<String, bool>,
    /// Those a picture is being made of, and whether a wide one.
    pub posing: HashMap<String, bool>,
    /// Ours that one could get were asked for.
    has_asked: bool,
    /// The plugin whose Remove was clicked once.
    removing: Option<String>,
}

struct Shown {
    parts: Entity<Parts>,
    _events: Subscription,
}

/// What a plugin is told: the paths, and where they were let go if that matters.
fn dropped(paths: Value, at: Option<(f32, f32)>) -> Value {
    match at {
        Some((x, y)) => json!({"paths": paths, "x": x, "y": y}),
        None => paths,
    }
}

impl Workspace {
    /// Where files that are dragged from here are.
    pub fn elsewhere(&mut self) -> crate::parts::Elsewhere {
        (!self.is_here()).then(|| self.gate())
    }

    /// The way to the files of the computer looked at, made when it is first needed.
    pub fn gate(&mut self) -> Option<Arc<Gate>> {
        if self.gate.is_none() {
            let way = if self.is_here() {
                let endpoint = crate::endpoint();
                let port = endpoint.url.split_once("://")?.1.split('/').next()?.rsplit(':').next()?.parse().ok()?;
                Way::Here(port, endpoint.token)
            } else {
                Way::There(self.columns.iter().find(|column| column.id == self.active)?.tunnels.clone()?)
            };
            self.gate = crate::runtime().block_on(Gate::open(way)).ok().map(Arc::new);
        }
        self.gate.clone()
    }

    pub fn project(&self, cx: &gpui::App) -> String {
        let replica = &self.transcript.read(cx).replica;
        replica.meta.cwd.clone().unwrap_or_else(|| replica.default_cwd.clone())
    }

    /// The view that has the keyboard.
    pub fn typed_view(&self, window: &Window, cx: &gpui::App) -> Option<String> {
        let has_keys = |shown: &Shown| shown.parts.focus_handle(cx).contains_focused(window, cx);
        self.views.shown.iter().find(|(_, shown)| has_keys(shown)).map(|(id, _)| id.clone())
    }

    /// Views that were closed, here or on another device, have no block.
    pub fn views_listed(&mut self, cx: &mut Context<Self>) {
        let views = &self.transcript.read(cx).replica.views;
        let is_gone =
            |id: &String| matches!(Block::parse(id), Some(Block::View(id)) if !views.iter().any(|view| view.id == id));
        let gone: Vec<_> = self.blocks.layout.blocks().into_iter().filter(is_gone).collect();
        for id in &gone {
            self.blocks.layout.remove(id);
        }
        if !gone.is_empty() {
            self.keep_layout(cx);
        }
    }

    pub fn view(&self, id: &str, cx: &gpui::App) -> Option<OpenView> {
        self.transcript.read(cx).replica.views.iter().find(|view| view.id == id).cloned()
    }

    pub fn show_view(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.page = crate::workspace::Page::Chat;
        let share = cx.global::<crate::prefs::Prefs>().changes_width / self.blocks.room().w.max(1.);
        let block = Block::View(id.to_owned()).id();
        match self.offered_place().filter(|_| !self.blocks.layout.has(&block)) {
            Some(beside) => {
                self.blocks.layout.place(&block, &tive_core::layout::Spot::With(beside));
            }
            None => self.blocks.show_view(id, self.active, share.clamp(0.2, 0.6)),
        }
        self.keep_layout(cx);
        self.tools_shown(window, cx);
        cx.notify();
    }

    /// Where a plugin wants it: above the others, in a tab, or in a window of its own.
    fn show_view_at(&mut self, id: &str, at: &str, window: &mut Window, cx: &mut Context<Self>) {
        let block = Block::View(id.to_owned()).id();
        if !["float", "tab", "window"].contains(&at) || self.blocks.layout.has(&block) {
            return self.show_view(id, window, cx);
        }
        if at == "float" {
            let middle = Rect { x: 0.3, y: 0.18, w: 0.4, h: 0.56 };
            self.blocks.layout.place(&block, &Spot::Float(middle));
            self.choose_block(&block, window, cx);
            return self.tools_shown(window, cx);
        }
        let before = self.blocks.layout.active();
        let tab = self.blocks.layout.add_tab("");
        self.blocks.layout.place(&block, &Spot::Edge(Side::Right));
        self.keep_layout(cx);
        if at == "window" {
            let sid = self.transcript.read(cx).replica.open.clone();
            crate::open_window_at(sid, self.computer.clone(), tab, cx);
            // Here one goes on where one was. The new tab came behind it.
            return self.show_tab(before, window, cx);
        }
        self.show_tab(tab, window, cx);
    }

    /// The tool as one left it, or what there is to open.
    pub fn show_plugins(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.views.has_asked, true) {
            self.request(json!({"type": "plugin_gallery", "look": true}), cx);
        }
    }

    /// Before each frame: the bridge only sends what someone sees.
    pub fn prepare_views(&mut self, seen: HashMap<String, bool>, window: &mut Window, cx: &mut Context<Self>) {
        self.views.on_page = seen;
        self.look_at_views(window, cx);
    }

    /// Also those that lie in others, and those a picture is made of, which has to work while the screen
    /// is locked and nothing is drawn.
    pub fn look_at_views(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut seen = self.views.on_page.clone();
        seen.extend(self.views.posing.clone());
        let held = self.held.views(seen.keys());
        self.held.forget(|view| seen.contains_key(view) || held.contains(view));
        // Those are in a small room, mostly.
        for view in &held {
            seen.entry(view.clone()).or_insert(false);
        }
        // Keys must not go to what is gone.
        if self.typed_view(window, cx).is_some_and(|id| !seen.contains_key(&id)) {
            window.focus(&self.focus, cx);
        }
        let page = cx.entity().downgrade();
        // One that poses is drawn elsewhere.
        for id in seen.keys().filter(|id| !self.views.posing.contains_key(*id)).cloned().collect::<Vec<_>>() {
            let id = &id;
            if !self.views.shown.contains_key(id) {
                let (transcript, gate, view) = (self.transcript.clone(), self.gate(), id.clone());
                let is_elsewhere = !self.is_here();
                let parts = cx.new(|cx| Parts::new(id.clone(), transcript, gate, page.clone(), cx));
                parts.update(cx, |parts, _| parts.is_elsewhere = is_elsewhere);
                let events = cx.subscribe_in(&parts, window, move |this, _, event: &PartsEvent, window, cx| {
                    this.part_used(&view, event, window, cx);
                });
                self.views.shown.insert(id.clone(), Shown { parts, _events: events });
            }
        }
        // One that is behind another tab stays as it is until it is closed.
        let layout = &self.blocks.layout;
        self.views.shown.retain(|id, _| held.contains(id) || layout.has(&Block::View(id.clone()).id()));
        let looks = Some((seen, self.transcript.entity_id()));
        if self.views.looked == looks {
            return;
        }
        let transcript = self.transcript.clone();
        for shown in self.views.shown.values() {
            shown.parts.update(cx, |parts, _| parts.look_through(transcript.clone()));
        }
        let seen = looks.as_ref().map(|(seen, _)| seen.clone()).unwrap_or_default();
        self.views.looked = looks;
        let columns: Vec<_> = self.columns.iter().map(|column| (column.id, column.transcript.clone())).collect();
        for (id, transcript) in columns {
            let seen = if id == self.active { seen.clone() } else { HashMap::new() };
            transcript.update(cx, |transcript, _| transcript.replica.look_at_all(seen));
            self.flush_column(id, cx);
        }
    }

    /// Something new of a view that is looked at.
    pub fn view_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(shown) = self.views.shown.get(id) {
            shown.parts.update(cx, Parts::refresh);
        }
    }

    fn part_used(&mut self, view: &str, event: &PartsEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PartsEvent::Act { action, value } => self.view_event(view, action, value.clone(), cx),
            PartsEvent::Undo { again } => {
                self.request(json!({"type": "view_undo", "view": view, "redo": again}), cx);
            }
            PartsEvent::Flush => self.flush_column(self.active, cx),
            PartsEvent::Look { path, entry, is_picture } => {
                self.look_at_file(path, entry.as_deref(), *is_picture, window, cx);
            }
            PartsEvent::Dropped { action, paths, at } if self.is_here() => {
                self.view_event(view, action, dropped(json!(paths), *at), cx);
            }
            PartsEvent::Dropped { action, paths, at } => {
                let (view, action, at) = (view.to_owned(), action.clone(), *at);
                let then = move |this: &mut Self, there: Vec<String>, cx: &mut Context<Self>| {
                    this.view_event(&view, &action, dropped(json!(there), at), cx);
                };
                self.send_files(paths.clone(), then, cx);
            }
        }
    }

    fn view_event(&mut self, view: &str, action: &Value, value: Value, cx: &mut Context<Self>) {
        self.request(json!({"type": "view_event", "view": view, "action": action, "value": value}), cx);
    }

    /// Dropped on something of another computer, which first has to have them. `then` hears where they are there.
    pub fn send_files(
        &mut self,
        paths: Vec<PathBuf>,
        then: impl FnOnce(&mut Self, Vec<String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(gate) = self.gate() else { return self.show_toast("Your computer cannot be reached".into(), cx) };
        let count = if paths.len() == 1 { "1 file".to_owned() } else { format!("{} files", paths.len()) };
        self.show_toast(format!("Sending {count}…"), cx);
        let sending = cx.background_executor().spawn(async move {
            let send = |path: &PathBuf| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                gate::send(&gate.address("", &[("dropped", &name)]), path)
            };
            paths.iter().map(send).collect::<Result<Vec<_>, _>>()
        });
        cx.spawn(async move |this, cx| {
            let sent = sending.await;
            this.update(cx, |this, cx| match sent {
                Ok(there) => {
                    this.show_toast(format!("Sent {count}"), cx);
                    then(this, there, cx);
                }
                Err(why) => this.show_toast(format!("Not sent: {why}"), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Shows a file in whatever shows such files: a plugin, or the app itself.
    pub fn open_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open_path_at(path, None, window, cx);
    }

    pub fn open_path_at(&mut self, path: &str, line: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let is_folder = path.ends_with(['/', '\\']);
        if is_folder || self.transcript.read(cx).replica.opener(path).is_some() {
            return self.command("open_file", json!({"path": path}), cx);
        }
        self.show_file_at(path, line, window, cx);
    }

    /// What a plugin, or an agent, wants of the app.
    pub fn plugin_said(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let text = |key: &str| frame[key].as_str().unwrap_or_default().to_owned();
        // What an agent shows goes to its own chat, and not over another one.
        let open = self.transcript.read(cx).replica.open.clone();
        if frame["show"] == true && frame["sid"].as_str() != open.as_deref() {
            return;
        }
        match frame["type"].as_str().unwrap_or_default() {
            "view_opened" | "file_opened" if frame["terminal"].is_string() => {
                self.show_shell(&text("terminal"), window, cx);
            }
            "view_opened" => self.show_view_at(&text("view"), &text("at"), window, cx),
            "file_opened" => match frame["view"].as_str() {
                Some(view) => self.show_view(view, window, cx),
                None => self.show_file_elsewhere(frame, window, cx),
            },
            // It lies there, and the next question is whether it may run.
            "plugin_added" => self.ask_to_allow(&text("plugin"), window, cx),
            "plugin_updated" => {
                let plugins = &self.transcript.read(cx).replica.plugins;
                if plugins.iter().any(|one| one.id == text("plugin") && one.state == "new") {
                    self.ask_to_allow(&text("plugin"), window, cx);
                }
            }
            "plugin_packed" if self.is_here() => cx.reveal_path(std::path::Path::new(&text("path"))),
            "plugin_packed" => self.show_toast(format!("It is in {} there", text("path")), cx),
            "view_says" => match &*text("do") {
                "toast" => self.show_toast(text("text"), cx),
                "copy" => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text("text")));
                    self.show_toast("Copied".into(), cx);
                }
                "link" if ["https://", "http://"].iter().any(|start| text("url").starts_with(start)) => {
                    cx.open_url(&text("url"));
                }
                "compose" => self.compose(&text("text"), window, cx),
                _ => {}
            },
            _ => {}
        }
    }

    /// Adds to the message, for the user to finish and send.
    pub fn compose(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(composer) = &self.composer else { return };
        let typed = composer.text();
        let before = if typed.is_empty() || typed.ends_with(char::is_whitespace) { "" } else { "\n" };
        composer.insert(&format!("{before}{text}"));
        self.blocks.layout.unzoom();
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn open_view_of(&mut self, plugin: &str, name: &str, cx: &mut Context<Self>) {
        self.command("view_open", json!({"plugin": plugin, "name": name}), cx);
    }

    pub fn call_plugin(&mut self, plugin: &str, method: &str, cx: &mut Context<Self>) {
        self.command("plugin_call", json!({"plugin": plugin, "method": method, "params": {}}), cx);
    }

    fn set_plugin(&mut self, plugin: &str, mut change: Value, cx: &mut Context<Self>) {
        (change["type"], change["plugin"]) = ("plugin_set".into(), plugin.into());
        self.request(change, cx);
    }

    pub fn close_view(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.request(json!({"type": "view_close", "view": id}), cx);
        let before = self.blocks.kept(self.active);
        self.blocks.layout.remove(&Block::View(id.to_owned()).id());
        self.leave_empty(cx);
        self.remember_closed(before, None, cx);
        self.keep_layout(cx);
        self.tools_shown(window, cx);
        self.focus_main(window, cx);
        cx.notify();
    }

    /// Whether the keyboard is in a view.
    pub fn is_in_view(&self, window: &Window, cx: &gpui::App) -> bool {
        self.typed_view(window, cx).is_some()
    }

    pub fn is_typing_in_view(&self, window: &Window, cx: &gpui::App) -> bool {
        self.views.shown.values().any(|shown| shown.parts.read(cx).is_typing(window, cx))
    }

    /// A button for what a view offers as a whole, if it does.
    pub fn view_menu(&self, id: &str, theme: &Theme, cx: &gpui::App) -> Option<gpui::Stateful<Div>> {
        let parts = self.views.shown.get(id)?.parts.clone();
        parts.read(cx).has_menu().then(|| {
            ui::icon_button("view-menu", "more", theme).on_click(move |event, _, cx| {
                parts.update(cx, |parts, cx| parts.show_menu(event.position(), cx));
            })
        })
    }

    pub fn close_this_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.typed_view(window, cx) {
            self.close_view(&id, window, cx);
        }
    }

    /// From one tab of its stack to the next.
    pub fn step_view(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.typed_view(window, cx).map(|id| Block::View(id).id()) else { return };
        let stack = self.blocks.stack_of(&id);
        let Some(at) = stack.iter().position(|one| *one == id) else { return };
        let next = (at as isize + by).rem_euclid(stack.len() as isize) as usize;
        self.choose_block(&stack[next], window, cx);
    }

    pub fn forget_views(&mut self) {
        (self.views, self.gate) = (Views::default(), None);
    }

    // --- in the panel ---

    pub fn render_view(&mut self, id: &str, width: f32, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(shown) = self.views.shown.get(id) else { return div().into_any_element() };
        shown.parts.update(cx, |parts, _| parts.width = width - 2. * EDGE);
        let parts = div().flex_1().min_h_0().px(px(EDGE)).pb(px(EDGE)).child(shown.parts.clone());
        let view = self.view(id, cx);
        let problem = view.and_then(|view| Some((view.plugin, view.problem?)));
        let problem = problem.map(|(plugin, why)| self.render_problem(plugin, why, &theme, cx));
        div().size_full().flex().flex_col().children(problem).child(parts).into_any_element()
    }

    /// Above a view whose plugin ended or does not start.
    fn render_problem(&self, plugin: String, why: String, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let (again, fixes, about) = (plugin.clone(), plugin.clone(), why.clone());
        let again = ui::button("plugin-again", "Start again", theme).on_click(cx.listener(move |this, _, _, cx| {
            this.request(json!({"type": "plugin_restart", "plugin": again}), cx);
        }));
        let own =
            self.transcript.read(cx).replica.plugins.iter().any(|known| known.id == plugin && known.folder.is_some());
        let fix = own.then(|| {
            ui::button("plugin-fix", "Have it fixed", theme).on_click(cx.listener(move |this, _, window, cx| {
                this.compose(&format!("Fix the Tive block “{fixes}”: {about}"), window, cx);
            }))
        });
        div()
            .flex_none()
            .mx(px(EDGE))
            .mb(px(8.))
            .p(px(11.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .glass(Glass::Card, 12., theme)
            .child(
                div()
                    .line_clamp(6)
                    .text_size(ui::words(12.))
                    .line_height(ui::words(17.))
                    .text_color(theme.removed)
                    .child(why),
            )
            .child(div().flex().gap(px(6.)).child(again).children(fix))
    }

    fn plugin_row(icon: &str, title: String, detail: String, theme: &Theme) -> Div {
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(title))
            .child(
                div()
                    .line_clamp(4)
                    .text_size(ui::words(12.))
                    .line_height(ui::words(16.))
                    .text_color(theme.muted)
                    .child(detail),
            );
        let row = div().w_full().px(px(8.)).py(px(7.)).flex().items_center().gap(px(11.)).rounded(px(11.));
        row.child(tile(ui::icon(ui::known_icon(icon), theme), true, theme)).child(words)
    }

    /// What there is to open, to allow and to get.
    pub fn render_launcher(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let theme = *theme;
        let (project, replica) = (self.project(cx), &self.transcript.read(cx).replica);
        let is_here = |plugin: &&Plugin| plugin.project.is_none() || plugin.project.as_ref() == Some(&project);
        let plugins: Vec<_> = replica.plugins.iter().filter(is_here).cloned().collect();
        let more = self.render_gallery(&theme, cx);
        let hover = theme.hover;
        let ready = plugins.iter().filter(|plugin| plugin.state == "on").flat_map(|plugin| {
            plugin.views.iter().filter(|view| !view.hidden).map(move |view| (plugin.clone(), view.clone()))
        });
        let ready = ready.map(|(plugin, view)| {
            let icon = if view.icon.is_empty() { &plugin.icon } else { &view.icon };
            let title = if view.title.is_empty() { &plugin.name } else { &view.title };
            Self::plugin_row(icon, title.clone(), plugin.description.clone(), &theme)
                .id(SharedString::from(format!("open {} {}", plugin.id, view.name)))
                .reachable(&theme)
                .aria_label(title.clone())
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| this.open_view_of(&plugin.id, &view.name, cx)))
        });
        let ready: Vec<_> = ready.collect();
        let asking = plugins.iter().filter(|plugin| matches!(&*plugin.state, "new" | "broken"));
        let asking = asking.map(|plugin| self.render_asking(plugin, &theme, cx)).collect::<Vec<_>>();
        let title = |title: &'static str| {
            div()
                .px(px(8.))
                .pt(px(16.))
                .pb(px(4.))
                .text_size(ui::words(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.muted)
                .child(title)
        };
        let make = Self::plugin_row(
            "sparkle",
            "Make your own".into(),
            "Say what you want to see, and an agent builds it while you watch".into(),
            &theme,
        )
        .id("make-plugin")
        .reachable(&theme)
        .aria_label("Make a plugin of your own")
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(|this, _, window, cx| {
            this.compose("Make a Tive block (see `tive block guide`) that shows ", window, cx);
        }));
        div()
            .id("plugin-launcher")
            .size_full()
            .overflow_y_scroll()
            .px(px(EDGE))
            .pb(px(16.))
            .when(!asking.is_empty(), |d| d.child(title("New")).children(asking))
            .child(title("Open"))
            .children(ready)
            .child(make)
            .when(!more.is_empty(), |d| d.child(title("More from Tive")).children(more))
            .into_any_element()
    }

    /// Ours that are not there yet.
    fn render_gallery(&self, theme: &Theme, cx: &mut Context<Self>) -> Vec<Div> {
        let replica = &self.transcript.read(cx).replica;
        let is_new = |plugin: &&Plugin| replica.plugins.iter().all(|known| known.id != plugin.id);
        let plugins: Vec<_> = replica.gallery.iter().filter(is_new).cloned().collect();
        let row = |plugin: Plugin| {
            let id = plugin.id.clone();
            let get = ui::button(SharedString::from(format!("get {id}")), "Get", theme).on_click(
                cx.listener(move |this, _, _, cx| this.request(json!({"type": "plugin_get", "plugin": id}), cx)),
            );
            Self::plugin_row(&plugin.icon, plugin.name, plugin.description, theme).child(get)
        };
        plugins.into_iter().map(row).collect()
    }

    /// One that does not run yet: until someone allows it, or until it is right.
    fn render_asking(&self, plugin: &Plugin, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let id = plugin.id.clone();
        let (detail, button) = if plugin.state == "new" {
            let by = if plugin.by.is_empty() { String::new() } else { format!(" By {}.", plugin.by) };
            let place = plugin.folder.as_deref().map(crate::palette::short_path).unwrap_or_default();
            let yes = plugin.allowed();
            let allow = ui::primary(SharedString::from(format!("allow {id}")), "Allow", theme)
                .on_click(cx.listener(move |this, _, _, cx| this.request(yes.clone(), cx)));
            // What it may do comes first, whatever it says of itself.
            (format!("{}{by} {}. In {place}", plugin.asks(), plugin.description.trim_end_matches('.')), allow)
        } else {
            let why = plugin.problem.clone().unwrap_or_default();
            let asked = format!("Fix the Tive block “{id}”: {why}");
            let fix = ui::button(SharedString::from(format!("fix {id}")), "Have it fixed", theme)
                .on_click(cx.listener(move |this, _, window, cx| this.compose(&asked, window, cx)));
            (why, fix)
        };
        Self::plugin_row(&plugin.icon, plugin.name.clone(), detail, theme).child(button)
    }

    // --- in the settings ---

    pub fn render_plugin_settings(&self, theme: Theme, cx: &mut Context<Self>) -> Div {
        let plugins = self.transcript.read(cx).replica.plugins.clone();
        let rows = plugins.iter().map(|plugin| self.render_plugin_setting(plugin, theme, cx)).collect::<Vec<_>>();
        let more = self.render_gallery(&theme, cx);
        let about = "Blocks of your own beside the chat, on all your devices. Each kind is a small program that says what \
            to show. Ask an agent to make one, or put one into ~/.tivecode/plugins.";
        let get = ui::button("get-block", "Get a block…", &theme)
            .on_click(cx.listener(|this, _, window, cx| this.offer_blocks(None, window, cx)));
        ui::page("Blocks", &theme)
            .child(div().pb_3().text_color(theme.muted).child(about))
            .child(div().pb_4().flex().child(get))
            .child(ui::card(rows, &theme))
            .when(!more.is_empty(), |d| {
                let more = more.into_iter().map(|row| div().px(px(6.)).py(px(3.)).child(row).into_any_element());
                d.child(ui::section("More from Tive", &theme)).child(ui::card(more, &theme))
            })
    }

    /// Files that were changed here would be lost, so that is asked for.
    fn update_block(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.transcript.read(cx).replica.plugins.iter().find(|one| one.id == id).map(|one| one.name.clone());
        let question = format!("Update “{}”?", name.unwrap_or_default());
        let detail = "What was changed in its files here is lost, but you can go back to the one before.";
        let answer = window.prompt(gpui::PromptLevel::Info, &question, Some(detail), &["Update", "Cancel"], cx);
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                let update = json!({"type": "plugin_update", "plugin": id, "anyway": true});
                this.update(cx, |this, cx| this.request(update, cx)).ok();
            }
        })
        .detach();
    }

    fn render_plugin_setting(&self, plugin: &Plugin, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = plugin.id.clone();
        let named = |what: &str| SharedString::from(format!("{what} {id}"));
        let small = |what: &str, label: &'static str| {
            ui::button(named(what), label, &theme).h(ui::row(24.)).text_size(ui::words(12.))
        };
        let (is_on, yes) = (plugin.state == "on", plugin.allowed());
        let toggled = id.clone();
        let control = match &*plugin.state {
            "new" => {
                let allow = small("allow", "Allow");
                allow.on_click(cx.listener(move |this, _, _, cx| this.request(yes.clone(), cx)))
            }
            _ => ui::toggle(named("on"), is_on, &theme)
                .aria_label(format!("{} is on", plugin.name))
                .on_click(cx.listener(move |this, _, _, cx| this.set_plugin(&toggled, json!({"on": !is_on}), cx))),
        };
        let (removed, folder) = (id.clone(), plugin.folder.clone());
        let is_sure = self.views.removing.as_ref() == Some(&id);
        let remove = folder.is_some().then(|| {
            small("remove", if is_sure { "Really remove" } else { "Remove" })
                .when(is_sure, |d| d.text_color(theme.removed))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.views.removing.as_ref() != Some(&removed) {
                        this.views.removing = Some(removed.clone());
                        return cx.notify();
                    }
                    this.views.removing = None;
                    this.request(json!({"type": "plugin_remove", "plugin": removed}), cx);
                }))
        });
        let place = folder.filter(|_| self.is_here()).map(|folder| {
            small("folder", if cfg!(mac) { "Show in Finder" } else { "Show its folder" })
                .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(std::path::Path::new(&folder))))
        });
        let opens: Vec<_> = plugin.opens.iter().filter(|kind| !kind.ends_with('?') && *kind != "/").cloned().collect();
        // Several can show the same files; the one that is on here does.
        let openers = &self.transcript.read(cx).replica.openers;
        let has_files = opens.iter().any(|kind| openers.get(kind) == Some(&id));
        let files = (is_on && !opens.is_empty()).then(|| {
            let kinds = opens.iter().take(6).map(|kind| format!(".{kind}")).collect::<Vec<_>>().join(" ");
            let more = if opens.len() > 6 { " …" } else { "" };
            let opener = id.clone();
            let toggle = ui::toggle(named("opens"), has_files, &theme).aria_label("Opens these files").on_click(
                cx.listener(move |this, _, _, cx| {
                    for kind in &opens {
                        let with = if has_files { "tive" } else { &*opener };
                        this.request(json!({"type": "opener_set", "ext": kind, "plugin": with}), cx);
                    }
                }),
            );
            let words = div().flex_1().min_w_0().truncate().child(tr(format!("Opens {kinds}{more}")));
            div().flex().items_center().gap(px(10.)).child(words).child(toggle)
        });
        let problem = plugin.problem.clone().map(|why| div().line_clamp(5).text_color(theme.removed).child(why));
        let asks = plugin.folder.is_some().then(|| div().child(plugin.asks().to_owned()));
        let has_more = remove.is_some() || place.is_some() || files.is_some() || problem.is_some();
        let where_from = match &*plugin.place {
            "project" => {
                format!(" · Of {}", crate::palette::folder_name(plugin.project.as_deref().unwrap_or_default()))
            }
            _ => plugin.from.as_ref().map_or_else(String::new, |from| format!(" · From {from}")),
        };
        let ask = |what: &str, label: &'static str, kind: &'static str, cx: &mut Context<Self>| {
            let id = id.clone();
            small(what, label)
                .on_click(cx.listener(move |this, _, _, cx| this.request(json!({"type": kind, "plugin": id}), cx)))
        };
        let update = plugin.newer.then(|| {
            let id = id.clone();
            ui::primary(named("update"), "Update", &theme)
                .h(ui::row(24.))
                .text_size(ui::words(12.))
                .on_click(cx.listener(move |this, _, window, cx| this.update_block(&id, window, cx)))
        });
        let back = plugin.before.then(|| ask("back", "Back to the one before", "plugin_back", cx));
        let pack = (plugin.folder.is_some() && plugin.state != "broken")
            .then(|| ask("pack", "Pack for others", "plugin_pack", cx));
        let icon = ui::icon(ui::known_icon(&plugin.icon), &theme);
        let about = format!("{}{where_from}", plugin.description);
        let head = crate::settings::row(icon, plugin.name.clone(), about, control.into_any_element(), is_on, theme);
        let below = div()
            .pl(px(58.))
            .pr(px(14.))
            .pb(px(11.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(ui::words(12.))
            .text_color(theme.muted)
            .children(asks)
            .children(problem)
            .children(files)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(update)
                    .children(place)
                    .children(pack)
                    .children(back)
                    .children(remove),
            );
        div().child(head).when(has_more, |d| d.child(below)).into_any_element()
    }
}
