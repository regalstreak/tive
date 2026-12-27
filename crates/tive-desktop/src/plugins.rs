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
use tive_core::parts::{OpenView, Plugin};

use crate::glass::{Glass, Material as _};
use crate::panel::{EDGE, Tool};
use crate::parts::{Parts, PartsEvent};
use crate::settings::tile;
use crate::theme::Theme;
use crate::ui::{self, Reachable as _};
use crate::workspace::Workspace;

#[derive(Default)]
pub struct Views {
    /// The one on show, by project; None is what there is to open. Until one chooses, it is
    /// the view that was opened last.
    chosen: HashMap<String, Option<String>>,
    /// What draws it, which stays while the panel is closed.
    shown: Option<Shown>,
    /// What the bridge was told we look at, and over which connection.
    looked: Option<(String, EntityId, bool)>,
    strip: ui::Strip,
    /// Ours that one could get were asked for.
    has_asked: bool,
    /// The plugin whose Remove was clicked once.
    removing: Option<String>,
}

struct Shown {
    id: String,
    parts: Entity<Parts>,
    _events: Subscription,
}

impl Workspace {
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

    fn project(&self, cx: &gpui::App) -> String {
        let replica = &self.transcript.read(cx).replica;
        replica.meta.cwd.clone().unwrap_or_else(|| replica.default_cwd.clone())
    }

    /// Those of this project, and of this chat wherever it works.
    fn views_here(&self, cx: &gpui::App) -> Vec<OpenView> {
        let (project, replica) = (self.project(cx), &self.transcript.read(cx).replica);
        let chosen = self.views.chosen.get(&project);
        let is_here = |view: &&OpenView| {
            view.folder == project
                || (view.by.is_some() && view.by == replica.open)
                || Some(&Some(view.id.clone())) == chosen
        };
        replica.views.iter().filter(is_here).cloned().collect()
    }

    fn chosen_view(&self, cx: &gpui::App) -> Option<String> {
        let views = self.views_here(cx);
        match self.views.chosen.get(&self.project(cx)) {
            Some(chosen) => chosen.clone().filter(|id| views.iter().any(|view| view.id == *id)),
            None => views.last().map(|view| view.id.clone()),
        }
    }

    pub fn show_view(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tool(Tool::Plugins, window, cx);
        self.views.chosen.insert(self.project(cx), Some(id.to_owned()));
        cx.notify();
    }

