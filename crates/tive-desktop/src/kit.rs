//! The MCP servers and skills of all agents, on the page about agents. An icon
//! for each agent says whether it has a server; a click gives or takes it.

use gpui::{AnyElement, Context, Entity, FontWeight, SharedString, Subscription, Window, div, prelude::*, px};
use serde_json::json;
use tive_core::replica::ToolServer;

use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::theme::Theme;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::Workspace;

/// More of them only on a click.
const SOME: usize = 6;

/// A server that is being added.
pub struct NewServer {
    name: Entity<TextInput>,
    at: Entity<TextInput>,
    _typed: Subscription,
}

impl Workspace {
    pub fn ask_kit(&mut self, cx: &mut Context<Self>) {
        self.request(json!({"type": "kit"}), cx);
    }

    /// It was told. Says so if a change did not work for some agent.
    pub fn kit_told(&mut self, cx: &mut Context<Self>) {
        let replica = &self.transcript.read(cx).replica;
        let failed = replica.kit.as_ref().and_then(|kit| kit.failed.clone()).unwrap_or_default();
        let name = |id: &str| replica.agent(id).map_or_else(|| id.to_owned(), |agent| agent.name.clone());
        let said: Vec<_> = failed.iter().map(|(agent, why)| format!("{}: {why}", name(agent))).collect();
        if !said.is_empty() {
            self.show_toast(said.join("\n"), cx);
        }
        cx.notify();
    }

    fn give_server(&mut self, server: &ToolServer, agent: &str, cx: &mut Context<Self>) {
        let mut agents = server.agents.clone();
        match agents.iter().position(|one| one == agent) {
            // Taken from the last one, it is gone, with its keys.
            Some(_) if agents.len() == 1 && self.sure_server.as_ref() != Some(&server.name) => {
                self.sure_server = Some(server.name.clone());
                self.show_toast(format!("Only this agent has {}. Click again to remove it for good", server.name), cx);
                return;
            }
            Some(at) => drop(agents.remove(at)),
            None => agents.push(agent.to_owned()),
        }
        self.sure_server = None;
        self.request(json!({"type": "kit_set", "name": server.name, "agents": agents}), cx);
    }

