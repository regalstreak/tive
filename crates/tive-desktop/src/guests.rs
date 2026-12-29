//! Who is connected, apps of others that the user lets in, and what another
//! device or program asks of this window.

use gpui::{AnyElement, ClipboardItem, Context, Entity, Subscription, Window, div, prelude::*, px};
use serde_json::{Value, json};
use tive_core::layout::{Side, Spot};

use crate::blocks::Block;
use crate::input::{InputEvent, TextInput};
use crate::lang::tr;
use crate::theme::Theme;
use crate::ui;
use crate::workspace::Workspace;

/// An app of others on its way in.
pub struct NewGuest {
    name: Entity<TextInput>,
    page: Entity<TextInput>,
    acts: bool,
    _typed: [Subscription; 2],
}

fn since(at: i64) -> String {
    let minutes = (chrono::Local::now().timestamp_millis() - at).max(0) / 60_000;
    match minutes {
        0 => "just now".into(),
        1..60 => format!("for {minutes} min"),
        60..1440 => format!("for {} h", minutes / 60),
        _ => format!("for {} days", minutes / 1440),
    }
}

impl Workspace {
    fn start_guest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| TextInput::new("What it is called", "", cx));
        let page = cx.new(|cx| TextInput::new("https://… if it is a web page", "", cx));
        let typed = [&name, &page].map(|input| {
            cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::Submit => this.finish_guest(cx),
                InputEvent::Cancel => {
                    this.new_guest = None;
                    this.focus_main(window, cx);
                    cx.notify();
                }
                _ => cx.notify(),
            })
        });
        window.focus(&gpui::Focusable::focus_handle(name.read(cx), cx), cx);
        self.new_guest = Some(NewGuest { name, page, acts: false, _typed: typed });
        cx.notify();
    }

    fn finish_guest(&mut self, cx: &mut Context<Self>) {
        let Some(guest) = &self.new_guest else { return };
        let (name, page) = (guest.name.read(cx).text().trim().to_owned(), guest.page.read(cx).text().trim().to_owned());
        if name.is_empty() {
            return;
        }
        let add = json!({"type": "guest_add", "name": name, "page": page, "acts": guest.acts});
        self.request(add, cx);
        self.new_guest = None;
        cx.notify();
    }

    /// Those that are connected now, and what each is too old for.
    pub fn render_connected(&self, theme: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let replica = &self.transcript.read(cx).replica;
        let rows = replica.clients.iter().filter(|one| one.kind != "command").map(|one| {
            let icon = match &*one.kind {
                "phone" | "tablet" => "phone",
                "computer" => "laptop",
                _ => "globe",
            };
            let mut detail = since(one.since);
            if one.windows > 1 {
                detail = format!("{} connections, {detail}", one.windows);
            }
            if !one.lacks.is_empty() {
                detail = format!("{detail}. Update Tive there: it lacks {}", one.lacks.join(", "));
            }
            let version = div().text_size(ui::words(12.)).text_color(theme.faint).child(one.version.clone());
            crate::settings::row(
                ui::icon(icon, &theme),
                one.name.clone(),
                detail,
                version.into_any_element(),
                true,
                theme,
            )
        });
        let rows: Vec<_> = rows.collect();
        let lacks = replica.lacks();
        // What this app could do, if the bridge were not older than it.
        let older = (replica.connected && !lacks.is_empty()).then(|| {
            div().mt(px(10.)).text_size(ui::words(12.5)).text_color(theme.muted).child(format!(
                "The Tive this window is connected to is older. Until it is updated, there is no {}.",
                lacks.join(", no ")
            ))
        });
        (!rows.is_empty() || older.is_some()).then(|| {
            div()
                .child(ui::section("Connected now", &theme))
                .when(!rows.is_empty(), |d| d.child(ui::card(rows, &theme)))
                .children(older)
                .into_any_element()
        })
    }

    pub fn render_guests(&self, theme: Theme, cx: &mut Context<Self>) -> AnyElement {
        let replica = &self.transcript.read(cx).replica;
        let mut rows: Vec<AnyElement> = Vec::new();
        if let Some((guest, key, port)) = &replica.guest_key {
            let (copied, address) = (key.clone(), format!("ws://127.0.0.1:{port}/ws?token=KEY"));
            let copy =
                ui::primary("copy-guest-key", "Copy its key", &theme).on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    this.show_toast("Copied. It is not shown again".into(), cx);
                }));
            let about = format!(
                "It connects to {address}. Its key is shown only now, so put it where {} asks for it",
                guest.name
            );
            rows.push(ui::setting("It may come in", Some(about.into()), copy, &theme).into_any_element());
        }
        for guest in &replica.guests {
            let (id, may) = (guest.id.clone(), if guest.acts { "May look and act" } else { "May only look" });
            let detail = guest.page.as_ref().map_or_else(|| may.to_owned(), |page| format!("{may}, from {page}"));
            let remove = ui::button(gpui::ElementId::Name(format!("remove guest {id}").into()), "Remove", &theme)
                .text_color(theme.removed)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.request(json!({"type": "guest_remove", "guest": id}), cx);
                }));
            let icon = ui::icon(if guest.page.is_some() { "globe" } else { "puzzle" }, &theme);
            rows.push(crate::settings::row(icon, guest.name.clone(), detail, remove.into_any_element(), false, theme));
        }
        rows.push(match &self.new_guest {
            None => ui::setting(
                "Let an app of others in",
                Some("A program on this computer, or a web page, that shows or uses your chats and terminals".into()),
                ui::button("add-guest", "Add…", &theme)
                    .on_click(cx.listener(|this, _, window, cx| this.start_guest(window, cx))),
                &theme,
            )
            .into_any_element(),
            Some(guest) => {
                let acts = guest.acts;
                let ready = !guest.name.read(cx).text().trim().is_empty();
                let about = match acts {
                    true => "It sees all chats, terminals and files of your projects, and can type into them, start agents and answer their questions. Only for what you trust as much as Tive.",
                    false => "It sees all chats, terminals and files of your projects, and changes nothing.",
                };
                div()
                    .px_4()
                    .py(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .child(ui::field(&guest.name, &theme))
                    .child(ui::field(&guest.page, &theme))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(tr("It may act, and not only look")))
                            .child(ui::toggle("guest-acts", acts, &theme).aria_label("May act, not only look").on_click(cx.listener(|this, _, _, cx| {
                                this.new_guest.iter_mut().for_each(|guest| guest.acts = !guest.acts);
                                cx.notify();
                            }))),
                    )
                    .child(div().text_size(ui::words(12.)).text_color(theme.muted).child(about))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(ui::button("cancel-guest", "Cancel", &theme).on_click(cx.listener(|this, _, _, cx| {
                                this.new_guest = None;
                                cx.notify();
                            })))
                            .child(
                                ui::primary("finish-guest", "Let it in", &theme)
                                    .when(!ready, |d| d.opacity(0.45))
                                    .on_click(cx.listener(|this, _, _, cx| this.finish_guest(cx))),
                            ),
                    )
                    .into_any_element()
            }
        });
        div().child(ui::section("Apps of others", &theme)).child(ui::card(rows, &theme)).into_any_element()
    }

    /// Another device, a command or an agent wants something shown here.
    pub fn device_asked(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let text = |key: &str| frame[key].as_str().unwrap_or_default().to_owned();
        match &*text("do") {
            "tell" => self.show_toast(text("text"), cx),
            "open" if frame["address"].is_string() => {
                let anchor = self.blocks.layout.tab().blocks().first().cloned().unwrap_or_default();
                self.open_page_beside(&anchor, &text("address"), window, cx);
            }
            "open" if frame["folder"].is_string() => {
                self.new_chat(Some(text("folder")), window, cx);
                window.activate_window();
                cx.activate(true);
            }
            "open" => self.open_path(&text("path"), window, cx),
            "show" => {
                let id = text("block");
                let id = if id.starts_with("chat:") { Block::Chat(self.active).id() } else { id };
                if Some(text("folder")) != self.transcript.read(cx).replica.meta.cwd {
                    return self.show_toast("Something of another project was to be shown here".into(), cx);
                }
                if !self.blocks.layout.has(&id) {
                    let here = self.blocks.layout.tab().blocks().first().cloned();
                    let spot = here.map_or(Spot::Edge(Side::Left), |here| Spot::Beside(here, Side::Right));
                    self.blocks.layout.place(&id, &spot);
                }
                self.page = crate::workspace::Page::Chat;
                self.go_to_block(&id, window, cx);
                self.tools_shown(window, cx);
            }
            _ => {}
        }
    }
}
