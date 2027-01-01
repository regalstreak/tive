//! What sits around a message: the ones waiting for the agent, the earlier one
//! being edited, and how much room the conversation has left.

use gpui::{
    AnimationExt as _, AnyElement, Context, FontWeight, MouseButton, PathBuilder, SharedString, Window, canvas, div,
    point, prelude::*, px,
};
use serde_json::{Value, json};
use tive_core::replica::{Block, BlockKind, BlockState, Change, Queued, Replica, Usage, summary};

use crate::glass::{Glass, Material as _};
use crate::lang::tr;
use crate::motion;
use crate::palette::tidy_title;
use crate::theme::Theme;
use crate::transcript::Transcript;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::{Page, Workspace};

/// Height of one waiting message, with the gap below it.
pub const ROW: f32 = 38.;
/// Of the question whether to go back, without what stays.
const GOING: f32 = 112.;
/// Of the line that says how all stand that was started here, and of each of them below it.
pub const HEAD: f32 = 26.;
const STARTED: f32 = 28.;
/// Of that line once it is open, with its tabs.
const TABS: f32 = 36.;
/// More of them are scrolled to.
const MOST_STARTED: usize = 7;
/// More messages that wait are scrolled to.
const MOST: usize = 6;
/// From here on the meter says that it gets tight.
const TIGHT: f32 = 0.8;

/// Something the transcript asks the window to do.
pub enum Asked {
    /// To go on after the turn broke off.
    Continue,
    /// Go on from this message in a new chat.
    Branch(String),
    /// Write this message again.
    Edit(String),
    /// Go back to before this message.
    Back(String),
    /// What can be done with this message, where it was clicked.
    Menu(String, gpui::Point<gpui::Pixels>),
    /// Show a file of the project.
    File(String),
    /// Play a sound of the computer in the message that names it.
    Play { key: String, path: String },
    /// Put a copy of a file of the computer into Downloads.
    Save(String),
    /// Show the chat of an agent that this one started.
    Agent(String),
    /// A picture is looked at over all of the window, or changed there.
    Larger,
    /// Something was put on the clipboard; say so.
    Copied,
}

/// What needs the user first, and then what still works.
fn order(state: BlockState) -> usize {
    match state {
        BlockState::Waiting => 0,
        BlockState::Working => 1,
        BlockState::Failed => 2,
        BlockState::Open => 3,
        BlockState::Done => 4,
    }
}

/// What was started here, by kind: each has a tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Agents,
    Terminals,
    Others,
}

const GROUPS: [(Group, &str); 3] =
    [(Group::Agents, "Agents"), (Group::Terminals, "Terminals"), (Group::Others, "Pages")];

fn group(block: &Block) -> Group {
    match block.kind {
        BlockKind::Chat => Group::Agents,
        BlockKind::Terminal => Group::Terminals,
        BlockKind::Page | BlockKind::View => Group::Others,
    }
}

/// The tab that is shown: the one that was chosen, else the first with anything that needs the user or works.
fn group_shown(chosen: Option<Group>, blocks: &[Block]) -> Group {
    let has = |group_of: &Group| blocks.iter().any(|block| group(block) == *group_of);
    let first = blocks.iter().min_by_key(|block| (order(block.state).min(2), group(block) as usize));
    chosen.filter(has).or(first.map(group)).unwrap_or(Group::Agents)
}

/// How tall the list of them is.
fn list_height(blocks: &[Block], shown: Group) -> f32 {
    let count = blocks.iter().filter(|block| group(block) == shown).count();
    count.min(MOST_STARTED) as f32 * STARTED
}

fn mark_of(state: BlockState, theme: &Theme) -> AnyElement {
    match state {
        BlockState::Working => ui::working("block", theme).into_any_element(),
        BlockState::Open => div().into_any_element(),
        state => {
            let color = match state {
                BlockState::Waiting => theme.working,
                BlockState::Failed => theme.removed,
                _ => theme.added,
            };
            ui::dot(color).into_any_element()
        }
    }
}

