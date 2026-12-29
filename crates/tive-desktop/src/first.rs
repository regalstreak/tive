//! The first start: which agents there are, how it looks, and what one brings along from
//! other terminals. It can be opened again with “Set Tive up”.

use gpui::{Context, FontWeight, Window, div, prelude::*, px};

use crate::bringing;
use crate::lang::tr;
use crate::prefs::{Appearance, Prefs};
use crate::settings::{SettingsTab, choices, row};
use crate::setup::Coming;
use crate::theme::Theme;
use crate::ui;
use crate::workspace::{Page, Workspace};

/// What another terminal has, read once.
pub struct Offer {
    app: &'static str,
    coming: Coming,
    is_taken: bool,
}

/// Where to get those that people ask for most.
const AGENTS: &[(&str, &str, &str)] = &[
    ("claude", "Claude Code", "https://code.claude.com/docs/en/setup"),
    ("codex", "Codex", "https://developers.openai.com/codex/cli"),
    ("opencode", "OpenCode", "https://opencode.ai/docs"),
    ("pi", "Pi", "https://pi.dev"),
];

impl Workspace {
    pub fn show_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let found = bringing::found().into_iter().map(|one| (one.app, bringing::read(&one.path)));
        let found = found.filter(|(_, coming)| !coming.is_empty());
        self.offers = found.map(|(app, coming)| Offer { app, coming, is_taken: false }).collect();
        if self.page != Page::Welcome {
            self.show_page(Page::Welcome, window, cx);
        }
    }

    fn end_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.offers.clear();
        self.page = Page::Chat;
        self.focus_main(window, cx);
        cx.notify();
    }

    pub fn render_welcome(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let prefs = cx.global::<Prefs>().clone();
        let replica = &self.transcript.read(cx).replica;
        let agents: Vec<_> = replica.agents.iter().filter(|agent| !agent.added).cloned().collect();
        let known = agents.iter().map(|agent| {
            let is_ready = agent.problem.is_none();
            let detail = match is_ready {
                true => tr("Ready, with the sign-in it has").to_string(),
                false if !agent.login.is_empty() => {
                    format!("{}: {}", tr("Not signed in. Run in a terminal"), agent.login)
                }
                false => agent.problem.clone().unwrap_or_default(),
            };
            let mark = if is_ready { ui::dot(theme.added) } else { ui::dot(theme.working) };
            row(ui::agent_icon(&agent.id, &theme), agent.name.clone(), detail, mark.into_any_element(), is_ready, theme)
        });
        let missing = AGENTS.iter().filter(|(id, ..)| !agents.iter().any(|agent| agent.id == *id));
        // With one that works nobody has to be told of all others.
        let has_one = agents.iter().any(|agent| agent.problem.is_none() && agent.id != "pi");
        let missing = missing.filter(|_| !has_one && replica.connected).map(|(id, name, site)| {
            let site = *site;
            let get = ui::button(gpui::SharedString::from(format!("get {id}")), "How to get it", &theme)
                .on_click(move |_, _, cx| cx.open_url(site));
            let detail = tr("Not on this computer").to_string();
            row(ui::agent_icon(id, &theme), (*name).to_owned(), detail, get.into_any_element(), false, theme)
        });
        let rows: Vec<_> = known.chain(missing).collect();
        let is_asking = !replica.connected || rows.is_empty();

        let offers = self.offers.iter().enumerate().map(|(ix, offer)| {
            let mut detail = offer.coming.sum();
            let careful = offer.coming.careful();
            if !careful.is_empty() {
                detail += &format!("\n{}", careful.join("\n"));
            }
            let control = match offer.is_taken {
                true => ui::icon("check", &theme).text_color(theme.added).into_any_element(),
                false => ui::button(("bring", ix), "Bring over", &theme)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let Some(offer) = this.offers.get_mut(ix) else { return };
                        offer.is_taken = true;
                        let coming = std::mem::take(&mut offer.coming);
                        this.take_setup(&coming, cx);
                    }))
                    .into_any_element(),
            };
            let detail = if offer.is_taken { tr("Brought over").to_string() } else { detail };
            row(ui::icon("terminal", &theme), offer.app.to_owned(), detail, control, true, theme)
        });
        let offers: Vec<_> = offers.collect();

        let appearance = [("System", Appearance::System), ("Dark", Appearance::Dark), ("Light", Appearance::Light)];
        let sizes = [("Small", 13.), ("Default", 14.), ("Large", 16.), ("Larger", 18.), ("Largest", 20.)];
        let looks = [
            ui::setting(
                "Appearance",
                None,
                choices("appearance", &appearance, prefs.appearance, theme, |v, p| p.appearance = v),
                &theme,
            )
            .into_any_element(),
            ui::setting(
                "Text size",
                None,
                choices("size", &sizes, prefs.text_size, theme, |v, p| p.text_size = v),
                &theme,
            )
            .into_any_element(),
            ui::setting("Language", None, self.render_languages(theme, cx), &theme).into_any_element(),
        ];
        let more = [ui::setting(
            "Your phone and other computers",
            Some("They connect by a code, whenever you like".into()),
            ui::button("welcome-devices", "Connect…", &theme).on_click(cx.listener(|this, _, window, cx| {
                this.offers.clear();
                this.settings_tab = SettingsTab::Devices;
                this.request(serde_json::json!({"type": "devices"}), cx);
                this.show_page(Page::Settings, window, cx);
            })),
            &theme,
        )
        .into_any_element()];
        let apart = || div().h(px(14.));
        let page = ui::column(&theme)
            .child(
                div()
                    .pt(px(14.))
                    .pb(px(18.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(gpui::img(ui::app_icon()).size(px(60.)))
                    .child(
                        div()
                            .child(
                                div()
                                    .text_size(ui::words(22.))
                                    .line_height(ui::words(30.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(tr("Welcome to Tive")),
                            )
                            .child(
                                div()
                                    .text_color(theme.muted)
                                    .child(tr("All of this can be changed later, in the settings")),
                            ),
                    ),
            )
            .child(ui::section("Your agents", &theme).mt(px(0.)))
            .child(match is_asking {
                true => div().py(px(14.)).child(ui::working("welcome-agents", &theme)).into_any_element(),
                false => ui::card(rows, &theme).into_any_element(),
            })
            .when(!offers.is_empty(), |d| {
                d.child(ui::section("From your other terminals", &theme)).child(ui::card(offers, &theme))
            })
            .child(ui::section("How it looks", &theme))
            .child(ui::card(looks, &theme))
            .child(apart())
            .child(ui::card(more, &theme))
            .child(
                div().pt(px(20.)).flex().justify_end().child(
                    ui::primary("welcome-done", "Start", &theme)
                        .on_click(cx.listener(|this, _, window, cx| this.end_welcome(window, cx))),
                ),
            );
        div().id("welcome").size_full().overflow_y_scroll().child(page).into_any_element()
    }
}
