//! What each kind of block can do, where the block is: a menu at its name, and a
//! quiet line at its foot with the keys that work in it.

use gpui::{AnyElement, Context, Pixels, Point, Window, div, prelude::*, px};
use serde_json::json;

use crate::blocks::Block;
use crate::glass::{Glass, Material as _};
use crate::keys::{self, BlockAction};
use crate::palette::Kind;
use crate::panel::Tool;
use crate::prefs::Prefs;
use crate::theme::Theme;
use crate::workspace::Workspace;

/// How tall the line at the foot is.
pub const FOOT: f32 = 22.;

/// The actions of a kind itself, by the names they have everywhere.
fn own(block: &Block) -> &'static [&'static str] {
    match block {
        Block::Shell(_) | Block::Tool(Tool::Terminal) => {
            &["find", "copy-mode", "clear-terminal", "split-right", "split-down", "type-in-all", "reset-terminal"]
        }
        Block::Page(_) | Block::Tool(Tool::Browser) => &["new-tab", "own-logins"],
        Block::Chat(_) => &["find", "composer", "stop", "model", "rename", "compact"],
        Block::Tool(Tool::Files) => &["open-with", "insert-path", "anywhere"],
        Block::Tool(Tool::Changes) => &["issues"],
        _ => &[],
    }
}

/// Those of every block, and what they do to it.
const ALL: [(&str, BlockAction); 10] = [
    ("fill", BlockAction::Fill),
    ("float", BlockAction::Float),
    ("small", BlockAction::Small),
    ("bring-front", BlockAction::Front),
    ("send-back", BlockAction::Back),
    ("to-new-tab", BlockAction::ToNewTab),
    ("to-next-tab", BlockAction::ToNextTab),
    ("to-window", BlockAction::ToWindow),
    ("only", BlockAction::Only),
    ("keep-in-sight", BlockAction::KeepInSight),
];

#[derive(Clone)]
enum Does {
    /// An action of the app, in this block.
    Action(&'static str),
    Layout(BlockAction),
    Rename,
    /// Offers this program with all other blocks from now on.
    Keep,
    Close,
}

impl Workspace {
    fn menu_of(&self, id: &str, cx: &Context<Self>) -> Vec<(String, String, Does)> {
        let Some(block) = Block::parse(id) else { return Vec::new() };
        let prefs = cx.global::<Prefs>();
        let of = |name: &'static str, does: Does| {
            let shortcut = keys::find(name)?;
            Some((crate::lang::tr(shortcut.label).to_string(), shortcut.display(prefs), does))
        };
        let mut all: Vec<_> = own(&block).iter().filter_map(|name| of(name, Does::Action(name))).collect();
        let floats = self.blocks.layout.layer_of(id).is_some();
        let (alone, tabs) = (self.blocks.layout.tab().blocks().len() < 2, self.blocks.layout.tabs().len());
        for (name, action) in ALL {
            let fits = match action {
                BlockAction::Small | BlockAction::Front | BlockAction::Back => floats,
                BlockAction::ToNewTab | BlockAction::Only | BlockAction::Float | BlockAction::Fill => !alone,
                BlockAction::ToNextTab => tabs > 1,
                BlockAction::ToWindow => !matches!(block, Block::There(..)),
                BlockAction::KeepInSight => {
                    matches!(block, Block::Tool(tool) if crate::aside::can_stay(tool)) && self.is_of_several()
                }
                _ => true,
            };
            all.extend(of(name, Does::Layout(action)).filter(|_| fits));
        }
        if matches!(block, Block::Shell(_) | Block::Page(_)) {
            all.push(("Rename…".into(), String::new(), Does::Rename));
        }
        if self.program_of(id, cx).is_some() {
            all.push(("Offer this program as a block".into(), String::new(), Does::Keep));
        }
        all.push(("Close".into(), String::new(), Does::Close));
        all
    }

    /// What a terminal runs, if someone gave it a command that is no kind of its own yet.
    fn program_of(&self, id: &str, cx: &Context<Self>) -> Option<(String, String)> {
        let Some(Block::Shell(shell)) = Block::parse(id) else { return None };
        let replica = &self.transcript.read(cx).replica;
        let shell = replica.terminals.iter().find(|one| one.id == shell)?;
        let job = shell.job.as_ref().filter(|job| job.kind.is_none())?;
        let line = job.command.trim();
        // What only followed something is no command that one could give again.
        let is_line = !line.is_empty() && !line.contains(char::is_control);
        let is_known = replica.plugins.iter().any(|plugin| plugin.terminal.as_deref() == Some(line));
        (is_line && !is_known).then(|| (shell.name.clone().unwrap_or_else(|| line.to_owned()), line.to_owned()))
    }

    fn keep_program(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some((name, line)) = self.program_of(id, cx) else { return };
        // Named after the program, unless the user had a better one.
        let first = line.split_whitespace().next().and_then(|word| word.rsplit(['/', '\\']).next()).unwrap_or(&line);
        let name = if name == line { first.to_owned() } else { name };
        let made = json!({"type": "plugin_new", "name": name, "terminal": line});
        self.request(made, cx);
        let words = format!("{name} is offered at + from now on, once you allow it there");
        self.show_toast(words, cx);
    }

    pub fn show_block_menu(&mut self, id: String, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.block_menu = Some((id, at));
        cx.notify();
    }