/// One small line that says how all stand that was started in a chat.
pub fn pill(blocks: &[Block], theme: &Theme) -> Option<gpui::Stateful<gpui::Div>> {
    let first = blocks.iter().map(|block| block.state).min_by_key(|state| order(*state))?;
    let (says, bright) = (summary(blocks), theme.text);
    let line = div()
        .id("started")
        .flex_none()
        .h(px(HEAD))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(7.))
        .glass(Glass::Card, HEAD / 2., theme)
        .text_size(ui::words(12.))
        .text_color(theme.soft)
        .reachable(theme)
        .aria_label(says.clone())
        .cursor_pointer()
        .hover(move |s| s.text_color(bright))
        .child(mark_of(first, theme))
        .child(says)
        .child(ui::icon("up", theme).size(px(10.)).text_color(theme.faint));
    Some(line)
}

impl Workspace {
    /// Where that cannot be done, the program of the system for it opens.
    pub fn play_song(
        &mut self,
        transcript: &gpui::Entity<Transcript>,
        key: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gate) = self.gate() else { return self.show_toast("Your computer cannot be reached".into(), cx) };
        let address = gate.address(path, &[]);
        if !transcript.update(cx, |transcript, cx| transcript.play_song(key.to_owned(), &address, cx)) {
            self.look_at_file(path, None, false, window, cx);
        }
    }

    fn branched(&mut self, cx: &mut Context<Self>, branch: impl FnOnce(&mut Replica) -> Vec<Change>) {
        self.stash_draft(cx);
        self.replica(cx, branch);
        self.flush(cx);
        if let Some(composer) = &self.composer {
            composer.set_text("");
        }
        self.show_toast("A branch: the original chat stays as it is".into(), cx);
    }

    /// Goes on with all of a chat of the list in a new one.
    pub fn branch_chat(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.page = Page::Chat;
        self.drop_attachments(cx);
        self.branched(cx, |r| r.branch_chat(sid));
        self.focus_main(window, cx);
    }

    pub fn transcript_asked(&mut self, asked: &Asked, window: &mut Window, cx: &mut Context<Self>) {
        match asked {
            // Copying keeps the keyboard where it is, so that it can be done again.
            Asked::Larger => return cx.notify(),
            Asked::Copied => return self.show_toast("Copied".into(), cx),
            Asked::Continue => self.send("Continue", window, cx),
            Asked::Branch(message) => {
                self.branched(cx, |r| r.branch(message, false));
            }
            Asked::Back(message) => {
                self.replica(cx, |r| {
                    r.ask_back(message);
                    Vec::new()
                });
                return self.flush(cx);
            }
            Asked::Menu(message, at) => {
                self.message_menu = Some((message.clone(), *at));
                return cx.notify();
            }
            Asked::File(path) => self.open_path(path, window, cx),
            Asked::Save(path) => return self.save_copy(path, cx),
            Asked::Play { key, path } => {
                let transcript = self.transcript.clone();
                return self.play_song(&transcript, key, path, window, cx);
            }
            Asked::Agent(sid) => return self.open_helper(sid, window, cx),
            Asked::Edit(message) => {
                let messages = &self.transcript.read(cx).replica.messages;
                let Some(text) = messages.iter().find(|m| m.id == *message).map(|m| m.text.clone()) else { return };
                self.editing = Some(message.clone());
                self.undoes_files = false;
                // Whether there are files to go back with it.
                self.replica(cx, |r| {
                    r.ask_back(message);
                    Vec::new()
                });
                self.flush(cx);
                if let Some(composer) = &self.composer {
                    composer.set_text(&text);
                }
            }
        }
        self.focus_main(window, cx);
        cx.notify();
    }

    /// What can be done with a message.
    pub fn render_message_menu(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (message, at) = self.message_menu.clone()?;
        let item = |icon: &'static str, label: &'static str, asked: Asked| {
            div()
                .id(label)
                .reachable(&theme)
                .aria_label(label)
                .px_3()
                .h(ui::row(30.))
                .flex()
                .items_center()
                .gap(px(9.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |s| s.bg(theme.active))
                .child(ui::icon(icon, &theme).size(px(13.)))
                .child(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.message_menu = None;
                    this.transcript_asked(&asked, window, cx);
                    cx.notify();
                }))
        };
        let messages = &self.transcript.read(cx).replica.messages;
        let text = messages.iter().find(|one| one.id == message)?.text.clone();
        let size = window.viewport_size();
        let (width, height) = (230., 4. * 30. + 8.);
        let left = f32::from(at.x).min(f32::from(size.width) - width - 8.).max(8.);
        let top = f32::from(at.y).min(f32::from(size.height) - height - 8.).max(8.);
        let menu = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .p_1()
            .occlude()
            .glass(Glass::Menu, 12., &theme)
            .text_size(ui::words(13.))
            .text_color(theme.text)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.message_menu = None;
                cx.notify();
            }))
            .child(item("edit", "Edit and send again", Asked::Edit(message.clone())))
            .child(item("undo", "Go back to here…", Asked::Back(message.clone())))
            .child(item("fork", "Branch into a new chat", Asked::Branch(message)))
            .child(item("copy", "Copy", Asked::Copied).on_click(move |_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.clone()));
            }));
        Some(crate::motion::opens("message-menu", menu))
    }

    pub fn stop_editing(&mut self, cx: &mut Context<Self>) {
        self.transcript.update(cx, |t, _| t.replica.going = None);
        if self.editing.take().is_some()
            && let Some(composer) = &self.composer
        {
            composer.set_text("");
        }
        cx.notify();
    }

    /// Takes a waiting message back into the composer.
    fn edit_queued(&mut self, queued: &Queued, window: &mut Window, cx: &mut Context<Self>) {
        self.command("unqueue", json!({"message": queued.id}), cx);
        if let Some(composer) = &self.composer {
            let typed = composer.text();
            let gap = if typed.trim().is_empty() { "" } else { "\n" };
            composer.set_text(&format!("{}{gap}{typed}", queued.text));
        }
        self.focus_main(window, cx);
    }

    /// How tall [`Self::render_waiting`] is.
    pub fn waiting_height(&self, cx: &Context<Self>) -> f32 {
        let replica = &self.transcript.read(cx).replica;
        let queue = replica.meta.queue.len();
        let blocks = replica.blocks();
        let started = match blocks.len() {
            0 => 0.,
            _ if self.all_blocks => TABS + list_height(&blocks, group_shown(self.started_tab, &blocks)) + 4. + 6.,
            _ => HEAD + 6.,
        };
        let waits = match queue {
            0 => 0.,
            _ if self.all_queued => HEAD + queue.min(MOST) as f32 * STARTED + 4. + 6.,
            _ => HEAD + 6.,
        };
        let rows = usize::from(self.editing.is_some()) + usize::from(replica.meta.undone.is_some());
        let asks = replica.going.as_ref().filter(|_| self.editing.is_none());
        started
            + waits
            + rows as f32 * ROW
            + asks.map_or(0., |going| GOING + if going.left.is_empty() { 0. } else { 19. })
    }

    pub fn render_waiting(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let meta = &self.transcript.read(cx).replica.meta;
        let (queue, busy) = (meta.queue.clone(), meta.busy);
        let mut blocks = self.transcript.read(cx).replica.blocks();
        // Agents, and below them commands and whatever else runs.
        blocks.sort_by_key(|block| (block.kind != BlockKind::Chat, order(block.state)));
        let replica = &self.transcript.read(cx).replica;
        let asks = replica.going.is_some() && self.editing.is_none();
        let undone = replica.meta.undone;
        if queue.is_empty() && blocks.is_empty() && self.editing.is_none() && !asks && undone.is_none() {
            return None;
        }
        let strip = |id: SharedString| {
            div()
                .id(id)
                .group("waiting")
                .h(px(ROW - 6.))
                .pl(px(12.))
                .pr(px(5.))
                .flex()
                .items_center()
                .gap(px(8.))
                .glass(Glass::Card, 11., &theme)
                .text_size(ui::words(12.5))
                .text_color(theme.soft)
        };
        let going = self.transcript.read(cx).replica.going.clone();
        let changed = going.as_ref().map_or(0, |going| going.files.len());
        let editing = self.editing.is_some().then(|| {
            strip("editing".into())
                .child(ui::icon("edit", &theme).size(px(13.)))
                .child(div().flex_1().min_w_0().truncate().child(tr("The replies after it are put aside")))
                .children((changed > 0).then(|| {
                    let on = self.undoes_files;
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(tr(format!("Also undo {changed} file{}", if changed == 1 { "" } else { "s" })))
                        .child(ui::toggle("undoes-files", on, &theme).aria_label("Files go back as well").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.undoes_files = !this.undoes_files;
                                cx.notify();
                            }),
                        ))
                }))
                .child(
                    ui::icon_button("stop-editing", "close", &theme)
                        .size(px(22.))
                        .on_click(cx.listener(|this, _, _, cx| this.stop_editing(cx))),
                )
        });
        let undone = undone.map(|undone| {
            strip("undone".into())
                .child(ui::icon("undo", &theme).size(px(13.)).text_color(theme.faint))
                .child(div().flex_1().min_w_0().truncate().child(undone.says()))
                .child(
                    ui::button("bring-back", "Bring back", &theme)
                        .h(ui::row(24.))
                        .on_click(cx.listener(|this, _, _, cx| this.command("bring_back", json!({}), cx))),
                )
        });
        let asks = going.filter(|_| self.editing.is_none()).map(|going| {
            let goes = |id: &'static str, label: &'static str, chat: bool, files: bool| {
                let message = going.message.clone();
                let button = if chat && (files || going.files.is_empty()) { ui::primary } else { ui::button };
                button(id, label, &theme).on_click(cx.listener(move |this, _, _, cx| {
                    this.replica(cx, |r| {
                        r.go_back(&message, chat, files);
                        Vec::new()
                    });
                    this.flush(cx);
                }))
            };
            let buttons = match going.files.is_empty() {
                true => vec![goes("back-chat", "Go back", true, false)],
                false => vec![
                    goes("back-both", "Chat and files", true, true),
                    goes("back-chat", "Only the chat", true, false),
                    goes("back-files", "Only the files", false, true),
                ],
            };
            let height = GOING - 6. + if going.left.is_empty() { 0. } else { 19. };
            let line = |text: String, color| div().h(px(19.)).truncate().text_color(color).child(text);
            div()
                .id("going")
                .h(px(height))
                .px(px(14.))
                .py(px(12.))
                .flex()
                .flex_col()
                .glass(Glass::Card, 14., &theme)
                .text_size(ui::words(12.5))
                .text_color(theme.text)
                .child(line("Go back to here?".into(), theme.text).font_weight(FontWeight::SEMIBOLD))
                .child(line(going.says(), theme.muted))
                .children(going.stays().map(|stays| line(stays, theme.faint)))
                .child(div().mt(px(9.)).flex().gap_2().children(buttons).child(
                    ui::button("back-not", "Cancel", &theme).on_click(cx.listener(|this, _, _, cx| {
                        this.transcript.update(cx, |t, _| t.replica.going = None);
                        cx.notify();
                    })),
                ))
        });
        let is_open = self.all_blocks;
        let shown = group_shown(self.started_tab, &blocks);
        let height = list_height(&blocks, shown);
        let closed = pill(&blocks, &theme).filter(|_| !is_open);
        let tabs = GROUPS.iter().map(|(one, name)| {
            let of = blocks.iter().filter(|block| group(block) == *one);
            let first = of.clone().map(|block| block.state).min_by_key(|state| order(*state));
            (*one, *name, of.count(), first)
        });
        let tabs: Vec<_> = tabs.filter(|(_, _, count, _)| *count > 0).collect();
        let of_shown: Vec<_> = blocks.iter().filter(|block| group(block) == shown).cloned().collect();
        let says = summary(&of_shown);
        let mark_of = move |state: BlockState| mark_of(state, &theme);
        let blocks = of_shown.into_iter().filter(|_| is_open).map(|block| {
            let runs = block.runs();
            let kind = block.kind;
            let is_chat = kind == BlockKind::Chat;
            let (icon, tip) = if runs { ("stop", "Stop it") } else { ("close", "Put it away") };
            let mark = mark_of(block.state);
            let sign = match block.kind {
                BlockKind::Chat => ui::agent_icon(&block.agent, &theme),
                BlockKind::Terminal => ui::icon("terminal", &theme),
                BlockKind::Page => ui::icon("globe", &theme),
                BlockKind::View => ui::icon("puzzle", &theme),
            };
            let detail = block.detail.split_whitespace().collect::<Vec<_>>().join(" ");
            let (opens, ends, keeps) = (block.id.clone(), block.id.clone(), block.id.clone());
            let changes = block.changes.filter(|changes| changes.files > 0);
            let counts = changes.map(|all| crate::changes::counts(all.additions, all.deletions, &theme));
            div()
                .id(SharedString::from(format!("block {}", block.id)))
                .flex_none()
                .h(px(STARTED))
                .pl(px(8.))
                .pr(px(3.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(7.))
                .text_size(ui::words(12.5))
                .reachable(&theme)
                .aria_label(format!("{}. {}", block.title, detail))
                .cursor_pointer()
                .hover(move |s| s.bg(theme.raised))
                .child(sign.size(px(13.)).text_color(theme.muted))
                .child({
                    let title = if is_chat { tidy_title(&block.title) } else { block.title.clone() };
                    let title = div().truncate().text_color(theme.text).child(title);
                    // All the room is its own if there is nothing more to say.
                    if detail.is_empty() { title.flex_1().min_w_0() } else { title.flex_none().max_w(px(260.)) }
                })
                .children(
                    (!detail.is_empty())
                        .then(|| div().flex_1().min_w_0().truncate().text_color(theme.faint).child(detail)),
                )
                .children(block.branch.map(|branch| {
                    let copy = ui::icon("branch", &theme).size(px(12.)).text_color(theme.faint);
                    div()
                        .id(SharedString::from(format!("copy {branch}")))
                        .hint(format!("Works in a copy, on {branch}"))
                        .child(copy)
                }))
                .children(counts.into_iter().flatten())
                .when(block.keeps && changes.is_some(), |d| {
                    d.child(
                        ui::button(SharedString::from(format!("keep {}", block.id)), "Keep", &theme)
                            .h(ui::row(22.))
                            .hint("Merge it into the project. What the others did stays on their branches")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.command("compare_keep", json!({"block": keeps}), cx);
                            })),
                    )
                })
                // Taken from here, it goes to any place of the window.
                .map(|d| {
                    let title = tidy_title(&block.title);
                    match kind {
                        BlockKind::Chat => {
                            let dragged = crate::beside::Dragged { sid: block.id.clone(), title };
                            d.on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                        }
                        BlockKind::Terminal => {
                            let id = crate::blocks::Block::Shell(block.id.clone()).id();
                            let held = crate::panel::Held { id, title, icon: "terminal", others: Vec::new() };
                            d.on_drag(held, |held, _, _, cx| cx.new(|_| held.clone()))
                        }
                        _ => d,
                    }
                })
                .child(mark)
                .child(
                    ui::icon_button(SharedString::from(format!("end {}", block.id)), icon, &theme)
                        .size(px(22.))
                        .rounded(px(6.))
                        .hint(tip)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.command("block_close", json!({"block": ends}), cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, window, cx| match kind {
                    BlockKind::Chat => this.open_helper(&opens, window, cx),
                    BlockKind::Terminal => this.open_terminal(&opens, cx),
                    BlockKind::Page => this.show_page_of_bridge(&opens, window, cx),
                    BlockKind::View => this.show_view(&opens, window, cx),
                }))
        });
        let blocks: Vec<_> = blocks.map(IntoElement::into_any_element).collect();
        // One small line, and all of it behind a click.
        let toggles = cx.listener(|this: &mut Self, _: &gpui::ClickEvent, _, cx| {
            this.all_blocks = !this.all_blocks;
            cx.notify();
        });
        let started = match (closed, is_open && !blocks.is_empty()) {
            (Some(pill), _) => Some(pill.self_start().on_click(toggles).into_any_element()),
            (None, false) => None,
            (None, true) => {
                let tabs = tabs.into_iter().map(|(one, name, count, first)| {
                    let is_shown = one == shown;
                    // What needs the user or failed says so, also behind another tab.
                    let mark = first.filter(|state| matches!(state, BlockState::Waiting | BlockState::Failed));
                    div()
                        .id(name)
                        .reachable(&theme)
                        .aria_label(format!("{name}, {count}"))
                        .flex_none()
                        .h(ui::row(24.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .text_color(if is_shown { theme.text } else { theme.muted })
                        .when(is_shown, |d| {
                            d.relative().child(ui::chosen_here("started")).font_weight(FontWeight::MEDIUM)
                        })
                        .hover(move |s| s.text_color(theme.text))
                        .child(tr(name))
                        .child(div().font_weight(FontWeight::NORMAL).text_color(theme.faint).child(count.to_string()))
                        .children(mark.map(mark_of))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.started_tab = Some(one);
                            cx.notify();
                        }))
                });
                let tabs: Vec<_> = tabs.collect();
                let head = div()
                    .id("started")
                    .flex_none()
                    .h(px(TABS))
                    .pl(px(6.))
                    .pr(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .text_size(ui::words(12.))
                    .cursor_pointer()
                    .child(
                        div()
                            .relative()
                            .flex()
                            .gap(px(3.))
                            .child(ui::gliding("started", Glass::Row, 7., &theme))
                            .children(tabs),
                    )
                    .child(
                        div().flex_1().min_w_0().px(px(6.)).text_right().truncate().text_color(theme.faint).child(says),
                    )
                    .child(ui::icon("down", &theme).size(px(10.)).text_color(theme.faint))
                    .on_click(toggles);
                let list = div().id("started-list").h(px(height)).px(px(4.)).flex().flex_col().overflow_y_scroll();
                let card = div().pb(px(4.)).flex().flex_col().glass(Glass::Card, 12., &theme);
                Some(card.child(head).child(list.children(blocks)).into_any_element())
            }
        };
        let count = queue.len();
        let line = |queued: &Queued| {
            let text = queued.text.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() { "Files".to_owned() } else { text }
        };
        let says = match &queue[..] {
            [] => None,
            _ if self.all_queued => Some("Sent when it is done".to_owned()),
            [one] => Some(format!("Waiting: {}", line(one))),
            _ => Some(format!("{count} messages waiting")),
        };
        let shows = self.all_queued;
        let rows = queue.into_iter().filter(|_| shows).map(|queued| {
            let word = |name: &'static str, label: &'static str, tip: &'static str| {
                div()
                    .id(SharedString::from(format!("{name} {}", queued.id)))
                    .reachable(&theme)
                    .aria_label(label)
                    .flex_none()
                    .h(ui::row(22.))
                    .px(px(7.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_color(theme.muted)
                    .hover(move |s| s.bg(theme.hover).text_color(theme.text))
                    .hint(tip)
                    .child(label)
            };
            let [sends, removes, beside, copied] = [(); 4].map(|()| queued.id.clone());
            let edits = queued.clone();
            let files = match queued.attachments {
                0 => None,
                1 => Some("1 file".to_owned()),
                count => Some(format!("{count} files")),
            };
            // Held after a stop, so there is nothing to steer.
            let (send, tip) = match busy {
                true => ("Steer", "The agent reads it now, after the step it is on"),
                false => ("Send", "Send it now"),
            };
            div()
                .id(SharedString::from(format!("queued {}", queued.id)))
                .group("waiting")
                .flex_none()
                .h(px(STARTED))
                .pl(px(8.))
                .pr(px(3.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(7.))
                .text_size(ui::words(12.5))
                .hover(move |s| s.bg(theme.raised))
                .child(div().flex_1().min_w_0().truncate().text_color(theme.text).child(line(&queued)))
                .children(files.map(|files| div().flex_none().text_color(theme.faint).child(files)))
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .invisible()
                        .group_hover("waiting", |s| s.visible())
                        .child(word("beside", "Another agent", "It does this now, beside this one").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.command("start_beside", json!({"message": beside}), cx);
                            }),
                        ))
                        .child(
                            word("copy", "In a copy", "Another agent does this now, in its own copy of the project")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.command("start_beside", json!({"message": copied, "copy": true}), cx);
                                })),
                        )
                        .child(
                            word("edit", "Edit", "Back into the message box")
                                .on_click(cx.listener(move |this, _, window, cx| this.edit_queued(&edits, window, cx))),
                        )
                        .child(word("remove", "Remove", "It is not sent").on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.command("unqueue", json!({"message": removes}), cx);
                            },
                        ))),
                )
                .child(word("send", send, tip).text_color(theme.text).on_click(cx.listener(move |this, _, _, cx| {
                    this.command("send_queued", json!({"message": sends}), cx);
                })))
        });
        let rows: Vec<_> = rows.collect();
        let waits = says.map(|says| {
            let head = div()
                .id("queue")
                .flex_none()
                .h(px(HEAD))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(ui::words(12.))
                .text_color(theme.soft)
                .reachable(&theme)
                .aria_label(says.clone())
                .cursor_pointer()
                .hover(move |s| s.text_color(theme.text))
                .child(ui::icon("clock", &theme).size(px(12.)).text_color(theme.faint))
                .child(div().min_w_0().truncate().when(shows, |d| d.flex_1()).child(says))
                .child(ui::icon(if shows { "down" } else { "up" }, &theme).size(px(10.)).text_color(theme.faint))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.all_queued = !this.all_queued;
                    cx.notify();
                }));
            let height = count.min(MOST) as f32 * STARTED;
            let list = shows.then(|| {
                div().id("queue-list").h(px(height)).px(px(4.)).flex().flex_col().overflow_y_scroll().children(rows)
            });
            div()
                .max_w_full()
                .when(!shows, |d| d.self_start())
                .when(shows, |d| d.pb(px(4.)))
                .flex()
                .flex_col()
                .glass(Glass::Card, if shows { 12. } else { HEAD / 2. }, &theme)
                .child(head)
                .children(list)
        });
        Some(
            div()
                .occlude()
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(started)
                .children(waits)
                .children(undone)
                .children(asks)
                .children(editing)
                .with_animation("waiting", motion::fade(), |d, t| d.opacity(t))
                .into_any_element(),
        )
    }

    // --- the meter ---

    /// How full the context is; more of it on a click.
    pub fn render_usage_button(&self, theme: Theme, cx: &Context<Self>) -> Option<AnyElement> {
        let share = share(self.transcript.read(cx).replica.meta.usage?)?;
        let color = if share >= TIGHT { theme.working } else { theme.muted };
        let is_open = self.usage_open;
        Some(
            div()
                .id("usage")
                .flex_none()
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .when(is_open, |d| d.glass(Glass::Chosen, 9., &theme))
                .hover(move |s| s.bg(theme.hover))
                .hint(format!("Context {}% full", (share * 100.).round()))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.usage_open = !this.usage_open;
                    cx.notify();
                }))
                .child(ring(share, 14., theme.hairline, color))
                .into_any_element(),
        )
    }

    pub fn render_usage(&self, theme: Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.usage_open {
            return None;
        }
        let replica = &self.transcript.read(cx).replica;
        let usage = replica.meta.usage?;
        let share = share(usage)?;
        let busy = replica.meta.busy;
        let color = if share >= TIGHT { theme.working } else { theme.accent };
        let line = |label: &str, value: String| line_of(label, value, &theme);
        let left = 1. - share;
        let now = chrono::Utc::now().timestamp_millis();
        let limits = replica.meta.limits.iter().map(|limit| {
            let color = if limit.used >= TIGHT { theme.working } else { theme.accent };
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(line_of(&limit.name, format!("{}% used", (limit.used * 100.).round()), &theme))
                .child(bar(limit.used, color, &theme))
                .children(limit.starts_over(now).map(|when| {
                    div().text_size(ui::words(11.5)).text_color(theme.faint).child(crate::palette::capitalized(&when))
                }))
        });
        let limits: Vec<_> = limits.collect();
        let own = replica.current_agent().map_or("", |agent| &agent.id);
        let others = replica.plans.iter().filter(|plan| plan.agent != own);
        let others: Vec<_> = others.filter_map(|plan| Some(line_of(&plan.name, plan.left(now)?, &theme))).collect();
        let month = (replica.month > 0.).then(|| line_of("All chats, 30 days", dollars(replica.month), &theme));
        let agent = replica.current_agent().map_or("the agent", |agent| &agent.name).to_owned();
        Some(
            div()
                .id("usage-card")
                .absolute()
                .top(px(40.))
                .right(px(10.))
                .w(px(248.))
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(9.))
                .occlude()
                .glass(Glass::Menu, 14., &theme)
                .text_size(ui::words(12.5))
                .text_color(theme.text)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.usage_open = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(ui::words(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text)
                        .child(tr("Context")),
                )
                .child(bar(share, color, &theme))
                .child(line("Used", format!("{} of {}", thousands(usage.used), thousands(usage.size))))
                .child(line("Left", format!("{}%", (left * 100.).round())))
                .children(usage.cost.filter(|cost| *cost > 0.).map(|cost| line("Cost", dollars(cost))))
                .child(div().h(px(1.)).bg(theme.hairline))
                .child(div().text_size(ui::words(13.)).font_weight(FontWeight::MEDIUM).child(tr("Your plan")))
                .when(limits.is_empty(), |d| {
                    d.child(div().text_color(theme.muted).child(tr(format!("{agent} does not say how much is left"))))
                })
                .children(limits)
                .when(!others.is_empty() || month.is_some(), |d| {
                    d.child(div().h(px(1.)).bg(theme.hairline)).children(others).children(month)
                })
                .child(
                    ui::button("compact", "Compact", &theme)
                        .mt(px(2.))
                        .justify_center()
                        .when(busy, |d| d.opacity(0.5))
                        .hint("Sums the conversation up to make room")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.usage_open = false;
                            this.command("compact", Value::Null, cx);
                        })),
                )
                .map(|card| crate::motion::opens("usage-in", card)),
        )
    }
}