    /// The tool as one left it, or what there is to open.
    pub fn show_plugins(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.views.has_asked, true) {
            self.request(json!({"type": "plugin_gallery"}), cx);
        }
    }

    /// Before each frame: the bridge only sends what someone sees.
    pub fn prepare_views(&mut self, is_seen: bool, width: f32, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = if is_seen { self.chosen_view(cx) } else { None };
        let shown = self.views.shown.as_ref();
        // Keys must not go to what is gone.
        let had_keyboard = shown.is_some_and(|shown| shown.parts.focus_handle(cx).contains_focused(window, cx));
        if let Some(id) = &wanted
            && shown.is_none_or(|shown| shown.id != *id)
        {
            let (transcript, gate) = (self.transcript.clone(), self.gate());
            let parts = cx.new(|cx| Parts::new(id.clone(), transcript, gate, cx));
            let events = cx.subscribe_in(&parts, window, Self::part_used);
            if had_keyboard {
                window.focus(&parts.focus_handle(cx), cx);
            }
            self.views.shown = Some(Shown { id: id.clone(), parts, _events: events });
        } else if wanted.is_none() && had_keyboard {
            window.focus(&self.focus, cx);
        }
        let is_wide = width >= crate::parts::WIDE;
        let looks = wanted.clone().map(|id| (id, self.transcript.entity_id(), is_wide));
        if self.views.looked == looks {
            return;
        }
        if let Some((shown, _)) = self.views.shown.as_ref().zip(looks.as_ref()) {
            let transcript = self.transcript.clone();
            shown.parts.update(cx, |parts, _| parts.look_through(transcript));
        }
        self.views.looked = looks;
        let columns: Vec<_> = self.columns.iter().map(|column| (column.id, column.transcript.clone())).collect();
        for (id, transcript) in columns {
            let view = wanted.as_deref().filter(|_| id == self.active);
            transcript.update(cx, |transcript, _| transcript.replica.look(view, is_wide));
            self.flush_column(id, cx);
        }
    }

    /// Something new of a view that is looked at.
    pub fn view_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(shown) = self.views.shown.as_ref().filter(|shown| shown.id == id) {
            shown.parts.update(cx, Parts::refresh);
        }
    }

    fn part_used(&mut self, _: &Entity<Parts>, event: &PartsEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.views.shown.as_ref().map(|shown| shown.id.clone()) else { return };
        match event {
            PartsEvent::Act { action, value } => self.view_event(&view, action, value.clone(), cx),
            PartsEvent::Flush => self.flush_column(self.active, cx),
            PartsEvent::Look { path, entry, is_picture } => {
                self.look_at_file(path, entry.as_deref(), *is_picture, window, cx);
            }
            PartsEvent::Dropped { action, paths } if self.is_here() => {
                self.view_event(&view, action, json!(paths), cx);
            }
            PartsEvent::Dropped { action, paths } => self.send_files(view, action.clone(), paths.clone(), cx),
        }
    }

    fn view_event(&mut self, view: &str, action: &Value, value: Value, cx: &mut Context<Self>) {
        self.request(json!({"type": "view_event", "view": view, "action": action, "value": value}), cx);
    }

    /// Dropped on a view of another computer, which first has to have them.
    fn send_files(&mut self, view: String, action: Value, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(gate) = self.gate() else { return };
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
                    this.view_event(&view, &action, json!(there), cx);
                }
                Err(why) => this.show_toast(format!("Not sent: {why}"), cx),
            })
            .ok();
        })
        .detach();
    }

    /// Shows a file in whatever shows such files: a plugin, or the app itself.
    pub fn open_path(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_folder = path.ends_with(['/', '\\']);
        if is_folder || self.transcript.read(cx).replica.opener(path).is_some() {
            return self.command("open_file", json!({"path": path}), cx);
        }
        self.show_file(path, window, cx);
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
            "view_opened" => self.show_view(&text("view"), window, cx),
            "file_opened" => match frame["view"].as_str() {
                Some(view) => self.show_view(view, window, cx),
                None => self.show_file(&text("path"), window, cx),
            },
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
        self.blocks.layout.zoomed = None;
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

    fn close_view(&mut self, id: &str, cx: &mut Context<Self>) {
        let views = self.views_here(cx);
        let at = views.iter().position(|view| view.id == id).unwrap_or(0);
        let project = self.project(cx);
        if self.chosen_view(cx).as_deref() == Some(id) {
            let next = views.get(at + 1).or(at.checked_sub(1).and_then(|at| views.get(at)));
            self.views.chosen.insert(project, next.map(|next| next.id.clone()));
        }
        self.request(json!({"type": "view_close", "view": id}), cx);
    }

    /// Whether the keyboard is in a view.
    pub fn is_in_view(&self, window: &Window, cx: &gpui::App) -> bool {
        let shown = self.views.shown.as_ref().filter(|_| self.shows_tool(Tool::Plugins));
        shown.is_some_and(|shown| shown.parts.focus_handle(cx).contains_focused(window, cx))
    }

    pub fn is_typing_in_view(&self, window: &Window, cx: &gpui::App) -> bool {
        self.views.shown.as_ref().is_some_and(|shown| shown.parts.read(cx).is_typing(window, cx))
    }

    pub fn close_this_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.chosen_view(cx) {
            self.close_view(&id, cx);
            self.focus_main(window, cx);
        }
    }

    pub fn step_view(&mut self, by: isize, cx: &mut Context<Self>) {
        let views = self.views_here(cx);
        let Some(at) = self.chosen_view(cx).and_then(|id| views.iter().position(|view| view.id == id)) else { return };
        let next = (at as isize + by).rem_euclid(views.len() as isize) as usize;
        self.views.chosen.insert(self.project(cx), Some(views[next].id.clone()));
        cx.notify();
    }

    pub fn forget_views(&mut self) {
        (self.views, self.gate) = (Views::default(), None);
    }

    // --- in the panel ---

    pub fn render_views(&mut self, width: f32, theme: Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let views = self.views_here(cx);
        let chosen = self.chosen_view(cx);
        let shown = self.views.shown.as_ref().filter(|shown| chosen.as_ref() == Some(&shown.id));
        let problem = views.iter().find(|view| Some(&view.id) == chosen.as_ref()).and_then(|view| view.problem.clone());
        let body = match shown {
            Some(shown) => {
                shown.parts.update(cx, |parts, _| parts.width = width - 2. * EDGE);
                let problem = problem.map(|why| self.render_problem(&views, chosen.as_deref(), why, &theme, cx));
                let parts = div().flex_1().min_h_0().px(px(EDGE)).pb(px(EDGE)).child(shown.parts.clone());
                div().size_full().flex().flex_col().children(problem).child(parts).into_any_element()
            }
            None => self.render_launcher(&theme, cx),
        };
        let at = views.iter().position(|view| Some(&view.id) == chosen.as_ref());
        let tabs = views.iter().map(|view| {
            let (opens, ends) = (view.id.clone(), view.id.clone());
            let close = cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                this.close_view(&ends, cx);
            });
            let id = SharedString::from(format!("view-tab {}", view.id));
            let is_chosen = Some(&view.id) == chosen.as_ref();
            let mark = match &*view.state {
                "working" => Some(ui::working("view-working", &theme).into_any_element()),
                "waiting" => Some(ui::dot(theme.working).into_any_element()),
                "failed" => Some(ui::dot(theme.removed).into_any_element()),
                _ => None,
            };
            ui::open_tab(id, view.title.clone(), is_chosen, "Close this view", close, &theme).children(mark).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.views.chosen.insert(this.project(cx), Some(opens.clone()));
                    cx.notify();
                }),
            )
        });
        let mut tabs: Vec<_> = tabs.collect();
        let has_tabs = !tabs.is_empty();
        if at.is_none() {
            tabs.push(ui::tab("view-tab-new", "Open", true, &theme));
        }
        let plus = ui::icon_button("new-view", "plus", &theme)
            .size(px(26.))
            .flex_none()
            .tooltip(ui::tip_of("Open something else"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.views.chosen.insert(this.project(cx), None);
                cx.notify();
            }));
        let strip = div()
            .flex_none()
            .pl(px(EDGE))
            .pr(px(5.))
            .h(px(32.))
            .mb(px(4.))
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(px(12.))
            .child(ui::tabs("view-tabs", &self.views.strip, at.unwrap_or(views.len()), tabs, &theme, window, cx))
            .child(plus);
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(has_tabs, |d| d.child(strip))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    /// Above a view whose plugin ended or does not start.
    fn render_problem(
        &self,
        views: &[OpenView],
        chosen: Option<&str>,
        why: String,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let plugin = views.iter().find(|view| Some(&*view.id) == chosen).map(|view| view.plugin.clone());
        let plugin = plugin.unwrap_or_default();
        let (again, fixes, about) = (plugin.clone(), plugin.clone(), why.clone());
        let again = ui::button("plugin-again", "Start again", theme).on_click(cx.listener(move |this, _, _, cx| {
            this.request(json!({"type": "plugin_restart", "plugin": again}), cx);
        }));
        let own =
            self.transcript.read(cx).replica.plugins.iter().any(|known| known.id == plugin && known.folder.is_some());
        let fix = own.then(|| {
            ui::button("plugin-fix", "Have it fixed", theme).on_click(cx.listener(move |this, _, window, cx| {
                this.compose(&format!("Fix the Tive plugin “{fixes}”: {about}"), window, cx);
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
            .child(div().line_clamp(6).text_size(px(12.)).line_height(px(17.)).text_color(theme.removed).child(why))
            .child(div().flex().gap(px(6.)).child(again).children(fix))
    }

    fn plugin_row(icon: &str, title: String, detail: String, theme: &Theme) -> Div {
        let words = div()
            .flex_1()
            .min_w_0()
            .child(div().truncate().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(title))
            .child(div().line_clamp(2).text_size(px(12.)).line_height(px(16.)).text_color(theme.muted).child(detail));
        let row = div().w_full().px(px(8.)).py(px(7.)).flex().items_center().gap(px(11.)).rounded(px(11.));
        row.child(tile(ui::icon(ui::known_icon(icon), theme), true, theme)).child(words)
    }

    /// What there is to open, to allow and to get.
    fn render_launcher(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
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
                .text_size(px(12.))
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
        .hover(move |s| s.bg(hover))
        .on_click(cx.listener(|this, _, window, cx| {
            this.compose("Make a Tive plugin (see `tive plugin guide`) that shows ", window, cx);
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
            let allow = ui::primary(SharedString::from(format!("allow {id}")), "Allow", theme)
                .on_click(cx.listener(move |this, _, _, cx| this.set_plugin(&id, json!({"allowed": true}), cx)));
            (format!("{}.{by} It can do all that you can. In {place}", plugin.description.trim_end_matches('.')), allow)
        } else {
            let why = plugin.problem.clone().unwrap_or_default();
            let asked = format!("Fix the Tive plugin “{id}”: {why}");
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
        let about = "Views of your own beside the chat, on all your devices. A plugin is a small program that says what \
            to show. Ask an agent to make one, or put one into ~/.tivecode/plugins.";
        ui::page("Plugins", &theme)
            .child(div().pb_4().text_color(theme.muted).child(about))
            .child(ui::card(rows, &theme))
            .when(!more.is_empty(), |d| {
                let more = more.into_iter().map(|row| div().px(px(6.)).py(px(3.)).child(row).into_any_element());
                d.child(ui::section("More from Tive", &theme)).child(ui::card(more, &theme))
            })
    }

    fn render_plugin_setting(&self, plugin: &Plugin, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = plugin.id.clone();
        let named = |what: &str| SharedString::from(format!("{what} {id}"));
        let small =
            |what: &str, label: &'static str| ui::button(named(what), label, &theme).h(px(24.)).text_size(px(12.));
        let is_on = plugin.state == "on";
        let toggled = id.clone();
        let control = match &*plugin.state {
            "new" => {
                let allow = small("allow", "Allow");
                allow.on_click(
                    cx.listener(move |this, _, _, cx| this.set_plugin(&toggled, json!({"allowed": true}), cx)),
                )
            }
            _ => ui::toggle(named("on"), is_on, &theme)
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
            let toggle = ui::toggle(named("opens"), has_files, &theme).on_click(cx.listener(move |this, _, _, cx| {
                for kind in &opens {
                    let with = if has_files { "tive" } else { &*opener };
                    this.request(json!({"type": "opener_set", "ext": kind, "plugin": with}), cx);
                }
            }));
            let words = div().flex_1().min_w_0().truncate().child(format!("Opens {kinds}{more}"));
            div().flex().items_center().gap(px(10.)).child(words).child(toggle)
        });
        let problem = plugin.problem.clone().map(|why| div().line_clamp(5).text_color(theme.removed).child(why));
        let has_more = remove.is_some() || place.is_some() || files.is_some() || problem.is_some();
        let where_from = match &*plugin.place {
            "project" => {
                format!(" · Of {}", crate::palette::folder_name(plugin.project.as_deref().unwrap_or_default()))
            }
            _ => String::new(),
        };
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
            .text_size(px(12.))
            .text_color(theme.muted)
            .children(problem)
            .children(files)
            .child(div().flex().gap(px(6.)).children(place).children(remove));
        div().child(head).when(has_more, |d| d.child(below)).into_any_element()
    }
}