    fn do_in_block(&mut self, id: &str, does: &Does, window: &mut Window, cx: &mut Context<Self>) {
        self.block_menu = None;
        match does {
            Does::Layout(action) => self.act_on(id.to_owned(), *action, window, cx),
            Does::Rename => {
                let bare = id.split_once(':').map_or(id, |(_, bare)| bare).to_owned();
                self.show_palette(Kind::RenameTerminal(bare), window, cx);
            }
            Does::Keep => self.keep_program(id, cx),
            Does::Close => self.close_block(id, window, cx),
            Does::Action(name) => {
                self.go_to_block(id, window, cx);
                // Once it has the keyboard, as by its key.
                if let Some(shortcut) = keys::find(name) {
                    let action = (shortcut.action)();
                    window.on_next_frame(move |window, _| {
                        window.on_next_frame(move |window, cx| window.dispatch_action(action, cx));
                    });
                }
            }
        }
        cx.notify();
    }

    pub fn render_block_menu(&self, theme: Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (id, at) = self.block_menu.clone()?;
        let items = self.menu_of(&id, cx);
        let (width, height) = (290., items.len() as f32 * 28. + 8.);
        let size = window.viewport_size();
        let left = f32::from(at.x).min(f32::from(size.width) - width - 8.).max(8.);
        let top = f32::from(at.y).min(f32::from(size.height) - height - 8.).max(8.);
        let items = items.into_iter().enumerate().map(|(ix, (label, key, does))| {
            let id = id.clone();
            div()
                .id(("block-menu", ix))
                .px(px(9.))
                .h(crate::ui::row(28.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |s| s.bg(theme.active))
                .child(div().flex_1().min_w_0().truncate().child(label))
                .child(div().flex_none().text_size(crate::ui::words(12.)).text_color(theme.faint).child(key))
                .on_click(cx.listener(move |this, _, window, cx| this.do_in_block(&id, &does, window, cx)))
        });
        let menu = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .p_1()
            .occlude()
            .glass(Glass::Menu, 12., &theme)
            .text_size(crate::ui::words(13.))
            .text_color(theme.text)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.block_menu = None;
                cx.notify();
            }));
        Some(crate::motion::opens(gpui::ElementId::Name(format!("menu {id}").into()), menu.children(items)))
    }

    /// The keys that work in a block, as far as there is room. Only said in the one in use, but
    /// the room is always there, so that nothing in it moves.
    pub fn render_foot(
        &self,
        id: &str,
        is_used: bool,
        width: f32,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let prefs = cx.global::<Prefs>();
        // A chat has its message box there.
        let block = Block::parse(id).filter(|block| prefs.shows_keys && !matches!(block, Block::Chat(_)))?;
        let more = ["fill", "chat-left", "chat-right", "anywhere"];
        let all = own(&block).iter().chain(&more).filter_map(|name| {
            let shortcut = keys::find(name)?;
            Some((shortcut.display(prefs), crate::lang::tr(shortcut.label))).filter(|(key, _)| !key.is_empty())
        });
        let mut room = width - 20.;
        let all: Vec<_> = all
            .take_while(|(key, label)| {
                room -= (key.chars().count() + label.chars().count()) as f32 * 6.2 + 26.;
                room > 0.
            })
            .collect();
        let line = div().flex_none().h(px(FOOT)).px(px(10.)).flex().items_center().gap(px(16.)).overflow_hidden();
        let line =
            line.text_size(crate::ui::words(11.)).text_color(theme.faint).border_t_1().border_color(theme.hairline);
        let keys = all.into_iter().filter(|_| is_used).map(|(key, label)| {
            div().flex_none().flex().gap(px(6.)).child(div().text_color(theme.muted).child(key)).child(label)
        });
        Some(line.children(keys).into_any_element())
    }

    /// What a block is called from now on, by the user.
    pub fn rename_block(&mut self, id: &str, name: &str, cx: &mut Context<Self>) {
        let is_shell = self.transcript.read(cx).replica.terminals.iter().any(|shell| shell.id == id);
        // Without a name, a terminal is numbered again.
        let rename = match is_shell {
            true => json!({"type": "terminal_rename", "terminal": id, "name": name}),
            false => json!({"type": "rename", "block": id, "name": name}),
        };
        self.request(rename, cx);
    }

    /// Blocks that run in this project and are nowhere to be seen, with what they are called.
    pub fn unseen(&self, cx: &gpui::App) -> Vec<tive_core::board::Card> {
        let replica = &self.transcript.read(cx).replica;
        let Some(folder) = replica.meta.cwd.clone() else { return Vec::new() };
        let home = self.columns.iter().find(|column| column.id == self.home);
        let board = home.map(|home| &home.transcript.read(cx).replica.board);
        let cards = board.into_iter().flat_map(|board| board.of(&folder));
        let is_unseen = |card: &&tive_core::board::Card| {
            matches!(&*card.kind, "terminal" | "view" | "page" | "forward" | "copy")
                && !self.blocks.layout.has(&card.place)
        };
        cards.filter(is_unseen).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_menu_offers_is_there() {
        let kinds = [Tool::Changes, Tool::Files, Tool::Browser, Tool::Terminal, Tool::Plugins].map(Block::Tool);
        for name in kinds.iter().chain(&[Block::Chat(1)]).flat_map(own).chain(ALL.iter().map(|(name, _)| name)) {
            assert!(keys::find(name).is_some(), "{name}");
        }
    }
}