    fn new_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| TextInput::new("Name", "", cx));
        let at = cx.new(|cx| TextInput::new("https://… or a command", "", cx));
        let typed = cx.subscribe_in(&at, window, |this, _, event, _, cx| match event {
            InputEvent::Submit => this.add_server(cx),
            InputEvent::Cancel => {
                this.new_server = None;
                cx.notify();
            }
            _ => {}
        });
        window.focus(&gpui::Focusable::focus_handle(name.read(cx), cx), cx);
        self.new_server = Some(NewServer { name, at, _typed: typed });
        cx.notify();
    }

    /// For all agents that can have it. It is taken from some afterwards.
    fn add_server(&mut self, cx: &mut Context<Self>) {
        let Some(new) = &self.new_server else { return };
        let (name, at) = (new.name.read(cx).text().trim().to_owned(), new.at.read(cx).text().trim().to_owned());
        if name.is_empty() || at.is_empty() {
            return self.show_toast("It needs a name, and an address or a command".into(), cx);
        }
        let can = self.transcript.read(cx).replica.kit.as_ref().map(|kit| kit.can.clone()).unwrap_or_default();
        self.new_server = None;
        self.request(json!({"type": "kit_set", "name": name, "at": at, "agents": can}), cx);
    }

    pub fn render_kit(&self, theme: Theme, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let replica = &self.transcript.read(cx).replica;
        let kit = replica.kit.clone()?;
        let agents: Vec<_> = replica.agents.iter().map(|agent| (agent.id.clone(), agent.name.clone())).collect();
        let name_of =
            |id: &str| agents.iter().find(|(one, _)| one == id).map_or(id.to_owned(), |(_, name)| name.clone());
        let heading = |text: &'static str| {
            div().mt(px(26.)).mb(px(10.)).text_size(ui::words(15.)).font_weight(FontWeight::SEMIBOLD).child(text)
        };
        let line = |name: String, says: String| {
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().font_weight(FontWeight::MEDIUM).child(name))
                .child(div().truncate().text_size(ui::words(12.)).text_color(theme.muted).child(says))
        };
        let servers = kit.servers.iter().map(|server| {
            let marks = agents.iter().filter(|(id, _)| kit.can.contains(id)).map(|(id, name)| {
                let has = server.agents.contains(id);
                let (server, agent) = (server.clone(), id.clone());
                let tip =
                    if has { format!("{name} has it. Click to take it away") } else { format!("Give it to {name}") };
                div()
                    .id(SharedString::from(format!("kit {} {id}", server.name)))
                    .reachable(&theme)
                    .aria_label(format!("{} for {name}", server.name))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(has, |d| d.glass(Glass::Row, 8., &theme))
                    .hover(move |s| s.bg(theme.hover))
                    .hint(tip)
                    .child(ui::agent_icon(id, &theme).size(px(15.)).text_color(if has {
                        theme.text
                    } else {
                        theme.faint
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.give_server(&server, &agent, cx)))
            });
            div()
                .px(px(14.))
                .py(px(9.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(line(server.name.clone(), server.says.clone()))
                .child(div().flex_none().flex().gap(px(4.)).children(marks.collect::<Vec<_>>()))
                .into_any_element()
        });
        let mut rows: Vec<AnyElement> = servers.collect();
        rows.push(match &self.new_server {
            Some(new) => div()
                .px(px(14.))
                .py(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .child(ui::field(&new.name, &theme).w(px(130.)))
                .child(ui::field(&new.at, &theme).flex_1().min_w_0())
                .child(
                    ui::primary("kit-add", "Add to all", &theme)
                        .on_click(cx.listener(|this, _, _, cx| this.add_server(cx))),
                )
                .into_any_element(),
            None => ui::setting(
                "Add an MCP server",
                Some("For all your agents at once. A change counts for chats that start after it".into()),
                ui::button("kit-new", "Add", &theme)
                    .on_click(cx.listener(|this, _, window, cx| this.new_server(window, cx))),
                &theme,
            )
            .into_any_element(),
        });
        let problems = kit.problems.iter().map(|(agent, why)| format!("{}: {why}", name_of(agent)));
        let problems: Vec<_> = problems.map(|text| div().child(text)).collect();
        let shown = if self.all_skills { kit.skills.len() } else { SOME };
        let skills = kit.skills.iter().take(shown).map(|skill| {
            let who = match skill.shared {
                true => "Shared".to_owned(),
                false => String::new(),
            };
            let marks = agents.iter().filter(|(id, _)| kit.can_skills.contains(id)).map(|(id, name)| {
                let has = skill.agents.contains(id);
                let (one, agent) = (skill.clone(), id.clone());
                let tip =
                    if has { format!("{name} has it. Click to take it away") } else { format!("Give it to {name}") };
                div()
                    .id(SharedString::from(format!("skill {} {id}", skill.name)))
                    .reachable(&theme)
                    .aria_label(format!("{} for {name}", skill.name))
                    .size(px(28.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .when(has, |d| d.glass(Glass::Row, 8., &theme))
                    .hover(move |s| s.bg(theme.hover))
                    .hint(tip)
                    .child(ui::agent_icon(id, &theme).size(px(15.)).text_color(if has {
                        theme.text
                    } else {
                        theme.faint
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut agents = one.agents.clone();
                        match agents.iter().position(|id| *id == agent) {
                            Some(at) => drop(agents.remove(at)),
                            None => agents.push(agent.clone()),
                        }
                        this.request(json!({"type": "skill_set", "name": one.name, "agents": agents}), cx);
                    }))
            });
            let marks: Vec<_> = marks.collect();
            div()
                .px(px(14.))
                .py(px(9.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(line(skill.name.clone(), skill.about.clone()))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(180.))
                        .truncate()
                        .text_size(ui::words(12.))
                        .text_color(theme.faint)
                        .child(who),
                )
                .child(div().flex_none().flex().gap(px(4.)).children(marks))
                .into_any_element()
        });
        let skills: Vec<_> = skills.collect();
        let more = kit.skills.len().saturating_sub(shown);
        Some(
            div()
                .child(heading("MCP servers"))
                .child(ui::card(rows, &theme))
                .when(!problems.is_empty(), |d| {
                    d.child(div().mt(px(8.)).text_size(ui::words(12.)).text_color(theme.faint).children(problems))
                })
                .when(!skills.is_empty(), |d| d.child(heading("Skills")).child(ui::card(skills, &theme)))
                .when(more > 0, |d| {
                    d.child(
                        ui::button("all-skills", format!("Show {more} more"), &theme).self_start().mt(px(8.)).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.all_skills = true;
                                cx.notify();
                            }),
                        ),
                    )
                }),
        )
    }
}