fn line_of(label: &str, value: String, theme: &Theme) -> gpui::Div {
    div()
        .flex()
        .justify_between()
        .child(div().text_color(theme.muted).child(label.to_owned()))
        .child(div().text_color(theme.text).child(value))
}

fn bar(share: f32, color: gpui::Hsla, theme: &Theme) -> gpui::Div {
    let full = div().h_full().w(gpui::relative(share.clamp(0.015, 1.))).rounded_full().bg(color);
    div().h(px(5.)).w_full().rounded_full().bg(theme.active).child(full)
}

fn share(usage: Usage) -> Option<f32> {
    let (used, size) = (usage.used?, usage.size.filter(|size| *size > 0)?);
    Some((used as f32 / size as f32).min(1.))
}

/// 24_101 is "24k".
fn thousands(tokens: Option<u64>) -> String {
    match tokens.unwrap_or(0) {
        tokens @ 0..1_000 => tokens.to_string(),
        tokens @ 1_000..1_000_000 => format!("{}k", (tokens as f64 / 1_000.).round()),
        tokens => format!("{:.1}M", tokens as f64 / 1_000_000.).replace(".0M", "M"),
    }
}

fn dollars(cost: f64) -> String {
    if cost < 0.01 { "under $0.01".into() } else { format!("${cost:.2}") }
}

