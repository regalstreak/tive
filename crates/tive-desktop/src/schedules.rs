//! Prompts that run on their own.

use chrono::{DateTime, Local};
use gpui::{Context, Entity, FontWeight, PathPromptOptions, Window, div, prelude::*, px};
use serde_json::json;
use tive_core::replica::{Model, Schedule};

use crate::glass::{Glass, Material as _};
use crate::input::TextInput;
use crate::lang::tr;
use crate::palette::{Kind, short_path};
use crate::sidebar::ago;
use crate::theme::Theme;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::Workspace;

const PRESETS: [(&str, &str); 7] = [
    ("Every 30 minutes", "30m"),
    ("Hourly", "1h"),
    ("Daily at 9", "daily@09:00"),
    ("Weekdays at 9", "weekdays@09:00"),
    ("Mondays at 9", "mon@09:00"),
    ("On a new issue", "on issue"),
    ("On a webhook", "on webhook"),
];

pub struct ScheduleForm {
    id: Option<String>,
    name: Entity<TextInput>,
    prompt: Entity<TextInput>,
    when: Entity<TextInput>,
    cwd: String,
    model: Option<Model>,
    enabled: bool,
}

fn next_run(at: f64) -> String {
    let at = DateTime::from_timestamp_millis(at as i64).unwrap_or_default().with_timezone(&Local);
    let days = (at.date_naive() - Local::now().date_naive()).num_days();
    match days {
        0 => format!("today at {}", at.format("%H:%M")),
        1 => format!("tomorrow at {}", at.format("%H:%M")),
        _ => at.format("%a %-d %b at %H:%M").to_string(),
    }
}

impl Workspace {
    fn edit_schedule(&mut self, schedule: Option<&Schedule>, window: &mut Window, cx: &mut Context<Self>) {
        let of = |text: fn(&Schedule) -> &str| schedule.map(text).unwrap_or_default().to_owned();
        let (name, prompt, when) = (of(|s| &s.name), of(|s| &s.prompt), of(|s| &s.cron));
        let name = cx.new(|cx| TextInput::new("Morning check", &name, cx));
        window.focus(&gpui::Focusable::focus_handle(name.read(cx), cx), cx);
        let replica = &self.transcript.read(cx).replica;
        let cwd = schedule.and_then(|s| s.cwd.clone()).or(replica.meta.cwd.clone());
        let cwd = cwd.unwrap_or_else(|| replica.default_cwd.clone());
        self.form = Some(ScheduleForm {
            id: schedule.map(|s| s.id.clone()),
            name,
            prompt: cx.new(|cx| TextInput::new("What should the agent do?", &prompt, cx).multiline()),
            when: cx.new(|cx| TextInput::new("daily@09:00, 2h, 0 9 * * 1-5, or on issue bug", &when, cx)),
            cwd,
            model: schedule.and_then(|s| s.model.clone()),
            enabled: schedule.is_none_or(|s| s.enabled),
        });
        cx.notify();
    }

    pub fn set_schedule_model(&mut self, model: Model, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.form {
            form.model = Some(model);
            cx.notify();
        }
    }

    fn save_schedule(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.form else { return };
        let text = |input: &Entity<TextInput>| input.read(cx).text().trim().to_owned();
        let (name, prompt, when) = (text(&form.name), text(&form.prompt), text(&form.when));
        let missing = [(&name, "a name"), (&prompt, "a prompt"), (&when, "a time")];
        if let Some((_, what)) = missing.iter().find(|(value, _)| value.is_empty()) {
            return self.show_toast(format!("The schedule needs {what}"), cx);
        }
        let model = form
            .model
            .as_ref()
            .map(|m| json!({"agent": m.agent, "provider": m.provider, "modelId": m.model_id, "label": m.label}));
        let schedule = json!({
            "id": form.id, "name": name, "prompt": prompt, "cadence": when, "cwd": form.cwd,
            "model": model, "enabled": form.enabled,
        });
        self.request(json!({"type": "save_schedule", "schedule": schedule}), cx);
    }

