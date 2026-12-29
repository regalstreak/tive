//! The first start, and what to do when the bridge does not answer.

use std::time::{Duration, Instant};

use gpui::{AnimationExt as _, AnyElement, Context, FontWeight, Window, div, prelude::*, px};

use crate::glass::{Glass, Material as _};
use crate::lang::tr;
use crate::motion;
use crate::service::{self, Service};
use crate::theme::Theme;
use crate::ui;
use crate::workspace::{Page, Workspace};

/// How long the bridge may be quiet before the app says so.
const PATIENCE: Duration = Duration::from_secs(4);

/// What setting up or restarting the bridge has come to.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Progress {
    #[default]
    Idle,
    Working,
    Failed(String),
}

impl Workspace {
    /// Nothing is set up on this Mac, and the app can do it.
    pub fn is_first_start(&self) -> bool {
        self.is_our_bridge() && !Service::of_this_mac().is_set_up() && service::bundled().is_some()
    }

    /// Puts the bridge in place, and connects to it.
    pub fn install_bridge(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.progress = Progress::Working;
        let installing = cx.background_executor().spawn(async move {
            let bundled = service::bundled().ok_or("the app is incomplete; download it again")?;
            Service::of_this_mac().install(&bundled)
        });
        cx.spawn_in(window, async move |this, cx| {
            let installed = installing.await;
            this.update_in(cx, |this, window, cx| {
                match installed {
                    Ok(()) => this.connect_anew(window, cx),
                    Err(error) => {
                        this.progress = Progress::Failed(error);
                        this.lost_since.get_or_insert_with(Instant::now);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Brings the bridge up to the version in the app, once nobody needs it.
    pub fn update_bridge(&mut self, cx: &mut Context<Self>) {
        let working = self.transcript.read(cx).replica.sessions.iter().any(|session| session.busy);
        let ours = self.is_our_bridge() && std::env::var_os("TIVE_BACKGROUND").is_none();
        // Agents and terminals go on without it; see `holder.rs`.
        if working || !ours || self.checked_bridge {
            return;
        }
        self.checked_bridge = true;
        cx.background_executor()
            .spawn(async move {
                let service = Service::of_this_mac();
                if let Some(bundled) = service::bundled().filter(|_| service.is_outdated())
                    && let Err(error) = service.install(&bundled)
                {
                    eprintln!("could not update the bridge: {error}");
                }
            })
            .detach();
    }

    /// On purpose, so nothing complains that it is gone.
    pub fn stop_bridge(&mut self, cx: &mut Context<Self>) {
        self.progress = Progress::Working;
        self.bridge_stopped = true;
        cx.notify();
        let stopping = cx.background_executor().spawn(async move { Service::of_this_mac().stop() });
        cx.spawn(async move |this, cx| {
            let stopped = stopping.await;
            this.update(cx, |this, cx| {
                this.bridge_stopped = stopped.is_ok();
                this.progress = stopped.map_or_else(Progress::Failed, |()| Progress::Idle);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn restart_bridge(&mut self, cx: &mut Context<Self>) {
        self.progress = Progress::Working;
        self.bridge_stopped = false;
        cx.notify();
        let restarting = cx.background_executor().spawn(async move { Service::of_this_mac().restart() });
        cx.spawn(async move |this, cx| {
            let restarted = restarting.await;
            this.update(cx, |this, cx| {
                this.progress = restarted.map_or_else(Progress::Failed, |()| Progress::Idle);
                // Time to come up before anything is said again.
                this.lost_since = Some(Instant::now());
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Follows the connection, to notice when it is gone for good.
    pub fn connection_changed(&mut self, connected: bool, cx: &mut Context<Self>) {
        if connected {
            self.lost_since = None;
            self.bridge_stopped = false;
            self.progress = Progress::Idle;
        } else if self.lost_since.is_none() {
            self.lost_since = Some(Instant::now());
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PATIENCE).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
    }

    /// Says that the bridge is gone, and offers a way back.
    pub fn render_lost(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        // The settings say so in their own way.
        if self.page == Page::Settings {
            return None;
        }
        let ours = self.is_our_bridge();
        let working = self.progress == Progress::Working;
        // Setting up or starting the bridge shows at once; one that has only
        // just gone quiet is given a moment before it is called lost.
        if !working && self.lost_since.is_none_or(|since| since.elapsed() < PATIENCE) {
            return None;
        }
        let detail = match &self.progress {
            Progress::Failed(error) => error.clone(),
            Progress::Working => "One moment".into(),
            _ if self.is_by_ssh(cx) && self.refused.is_some() => self.refused.clone().unwrap_or_default(),
            _ if self.refused.is_some() => "It was removed from the devices that may connect there".into(),
            _ if !self.is_here() => "Is it awake and online?".into(),
            _ => "Chats are safe, but nothing can be sent until it is back".into(),
        };
        let there = self.computer_name(cx);
        let title = match () {
            () if working => "Setting up the bridge".to_owned(),
            () if self.bridge_stopped => "The bridge is stopped".into(),
            () if self.is_by_ssh(cx) && self.refused.is_some() => format!("Could not get to {there}"),
            () if self.refused.is_some() => format!("{there} does not let this computer in"),
            () if !self.is_here() => format!("{there} does not answer"),
            () => "The bridge does not answer".into(),
        };
        let strip = div().absolute().top(px(42.)).left_0().right_0().flex().justify_center().child(
            div()
                .occlude()
                .max_w(px(620.))
                .pl(px(14.))
                .pr(px(8.))
                .py(px(8.))
                .flex()
                .items_center()
                .gap(px(12.))
                .glass(Glass::Menu, 13., &theme)
                .text_size(ui::words(12.5))
                .text_color(theme.text)
                .child(ui::dot(theme.working))
                .child(
                    div()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.text).child(tr(title)))
                        .child(div().text_color(theme.muted).child(tr(detail))),
                )
                .when(!self.is_here(), |d| {
                    let again = self.is_by_ssh(cx);
                    let label = if self.refused.is_some() { "Connect again" } else { "Other computers" };
                    d.child(ui::button("lost-computer", label, &theme).on_click(cx.listener(
                        move |this, _, window, cx| match this.refused.is_some() {
                            true if again => {
                                this.refused = None;
                                this.connect_anew(window, cx);
                            }
                            true => this.add_computer(window, cx),
                            false => this.show_palette(crate::palette::Kind::Computers, window, cx),
                        },
                    )))
                })
                .when(ours, |d| {
                    d.child(ui::button("bridge-log", "Log", &theme).on_click(|_, _, cx| {
                        cx.open_with_system(&Service::of_this_mac().log());
                    }))
                    .child(
                        ui::button(
                            "bridge-restart",
                            match () {
                                () if working => "Starting…",
                                () if self.bridge_stopped => "Start",
                                () => "Restart",
                            },
                            &theme,
                        )
                        .when(!working, |d| {
                            d.on_click(cx.listener(move |this, _, window, cx| {
                                // There is nothing to restart if it never got in place.
                                match this.is_first_start() {
                                    true => this.install_bridge(window, cx),
                                    false => this.restart_bridge(cx),
                                }
                            }))
                        }),
                    )
                }),
        );
        Some(strip.with_animation("lost", motion::fade(), |d, t| d.opacity(t)).into_any_element())
    }
}