/// A circle filled clockwise from the top.
fn ring(share: f32, size: f32, track: gpui::Hsla, color: gpui::Hsla) -> impl IntoElement {
    const WIDTH: f32 = 2.;
    let arc = move |share: f32| {
        let radius = (size - WIDTH) / 2.;
        let steps = (48. * share).ceil().max(2.) as usize;
        (0..=steps).map(move |step| {
            let angle = std::f32::consts::TAU * share * step as f32 / steps as f32;
            (size / 2. + radius * angle.sin(), size / 2. - radius * angle.cos())
        })
    };
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            for (share, color) in [(1., track), (share.max(0.03), color)] {
                let mut path = PathBuilder::stroke(px(WIDTH));
                for (ix, (x, y)) in arc(share).enumerate() {
                    let at = bounds.origin + point(px(x), px(y));
                    if ix == 0 { path.move_to(at) } else { path.line_to(at) }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            }
        },
    )
    .size(px(size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short() {
        assert_eq!(
            [Some(950), Some(24_101), Some(200_000), Some(1_048_576), None].map(thousands),
            ["950", "24k", "200k", "1M", "0"]
        );
        assert_eq!((dollars(0.004), dollars(1.239)), ("under $0.01".into(), "$1.24".into()));
    }

    #[test]
    fn nothing_is_measured_without_both_numbers() {
        assert_eq!(share(Usage { used: Some(5), size: None, cost: None }), None);
        assert_eq!(share(Usage { used: Some(5), size: Some(10), cost: None }), Some(0.5));
    }
}