    /// A folder chosen for the form, if it is open.
    pub fn set_schedule_folder(&mut self, path: &str, cx: &mut Context<Self>) -> bool {
        let form = self.form.as_mut().filter(|_| self.page == crate::workspace::Page::Schedules);
        let is_open = form.map(|form| form.cwd = path.to_owned()).is_some();
        cx.notify();
        is_open
    }

    /// The bridge took the schedule, so the form is done.
    pub fn schedule_saved(&mut self, cx: &mut Context<Self>) {
        self.form = None;
        cx.notify();
    }

    fn browse_schedule_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_here() {
            return self.browse_folders(window, cx);
        }
        let options =
            PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                this.update(cx, |this, cx| {
                    if let Some((form, path)) = this.form.as_mut().zip(paths.first()) {
                        form.cwd = path.to_string_lossy().into_owned();
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn render_schedules(&self, theme: Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let page = match &self.form {
            Some(form) => self.render_form(form, theme, cx),
            None => self.render_list(theme, cx),
        };
        div().id("schedules-page").size_full().overflow_y_scroll().child(page)
    }

    fn render_list(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let schedules = self.transcript.read(cx).replica.schedules.clone();
        let empty = schedules.is_empty();
        let rows: Vec<_> =
            schedules.into_iter().enumerate().map(|(ix, s)| self.render_schedule(ix, s, theme, cx)).collect();
        let head = div()
            .pt_2()
            .pb_4()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .child(
                        div()
                            .text_size(ui::words(22.))
                            .line_height(ui::words(30.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("Schedules")),
                    )
                    .child(div().text_color(theme.muted).child(tr("Each run starts a new chat with your prompt"))),
            )
            .when(!empty, |d| {
                d.child(
                    ui::primary("new-schedule", "New", &theme)
                        .on_click(cx.listener(|this, _, window, cx| this.edit_schedule(None, window, cx))),
                )
            });
        ui::column(&theme).child(head).child(if empty {
            div()
                .pt(px(110.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .child(
                    div()
                        .mb(px(8.))
                        .size(px(52.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .glass(Glass::Button, 15., &theme)
                        .child(ui::icon("clock", &theme).size(px(24.)).text_color(theme.soft)),
                )
                .child(
                    div()
                        .text_size(ui::words(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr("Let an agent work on its own")),
                )
                .child(
                    div()
                        .max_w(px(340.))
                        .text_center()
                        .text_color(theme.muted)
                        .child(tr("A summary of last night's changes every morning, or a check that runs every hour.")),
                )
                .child(
                    ui::primary("new-schedule", "New schedule", &theme)
                        .mt(px(12.))
                        .on_click(cx.listener(|this, _, window, cx| this.edit_schedule(None, window, cx))),
                )
        } else {
            ui::card(rows, &theme)
        })
    }

    fn render_schedule(&self, ix: usize, s: Schedule, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let mut detail = vec![s.cadence_label.clone()];
        detail.extend(s.next_run_at.filter(|_| s.enabled).map(|at| format!("next {}", next_run(at))));
        if let Some(at) = s.last_run_at {
            let status = s.last_status.as_deref().filter(|status| *status != "ok");
            detail.push(format!("ran {} ago{}", ago(at), status.map(|s| format!(" ({s})")).unwrap_or_default()));
        }
        let deleting = self.deleting.as_ref() == Some(&s.id);
        let (run, remove, last, enabled) = (s.id.clone(), s.id.clone(), s.last_sid.clone(), s.enabled);
        let toggled = json!({"type": "save_schedule", "schedule": {
            "id": s.id, "name": s.name, "prompt": s.prompt, "cron": s.cron, "enabled": !enabled}});
        let edited = s.clone();
        let folder = s.cwd.clone().unwrap_or_else(|| self.transcript.read(cx).replica.default_cwd.clone());
        let tool = |id: &'static str, icon: &'static str, tip: &'static str| {
            ui::icon_button((id, ix), icon, &theme).size(px(26.)).hint(tip)
        };
        let tools = div()
            .flex_none()
            .flex()
            .items_center()
            .when(!deleting, |d| d.invisible().group_hover("schedule", |s| s.visible()))
            .when(!deleting, |d| {
                d.children(s.address.clone().map(|address| {
                    tool("address", "copy", "Copy the address that starts it").on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(address.clone()));
                            this.show_toast("Copied. A POST to it starts the agent, from this computer".into(), cx);
                        },
                    ))
                }))
                .children(last.map(|sid| {
                    tool("last", "chat", "Open the last run").on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open(&sid, window, cx);
                    }))
                }))
                .child(tool("run", "play", "Run now").on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.request(json!({"type": "run_schedule", "scheduleId": run}), cx);
                    },
                )))
            })
            .child(match deleting {
                true => div()
                    .id(("delete", ix))
                    .reachable(&theme)
                    .aria_label("Click again to delete")
                    .px(px(8.))
                    .text_size(ui::words(12.))
                    .text_color(theme.removed)
                    .child(tr("Click again to delete"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.deleting = None;
                        this.request(json!({"type": "delete_schedule", "scheduleId": remove}), cx);
                    })),
                false => tool("delete", "trash", "Delete").on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.deleting = Some(remove.clone());
                    cx.notify();
                })),
            });
        div()
            .id(("schedule", ix))
            .reachable(&theme)
            .aria_label(s.name.clone())
            .group("schedule")
            .px(px(14.))
            .py(px(11.))
            .flex()
            .items_center()
            .gap(px(12.))
            .cursor_pointer()
            .hover(move |s| s.bg(theme.hover))
            .active(move |s| s.bg(theme.pressed))
            .on_click(cx.listener(move |this, _, window, cx| this.edit_schedule(Some(&edited), window, cx)))
            .child(self.project_icon(&folder, 30., &theme, cx))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .when(!enabled, |d| d.opacity(0.55))
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(s.name.clone()))
                    .child(
                        div().truncate().text_size(ui::words(12.)).text_color(theme.muted).child(detail.join(" · ")),
                    ),
            )
            .child(tools)
            .child(ui::toggle(("enabled", ix), enabled, &theme).aria_label("This schedule is on").on_click(
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.request(toggled.clone(), cx);
                }),
            ))
            .into_any_element()
    }

    fn render_form(&self, form: &ScheduleForm, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let label =
            |text: &'static str| div().mt_4().mb_1().text_size(ui::words(12.)).text_color(theme.muted).child(text);
        let presets = PRESETS.iter().enumerate().map(|(ix, (label, cadence))| {
            let when = form.when.clone();
            ui::button(("preset", ix), *label, &theme)
                .on_click(move |_, _, cx| when.update(cx, |input, cx| input.set_text(cadence, cx)))
        });
        let model = form.model.as_ref().map_or("Default model", |m| &m.label).to_owned();
        ui::page(if form.id.is_some() { "Edit schedule" } else { "New schedule" }, &theme)
            .max_w(px(560.))
            .child(label("Name"))
            .child(ui::field(&form.name, &theme))
            .child(label("Prompt"))
            .child(ui::field(&form.prompt, &theme).min_h(px(120.)))
            .child(label("When"))
            .child(ui::field(&form.when, &theme))
            .child(div().mt_2().flex().flex_wrap().gap_2().children(presets))
            .child(label("Folder and model"))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        ui::button("schedule-folder", short_path(&form.cwd), &theme)
                            .gap(px(6.))
                            .on_click(cx.listener(|this, _, window, cx| this.browse_schedule_folder(window, cx))),
                    )
                    .child(ui::button("schedule-model", model, &theme).on_click(
                        cx.listener(|this, _, window, cx| this.show_palette(Kind::ScheduleModel, window, cx)),
                    )),
            )
            .child(
                div()
                    .mt_6()
                    .flex()
                    .gap_2()
                    .child(
                        ui::primary("save-schedule", "Save", &theme)
                            .on_click(cx.listener(|this, _, _, cx| this.save_schedule(cx))),
                    )
                    .child(ui::button("cancel-schedule", "Cancel", &theme).on_click(cx.listener(|this, _, _, cx| {
                        this.form = None;
                        cx.notify();
                    }))),
            )
    }
}
