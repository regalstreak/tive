//! The chat transcript: a virtualised list of messages with text selection
//! across them.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, Entity, FocusHandle, FollowMode, FontStyle, FontWeight,
    HighlightStyle, InteractiveText, IntoElement, KeyDownEvent, ListAlignment, ListState, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, RenderImage, SharedString, StrikethroughStyle, StyledText,
    Subscription, TextLayout, UnderlineStyle, Window, combine_highlights, div, img, list, prelude::*, px,
};
use serde_json::json;
use tive_core::markdown::{self, Block, Marker, Rich, picture_id};
use tive_core::replica::{Change, Replica};
use tive_core::stream::{Live, Stream, seconds};
use tive_proto::Role;

use crate::dragging::{self, DraggedText};
use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::keys::{Copy, SelectAll};
use crate::lang::tr;
use crate::motion::{self, Glide};
use crate::parts::DraggedFile;
use crate::prefs::Prefs;
use crate::theme::{COLUMN, MONO, Theme};
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::waiting::Asked;

/// Identifies one run of selectable text: message index, then position in it.
type Fragment = (usize, usize);

#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Caret {
    fragment: Fragment,
    offset: usize,
}

#[derive(Clone, Copy)]
struct Selection {
    anchor: Caret,
    head: Caret,
}

enum Picture {
    OnTheWay,
    Here(Arc<RenderImage>),
    /// Its file is gone, or damaged.
    Missing,
}

struct Painted {
    fragment: Fragment,
    layout: TextLayout,
}

pub struct Transcript {
    pub replica: Replica,
    /// Parsed markdown by message id, filled as messages scroll into view.
    blocks: HashMap<String, Arc<Vec<Block>>>,
    /// The answer being written, and how high it is by now.
    live: Option<Live>,
    rises: Rc<RefCell<Glide>>,
    /// Where the parts of that answer were drawn, so that those out of sight need not be.
    parts: Rc<RefCell<Parts>>,
    /// What of the list is in sight, as of this frame.
    sight: Sight,
    /// Something other than its messages changed, which the sidebar may show.
    pub news: bool,
    /// Shows a file as a page, not a chat: there is nobody to ask or answer.
    is_page: bool,
    /// Whether the next step of what is being written is on its way.
    ticking: bool,
    /// The system saves power.
    is_calm: bool,
    /// When it was last given more words, in the seconds of its stream.
    stepped: f64,
    /// What of the answer being drawn is still fading in, by its part.
    fresh: HashMap<Fragment, Vec<(Range<usize>, HighlightStyle)>>,
    /// Of the list, which cannot be asked while it draws.
    width: Pixels,
    /// Turns of a mouse wheel that are still to be seen.
    wheel: Rc<RefCell<Wheel>>,
    expanded: HashSet<String>,
    pub list: ListState,
    /// Marked wherever it is said.
    pub finding: String,
    selection: Option<Selection>,
    /// The mouse is over what is selected: this is what it would take along.
    lifts: Option<String>,
    /// It was pressed there, and nobody knows yet whether it is dragged.
    holds: bool,
    selecting: bool,
    painted: Rc<RefCell<Vec<Painted>>>,
    focus: FocusHandle,
    pub bottom_inset: Pixels,
    /// Pictures in the open chat by attachment id.
    images: HashMap<String, Picture>,
    pub songs: crate::songs::Songs,
    /// One that is looked at over all else, see `large.rs`.
    pub large: Option<crate::large::Large>,
    /// Where to type when the agent asks for text, with the question's id.
    answer: Option<(String, Entity<TextInput>, Subscription)>,
    /// The stretch of activity looked at last; drawing asks for every row of it.
    run: RefCell<Range<usize>>,
    /// When the agent started working.
    working_since: Option<Instant>,
}

impl gpui::EventEmitter<Asked> for Transcript {}

impl Transcript {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Bottom, px(600.));
        list.set_follow_mode(FollowMode::Tail);
        Self {
            replica: {
                let (name, mut replica) = (crate::computers::own_name(), Replica::following());
                replica.introduce(&format!("computer {name}"), &name, "computer", &["show", "open", "tell"]);
                replica
            },
            blocks: HashMap::new(),
            live: None,
            rises: Rc::default(),
            parts: Rc::default(),
            sight: Sight::default(),
            news: false,
            is_page: false,
            ticking: false,
            is_calm: false,
            stepped: 0.,
            fresh: HashMap::new(),
            width: px(0.),
            wheel: Rc::default(),
            expanded: HashSet::new(),
            list,
            finding: String::new(),
            selection: None,
            lifts: None,
            holds: false,
            selecting: false,
            painted: Rc::default(),
            focus: cx.focus_handle(),
            bottom_inset: px(0.),
            images: HashMap::new(),
            songs: Default::default(),
            large: None,
            answer: None,
            run: RefCell::default(),
            working_since: None,
        }
    }

    /// A file that is written to be read as a page, such as a README.
    pub fn page(text: String, cx: &mut Context<Self>) -> Self {
        let mut this = Self::new(cx);
        this.is_page = true;
        // It begins at the top, however short it is.
        this.list = ListState::new(0, ListAlignment::Top, px(600.));
        this.set_page(text, cx);
        this
    }

    pub fn set_page(&mut self, text: String, cx: &mut Context<Self>) {
        let mut message = tive_proto::ChatMessage::new("page", Role::Assistant);
        message.text = text;
        self.replica.messages = vec![message];
        self.blocks.clear();
        self.selection = None;
        let top = self.list.logical_scroll_top();
        let is_first = self.list.item_count() == 0;
        self.list.reset(self.tail() + 1);
        self.list.set_follow_mode(FollowMode::Normal);
        self.list.scroll_to(if is_first { gpui::ListOffset { item_ix: 0, offset_in_item: px(0.) } } else { top });
        cx.notify();
    }

    /// The list also holds a last row, after the messages: what the agent is
    /// doing or asking, clear of the composer.
    fn tail(&self) -> usize {
        self.replica.messages.len()
    }

    pub fn set_bottom_inset(&mut self, inset: Pixels) {
        if self.bottom_inset != inset {
            self.bottom_inset = inset;
            self.remeasure_tail();
        }
    }

    fn remeasure_tail(&self) {
        let tail = self.tail();
        if self.list.item_count() > tail {
            self.list.remeasure_items(tail..tail + 1);
        }
    }

    /// Runs something against the replica and redraws what it changed.
    pub fn update(&mut self, change: impl FnOnce(&mut Replica) -> Vec<Change>, cx: &mut Context<Self>) -> Vec<Change> {
        let changes = change(&mut self.replica);
        self.run.take();
        use Change::{Blob, Inserted, Removed, Updated};
        self.news |= changes.iter().any(|c| !matches!(c, Inserted { .. } | Updated(_) | Removed(_) | Blob { .. }));
        for change in &changes {
            match change {
                Change::Reset => {
                    self.blocks.clear();
                    self.live = None;
                    self.expanded.clear();
                    // Nothing else would ever free them.
                    for (_, picture) in self.images.drain() {
                        if let Picture::Here(image) = picture {
                            cx.drop_image(image, None);
                        }
                    }
                    self.songs = Default::default();
                    self.working_since = None;
                    self.selection = None;
                    self.list.reset(self.tail() + 1);
                    self.list.set_follow_mode(FollowMode::Tail);
                    self.list.scroll_to_end();
                }
                Change::Inserted { at, count } => {
                    self.list.splice(*at..*at, *count);
                    self.follow_answer(*at, true);
                    self.remeasure_run(at + count - 1);
                    if *at == 0 {
                        for caret in self.selection.iter_mut().flat_map(|s| [&mut s.anchor, &mut s.head]) {
                            caret.fragment.0 += count;
                        }
                    }
                }
                Change::Updated(at) => {
                    self.blocks.remove(&self.replica.messages[*at].id);
                    self.follow_answer(*at, false);
                    self.remeasure_run(*at);
                }
                Change::Removed(at) => {
                    self.selection = None;
                    self.list.splice(*at..*at + 1, 0);
                }
                Change::Meta => {
                    self.prepare_answer(cx);
                    self.track_work(cx);
                    self.remeasure_run(self.tail());
                    self.remeasure_tail();
                }
                Change::Blob { blob, data, .. } => self.load_image(blob.clone(), data.clone(), cx),
                // What agents do that were started here shows in between.
                Change::Sessions => {
                    let all = self.replica.messages.iter().enumerate().filter(|(_, message)| message.starts_agents());
                    let all: Vec<_> = all.map(|(at, _)| at).filter(|at| *at < self.list.item_count()).collect();
                    all.into_iter().for_each(|at| self.remeasure_run(at));
                }
                _ => {}
            }
        }
        cx.notify();
        changes
    }

    fn follow_answer(&mut self, at: usize, is_new: bool) {
        let before = self.live.as_ref().map(|live| live.id.clone());
        Live::follow(&mut self.live, &self.replica.messages, at, is_new, seconds());
        if self.live.as_ref().map(|live| &live.id) != before.as_ref() {
            // It rises from nothing, as its first line does.
            self.rises = Rc::new(RefCell::new(Glide::of_points(0.)));
            self.parts = Rc::default();
        }
    }

    /// Shows what is due of the answer being written.
    fn write_on(&mut self, cx: &mut Context<Self>) {
        let Some(Live { id, stream }) = &mut self.live else { return };
        let Some(message) = self.replica.messages.iter().rfind(|m| m.id == *id) else {
            self.live = None;
            return;
        };
        let now = seconds();
        if cx.reduce_motion() {
            stream.finish();
        }
        // Frames in between only move what is there, which is far less work.
        self.is_calm = crate::mac::saves_power();
        let step = if self.is_calm { CALM.as_secs_f64() * 0.9 } else { STEP };
        if now - self.stepped >= step || stream.has_ended() {
            self.stepped = now;
            stream.step(&message.text, now);
        }
        if stream.is_moving(now) {
            self.tick(cx);
        } else if stream.has_ended() && self.rises.borrow().is_there() {
            self.live = None;
        }
    }

    /// Has the next step drawn. Words appear as softly at half the pace of the
    /// screen, for half the work; what glides asks for every frame by itself.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let tick = if self.is_calm { CALM } else { TICK };
        if std::mem::replace(&mut self.ticking, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(tick).await;
            this.update(cx, |this, cx| {
                this.ticking = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Decodes a picture off the main thread.
    fn load_image(&mut self, blob: String, data: String, cx: &mut Context<Self>) {
        // It was asked for again to be seen as large as it is.
        if self.large.as_ref().is_some_and(|large| large.blob == blob) {
            let decoded = cx.background_spawn(async move { decode_picture(&data, crate::large::MOST) });
            cx.spawn(async move |this, cx| {
                let image = decoded.await;
                this.update(cx, |this, cx| {
                    if let Some(large) = this.large.as_mut().filter(|large| large.blob == blob) {
                        large.image = image.or(large.image.take());
                    }
                    cx.notify();
                    cx.emit(Asked::Larger);
                })
                .ok();
            })
            .detach();
            return;
        }
        let decoded = cx.background_spawn(async move { decode_picture(&data, PICTURE) });
        cx.spawn(async move |this, cx| {
            let picture = decoded.await.map_or(Picture::Missing, Picture::Here);
            this.update(cx, |this, cx| {
                // Another chat may be open by now.
                if !this.images.contains_key(&blob) {
                    return;
                }
                let holds = |m: &tive_proto::ChatMessage| {
                    let named = blob.strip_prefix("picture/").and_then(|rest| rest.strip_prefix(&*m.id));
                    named.is_some_and(|rest| rest.starts_with('/')) || m.attachments.iter().any(|a| a.blob == blob)
                };
                if let Some(at) = this.replica.messages.iter().position(holds) {
                    this.images.insert(blob, picture);
                    this.list.remeasure_items(at..at + 1);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Tool calls and thoughts, as opposed to what someone said.
    fn is_activity(&self, ix: usize) -> bool {
        self.replica.messages.get(ix).is_some_and(|m| match m.role {
            Role::User => false,
            Role::Assistant => m.text.trim().is_empty(),
            Role::Tool => {
                !m.is_picture() && m.shows().is_empty() && (!m.starts_agents() || self.replica.started_by(m).is_empty())
            }
        })
    }

    /// The unbroken stretch of activity around a message; empty if it is none.
    fn run_of(&self, ix: usize) -> Range<usize> {
        if !self.is_activity(ix) {
            return ix..ix;
        }
        if self.run.borrow().contains(&ix) {
            return self.run.borrow().clone();
        }
        let start = (0..ix).rev().find(|ix| !self.is_activity(*ix)).map_or(0, |ix| ix + 1);
        let end = (ix..self.tail()).find(|ix| !self.is_activity(*ix)).unwrap_or(self.tail());
        self.run.replace(start..end);
        start..end
    }

    /// Redraws a message along with the activity it ends or belongs to, whose
    /// summary depends on it.
    fn remeasure_run(&self, ix: usize) {
        let before = ix.checked_sub(1).map(|ix| self.run_of(ix)).filter(|run| !run.is_empty());
        let start = before.map_or(ix, |run| run.start);
        let end = self.run_of(ix).end.max(ix + 1).min(self.list.item_count());
        if start < end {
            self.list.remeasure_items(start..end);
        }
    }

    /// Opens the folded work a message is in, if it is.
    pub fn unfold(&mut self, ix: usize) {
        let run = self.run_of(ix);
        if run.len() > FOLD {
            let key = self.run_key(&run);
            self.expanded.insert(key);
            self.list.remeasure_items(run);
        }
    }

    fn run_key(&self, run: &Range<usize>) -> String {
        format!("run {}", self.replica.messages[run.start].id)
    }

    /// Counts the seconds while the agent works.
    fn track_work(&mut self, cx: &mut Context<Self>) {
        if !self.replica.meta.busy {
            self.working_since = None;
        } else if self.working_since.is_none() {
            let since = Instant::now();
            self.working_since = Some(since);
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let working = this.update(cx, |this, cx| {
                        cx.notify();
                        this.working_since == Some(since)
                    });
                    if !working.unwrap_or(false) {
                        break;
                    }
                }
            })
            .detach();
        }
    }

    /// Opens or closes the field for a question that wants text.
    fn prepare_answer(&mut self, cx: &mut Context<Self>) {
        let asked = self.replica.meta.dialog.as_ref().filter(|d| ["input", "secret"].contains(&&*d.method));
        let Some(dialog) = asked else {
            self.answer = None;
            return;
        };
        if self.answer.as_ref().is_some_and(|(id, ..)| *id == dialog.id) {
            return;
        }
        let (id, prefill) = (dialog.id.clone(), dialog.prefill.clone());
        let input = match dialog.method == "secret" {
            true => cx.new(|cx| TextInput::new("Type or paste it here", "", cx).secret()),
            false => cx.new(|cx| TextInput::new("Type an answer", &prefill, cx)),
        };
        let events = cx.subscribe(&input, |this, input, event, cx| match event {
            InputEvent::Submit => {
                let value = input.read(cx).text().to_owned();
                this.answer_with(&value, cx);
            }
            InputEvent::Cancel => this.respond(json!({"cancelled": true}), cx),
            _ => {}
        });
        self.answer = Some((id, input, events));
    }

    /// The field to focus if the agent is waiting for text.
    pub fn answer_field(&self) -> Option<Entity<TextInput>> {
        self.answer.as_ref().map(|(_, input, _)| input.clone())
    }

    /// What was typed: for the agent, or if it is a secret, for the bridge alone.
    fn answer_with(&mut self, value: &str, cx: &mut Context<Self>) {
        let is_secret = self.replica.meta.dialog.as_ref().is_some_and(|dialog| dialog.method == "secret");
        if !is_secret {
            return self.respond(json!({"value": value}), cx);
        }
        if self.replica.give_secret(value) {
            cx.notify();
        }
    }

    fn respond(&mut self, mut answer: serde_json::Value, cx: &mut Context<Self>) {
        if let Some(dialog) = &self.replica.meta.dialog {
            answer["id"] = dialog.id.clone().into();
            self.replica.command("ui_response", answer);
            cx.notify();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.replica.messages.is_empty() && !self.replica.is_loading()
    }

    /// Gets whatever drawing just queued sent, once drawing is over.
    fn send_soon(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            this.update(cx, |_, cx| cx.notify()).ok();
        });
    }

    fn render_attachments(
        &mut self,
        ix: usize,
        most: (f32, f32),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let attachments = self.replica.messages[ix].attachments.clone();
        let mut rows = Vec::new();
        for attachment in attachments {
            rows.push(if attachment.is_text || !attachment.mime_type.starts_with("image/") {
                file_label(attachment.name, theme)
            } else {
                self.render_picture(attachment.blob, attachment.name, most, theme, cx)
            });
        }
        rows
    }

    /// A picture, asked for the first time it is drawn.
    fn render_picture(
        &mut self,
        blob: String,
        name: String,
        most: (f32, f32),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.images.contains_key(&blob) {
            self.replica.command("blob", json!({"blob": blob}));
            self.images.insert(blob.clone(), Picture::OnTheWay);
            self.send_soon(cx);
        }
        let frame = div().rounded(px(12.)).overflow_hidden().bg(theme.code);
        match self.images.get(&blob) {
            Some(Picture::Here(image)) => {
                let size = image.size(0);
                let (width, height) = (size.width.0 as f32, size.height.0 as f32);
                let scale = (most.0 / width).min(most.1 / height).min(1.);
                let (width, height) = (px(width * scale), px(height * scale));
                let (id, small) = (gpui::ElementId::Name(format!("picture {blob}").into()), image.clone());
                let picture = img(image.clone()).w(width).h(height).rounded(px(12.));
                let picture = frame.w(width).id(id).cursor_pointer().child(picture);
                let dragged = image.clone();
                let of = format!("{}-{blob}", self.replica.open.as_deref().unwrap_or_default());
                picture
                    .on_drag(DraggedFile::new(dragging::place_of(&of, &name)), move |file, _, _, cx| {
                        dragging::write(&dragged, &file.path);
                        cx.new(|_| file.clone())
                    })
                    .external_drag_payload(|file: &DraggedFile, _, _| file.payload())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.large = Some(crate::large::Large { blob: blob.clone(), image: Some(small.clone()) });
                        this.replica.command("blob", json!({"blob": blob}));
                        cx.notify();
                        cx.emit(Asked::Larger);
                    }))
                    .into_any_element()
            }
            Some(Picture::Missing) => file_label(name, theme),
            _ => frame.w(px(200.)).h(px(120.)).into_any_element(),
        }
    }

    fn blocks(&mut self, ix: usize) -> Arc<Vec<Block>> {
        let message = &self.replica.messages[ix];
        if let Some(live) = self.live.as_ref().filter(|live| live.id == message.id) {
            return live.stream.blocks();
        }
        if let Some(blocks) = self.blocks.get(&message.id) {
            return blocks.clone();
        }
        let read = if self.is_page { markdown::parse_page } else { markdown::parse };
        let blocks = Arc::new(read(&message.text));
        self.blocks.insert(message.id.clone(), blocks.clone());
        blocks
    }

    // --- selection ---

    fn caret_at(&self, position: Point<Pixels>) -> Option<Caret> {
        let painted = self.painted.borrow();
        // The fragment under the pointer, else the last one starting above it.
        let hit = painted.iter().find(|p| p.layout.bounds().contains(&position)).or_else(|| {
            painted.iter().filter(|p| p.layout.bounds().top() <= position.y).max_by(|a, b| {
                a.layout.bounds().top().partial_cmp(&b.layout.bounds().top()).unwrap_or(std::cmp::Ordering::Equal)
            })
        })?;
        let offset = hit.layout.index_for_position(position).unwrap_or_else(|nearest| nearest);
        Some(Caret { fragment: hit.fragment, offset })
    }

    fn selected_range(&self, fragment: Fragment, len: usize) -> Option<Range<usize>> {
        let Selection { anchor, head } = self.selection?;
        let (start, end) = if anchor <= head { (anchor, head) } else { (head, anchor) };
        if fragment < start.fragment || fragment > end.fragment {
            return None;
        }
        let from = if fragment == start.fragment { start.offset.min(len) } else { 0 };
        let to = if fragment == end.fragment { end.offset.min(len) } else { len };
        (from < to).then_some(from..to)
    }

    /// Everything selectable in a message, including parts scrolled out of view.
    fn fragments(&mut self, ix: usize) -> Vec<String> {
        match self.replica.messages[ix].role {
            Role::User => vec![self.replica.messages[ix].text.clone()],
            Role::Assistant => self.blocks(ix).iter().map(Block::plain).collect(),
            Role::Tool => Vec::new(),
        }
    }

    fn selected_text(&mut self) -> Option<String> {
        let Selection { anchor, head } = self.selection?;
        let (first, last) = (anchor.fragment.0.min(head.fragment.0), anchor.fragment.0.max(head.fragment.0));
        let mut parts = Vec::new();
        for ix in first..=last.min(self.replica.messages.len().checked_sub(1)?) {
            for (part, text) in self.fragments(ix).into_iter().enumerate() {
                if let Some(selected) = self.selected_range((ix, part), text.len()).and_then(|range| text.get(range)) {
                    parts.push(selected.to_owned());
                }
            }
        }
        (!parts.is_empty()).then(|| parts.join("\n"))
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.emit(Asked::Copied);
        } else {
            cx.propagate();
        }
    }

    /// The page and end keys move through the chat, as the wheel does.
    fn key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let platform = event.keystroke.modifiers.platform;
        let count = self.list.item_count();
        let page = self.list.viewport_bounds().size.height * 0.9;
        let top = gpui::ListOffset { item_ix: 0, offset_in_item: px(0.) };
        let handled = match key {
            // The ends, and the page keys between them.
            "up" if platform => {
                self.list.pause_following_tail();
                self.list.scroll_to(top);
                true
            }
            "down" if platform => {
                self.list.set_follow_mode(FollowMode::Tail);
                self.list.scroll_to_end();
                true
            }
            "home" => {
                self.list.pause_following_tail();
                self.list.scroll_to(top);
                true
            }
            "end" => {
                self.list.set_follow_mode(FollowMode::Tail);
                self.list.scroll_to_end();
                true
            }
            "pageup" => {
                // From the end `hold` moves a page and stops following it.
                if count > 0 && self.list.logical_scroll_top().item_ix >= count {
                    self.hold();
                } else {
                    self.list.pause_following_tail();
                    self.list.scroll_by(-page);
                }
                true
            }
            "pagedown" => {
                self.list.scroll_by(page);
                if self.list.is_scrolled_to_end() == Some(true) {
                    self.list.set_follow_mode(FollowMode::Tail);
                }
                true
            }
            "up" => {
                self.hold();
                self.list.scroll_by(px(-60.));
                true
            }
            "down" => {
                self.list.scroll_by(px(60.));
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let end = Caret { fragment: (self.replica.messages.len(), 0), offset: 0 };
        self.selection = Some(Selection { anchor: Caret { fragment: (0, 0), offset: 0 }, head: end });
        cx.notify();
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        crate::mac::deselect(window);
        window.focus(&self.focus, cx);
        self.holds = event.click_count == 1 && self.lifts.is_some() && self.is_selected_at(event.position);
        if self.holds {
            return;
        }
        self.selection = None;
        self.lifts = None;
        if let Some(caret) = self.caret_at(event.position) {
            let (mut anchor, mut head) = (caret, caret);
            if event.click_count >= 2 {
                let text = self.fragments(caret.fragment.0).into_iter().nth(caret.fragment.1).unwrap_or_default();
                let range = if event.click_count == 2 { word_at(&text, caret.offset) } else { 0..text.len() };
                (anchor.offset, head.offset) = (range.start, range.end);
            }
            self.selection = Some(Selection { anchor, head });
            self.selecting = event.click_count == 1;
        }
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            let lifts =
                event.pressed_button.is_none() && self.selection.is_some() && self.is_selected_at(event.position);
            if event.pressed_button.is_none() && lifts != self.lifts.is_some() {
                self.lifts = if lifts { self.selected_text() } else { None };
                cx.notify();
            }
            return;
        }
        if let Some((caret, selection)) = self.caret_at(event.position).zip(self.selection.as_mut()) {
            selection.head = caret;
            cx.notify();
        }
    }

    /// Whether there is selected text right there, and not only near.
    fn is_selected_at(&self, position: Point<Pixels>) -> bool {
        let painted = self.painted.borrow();
        let Some(hit) = painted.iter().find(|p| p.layout.bounds().contains(&position)) else { return false };
        let Ok(offset) = hit.layout.index_for_position(position) else { return false };
        self.selected_range(hit.fragment, usize::MAX).is_some_and(|range| range.contains(&offset))
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.selecting = false;
        // It was only a click.
        if std::mem::take(&mut self.holds) && !cx.has_active_drag() {
            (self.selection, self.lifts) = (None, None);
            cx.notify();
        }
    }

    // --- rendering ---

    /// Text that can be selected and whose links can be clicked.
    fn text(&self, fragment: Fragment, rich: &Rich, theme: &Theme) -> AnyElement {
        let mut mono = Vec::new();
        let mut links = Vec::new();
        let mut styles = Vec::new();
        for span in &rich.spans {
            let mut style = HighlightStyle::default();
            if span.style.bold {
                style.font_weight = Some(FontWeight::SEMIBOLD);
            }
            if span.style.italic {
                style.font_style = Some(FontStyle::Italic);
            }
            if span.style.strike {
                style.strikethrough = Some(StrikethroughStyle { thickness: px(1.), color: None });
            }
            if span.style.code {
                style.background_color = Some(theme.active.opacity(0.75));
                mono.push((span.range.clone(), SharedString::from(MONO)));
            }
            if let Some(url) = &span.link {
                style.color = Some(theme.accent);
                style.underline =
                    Some(UnderlineStyle { thickness: px(1.), color: Some(theme.accent.opacity(0.4)), wavy: false });
                links.push((span.range.clone(), (rich.text[span.range.clone()].to_owned(), url.clone())));
            }
            styles.push((span.range.clone(), style));
        }
        let text = self.selectable(fragment, &rich.text, styles, theme).with_font_family_overrides(mono);
        let layout = text.layout().clone();
        if links.is_empty() {
            return self.noted(fragment, layout, text.into_any_element());
        }
        let (ranges, urls): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        let places: Vec<_> = ranges.iter().cloned().zip(urls.clone()).collect();
        let text = InteractiveText::new(("text", fragment.0 * 4096 + fragment.1), text)
            // Where it leads, as its text can say anything.
            .tooltip(move |at, window, cx| {
                let (_, (_, url)) = places.iter().find(|(range, _)| range.contains(&at))?;
                Some(ui::tip_of(url.clone())(window, cx))
            })
            .on_click(ranges, move |ix, window, cx| crate::follow::follow(&urls[ix].0, &urls[ix].1, window, cx))
            .into_any_element();
        self.noted(fragment, layout, text)
    }

    /// Text that the mouse can find once it has its place. A list also measures rows that it then does
    /// not draw, and asking those where they are ends the app.
    fn noted(&self, fragment: Fragment, layout: TextLayout, text: AnyElement) -> AnyElement {
        let painted = self.painted.clone();
        let note = move |_: Vec<Bounds<Pixels>>, _: &mut Window, _: &mut App| {
            painted.borrow_mut().push(Painted { fragment, layout: layout.clone() });
        };
        div().on_children_prepainted(note).child(text).into_any_element()
    }

    fn selectable(
        &self,
        fragment: Fragment,
        text: &str,
        styles: Vec<(Range<usize>, HighlightStyle)>,
        theme: &Theme,
    ) -> StyledText {
        let selected = self.selected_range(fragment, text.len()).map(|range| {
            (range, HighlightStyle { background_color: Some(theme.selection), ..HighlightStyle::default() })
        });
        let found = crate::find::places(text, &self.finding).into_iter().map(|range| {
            let mark = theme.working.opacity(0.38);
            (range, HighlightStyle { background_color: Some(mark), ..HighlightStyle::default() })
        });
        let styles: Vec<_> = combine_highlights(styles, found).collect();
        let fresh = self.fresh.get(&fragment).cloned().unwrap_or_default();
        let styles: Vec<_> = combine_highlights(styles, fresh).collect();
        let highlights: Vec<_> = combine_highlights(styles, selected).collect();
        let styled = StyledText::new(text.to_owned()).with_highlights(highlights);
        styled
    }

    fn render_block(&self, fragment: Fragment, block: &Block, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        match block {
            Block::Paragraph(text) => div().child(self.text(fragment, text, theme)).into_any_element(),
            Block::Heading { level, text } => {
                let size = [22., 18.5, 16., 14.5][usize::from(*level).clamp(1, 4) - 1];
                div()
                    .pt(px(if *level < 3 { 14. } else { 10. }))
                    .text_size(px(size))
                    .line_height(px(size * 1.35))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.text(fragment, text, theme))
                    .into_any_element()
            }
            Block::Item { depth, marker, text } => {
                let marker = match marker {
                    Marker::Bullet => "•".into(),
                    Marker::Number(n) => format!("{n}."),
                    Marker::Task(true) => "☑".into(),
                    Marker::Task(false) => "☐".into(),
                    Marker::None => String::new(),
                };
                div()
                    .flex()
                    .pl(px(f32::from(*depth) * 20.))
                    .child(div().flex_none().w(px(22.)).text_color(theme.soft).child(marker))
                    .child(div().flex_1().min_w_0().child(self.text(fragment, text, theme)))
                    .into_any_element()
            }
            Block::Quote(text) => div()
                .pl_3()
                .border_l_2()
                .border_color(theme.hairline)
                .text_color(theme.muted)
                .child(self.text(fragment, text, theme))
                .into_any_element(),
            Block::Code { language, text, tokens } => {
                let styles = tokens.iter().map(|(range, token)| {
                    (range.clone(), HighlightStyle { color: Some(theme.token(*token)), ..HighlightStyle::default() })
                });
                let code = self.selectable(fragment, text, styles.collect(), theme);
                let layout = code.layout().clone();
                let code = self.noted(fragment, layout, code.into_any_element());
                let copied = text.clone();
                let dragged = DraggedText { text: text.clone(), language: Some(language.clone()) };
                let copy = div()
                    .id(("copy", fragment.0 * 4096 + fragment.1))
                    .cursor_pointer()
                    .hover(|s| s.text_color(theme.text))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                        cx.emit(Asked::Copied);
                    }))
                    .on_drag(dragged, |text, _, _, cx| cx.new(|_| text.clone()))
                    .child(tr("Copy"));
                let labelled = !language.is_empty();
                div()
                    .relative()
                    .group("code")
                    .glass(Glass::Card, 12., theme)
                    .when(labelled, |d| {
                        d.child(
                            div()
                                .px_3()
                                .pt_2()
                                .text_size(ui::words(11.))
                                .text_color(theme.faint)
                                .child(language.clone()),
                        )
                    })
                    .child(
                        div()
                            .absolute()
                            .top_2()
                            .right_3()
                            .text_size(ui::words(11.))
                            .text_color(theme.muted)
                            .invisible()
                            .group_hover("code", |s| s.visible())
                            .child(copy),
                    )
                    .child(
                        div()
                            .px_3()
                            .pt(px(if labelled { 4. } else { 12. }))
                            .pb_3()
                            .font_family(MONO)
                            .text_size(ui::words(12.))
                            .line_height(ui::words(18.))
                            .child(code),
                    )
                    .into_any_element()
            }
            Block::Table { rows } => div()
                .rounded(px(10.))
                .border_1()
                .border_color(theme.hairline)
                .overflow_hidden()
                .children(rows.iter().enumerate().map(|(r, row)| {
                    div()
                        .flex()
                        .when(r > 0, |d| d.border_t_1().border_color(theme.hairline))
                        .when(r == 0, |d| d.bg(theme.code).font_weight(FontWeight::SEMIBOLD))
                        .children(row.iter().map(|cell| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .px_3()
                                .py(px(6.))
                                .text_size(ui::words(13.))
                                .child(cell.text.clone())
                        }))
                }))
                .into_any_element(),
            // Drawn by `render_picture`, which may have to ask for it.
            Block::Picture { .. } | Block::Sound { .. } => div().into_any_element(),
            Block::Rule => div().my_2().h(px(1.)).bg(theme.hairline).into_any_element(),
        }
    }

    fn render_tool(&mut self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let id = self.replica.messages[ix].id.clone();
        let open = self.expanded.contains(&id);
        let pictures = if open { self.render_attachments(ix, PICTURE, theme, cx) } else { Vec::new() };
        let message = &self.replica.messages[ix];
        let (icon, name) = tool_label(message.tool_name.as_deref().unwrap_or("tool"));
        let detail = message.tool_command.as_deref().or(message.tool_path.as_deref()).unwrap_or_default();
        let detail = detail.lines().next().unwrap_or_default();
        // Paths inside the project don't need to say where the project is.
        let project = self.replica.meta.cwd.as_deref().unwrap_or_default();
        let detail = within_project(detail, project);
        // The name of a file of the project leads to it.
        let file = message.tool_path.as_deref().map(|path| within_project(path, project).to_owned());
        let file = file.filter(|path| *path == *detail && !path.starts_with(['/', '~']));
        let count = |sign| message.tool_diff.lines().filter(|l| l.starts_with(sign)).count();
        let (added, removed) = (count('+'), count('-'));
        let body = if message.tool_diff.is_empty() { &message.tool_result } else { &message.tool_diff };
        div()
            .child(
                activity_row(("tool", ix), icon, name, theme)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle(&id, ix, cx)))
                    .child(
                        div().id(("detail", ix)).min_w_0().truncate().text_color(theme.faint).child(detail).when_some(
                            file,
                            |d, path| {
                                let color = theme.text;
                                d.hover(move |s| s.text_color(color).underline()).on_click(cx.listener(
                                    move |_, _, _, cx| {
                                        cx.stop_propagation();
                                        cx.emit(Asked::File(path.clone()));
                                    },
                                ))
                            },
                        ),
                    )
                    .when(added > 0, |d| d.child(div().flex_none().text_color(theme.added).child(format!("+{added}"))))
                    .when(removed > 0, |d| {
                        d.child(div().flex_none().text_color(theme.removed).child(format!("−{removed}")))
                    }),
            )
            .when(open, |d| {
                // The line above has only as much of a command as there is room for.
                let command = message.tool_command.as_deref().filter(|command| !command.trim().is_empty());
                let silent = body.trim().is_empty().then_some(if self.replica.meta.busy && ix + 1 == self.tail() {
                    "Still running…"
                } else {
                    "It printed nothing."
                });
                let command = command.map(|command| {
                    let lines = command.lines().take(400);
                    let lines =
                        lines.map(|line| div().child(if line.is_empty() { " ".to_owned() } else { line.to_owned() }));
                    div().pb_2().mb_2().border_b_1().border_color(theme.hairline).text_color(theme.text).children(lines)
                });
                let lines = body.lines().take(400).map(|line| {
                    let color = match line.as_bytes().first() {
                        Some(b'+') if !message.tool_diff.is_empty() => theme.added,
                        Some(b'-') if !message.tool_diff.is_empty() => theme.removed,
                        _ => theme.muted,
                    };
                    div().text_color(color).child(if line.is_empty() { " ".to_owned() } else { line.to_owned() })
                });
                d.child(
                    div()
                        .mt_1()
                        .p_3()
                        .glass(Glass::Card, 12., theme)
                        .font_family(MONO)
                        .text_size(ui::words(11.5))
                        .line_height(ui::words(17.))
                        .children(command)
                        .children(silent.map(|text| div().text_color(theme.faint).child(tr(text))))
                        .children(lines),
                )
            })
            .children(pictures.into_iter().map(|picture| div().mt_1().child(picture)))
            .into_any_element()
    }

    /// Keeps what is on screen where it is. At its end the list knows no other
    /// place than the end, and would go along with whatever opens.
    fn hold(&self) {
        let count = self.list.item_count();
        if count == 0 || self.list.logical_scroll_top().item_ix < count {
            return self.list.pause_following_tail();
        }
        let room = self.list.viewport_bounds();
        self.list.scroll_by(-room.size.height);
        // A short chat sits at the bottom, with nothing above it.
        let above = self.list.bounds_for_item(count - 1).map_or(px(0.), |last| room.bottom() - last.bottom());
        let top = self.list.logical_scroll_top();
        if top.item_ix == 0 && above > px(0.) {
            self.list.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: -above });
        }
    }

    /// Moves on to where the mouse wheel was turned to.
    fn roll(&self, window: &Window, cx: &App) {
        let wheel = &mut *self.wheel.borrow_mut();
        let place = wheel.place.to(wheel.target, window, cx);
        let up = place - std::mem::replace(&mut wheel.was, place);
        if up == 0. {
            return;
        }
        let (at, most) = (self.list.scroll_px_offset_for_scrollbar().y, self.list.max_offset_for_scrollbar().y);
        let left = if up > 0. { at.abs() } else { most.abs() - at.abs() };
        if left <= px(0.5) || (up < 0. && px(-up) >= left) {
            // As far as it goes. At its end it stays there while more is said.
            if up < 0. {
                self.list.set_follow_mode(FollowMode::Tail);
            }
            wheel.target = place;
            return wheel.place.snap(place);
        }
        if up > 0. && self.list.logical_scroll_top().item_ix >= self.list.item_count() {
            self.hold();
        }
        self.list.scroll_by(px(-up));
    }

    /// The room that `hold` leaves above a short chat is not known to the list,
    /// which would skip all of it at the first scroll. This goes through it.
    fn render_lead(&self) -> impl IntoElement {
        let (list, wheel) = (self.list.clone(), self.wheel.clone());
        gpui::canvas(
            |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let view = window.current_view();
                let (list, wheel) = (list.clone(), wheel.clone());
                window.on_mouse_event(move |event: &gpui::ScrollEvent, phase, window, cx| {
                    let mut top = list.logical_scroll_top();
                    let is_ours = top.item_ix == 0 && top.offset_in_item < px(0.);
                    if !phase.capture() || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    if !is_ours {
                        if let gpui::ScrollDelta::Lines(lines) = event.delta {
                            wheel.borrow_mut().target += lines.y * 20.;
                            cx.notify(view);
                            cx.stop_propagation();
                        }
                        return;
                    }
                    let by = event.delta.pixel_delta(px(20.)).y;
                    if by < px(0.) {
                        top.offset_in_item -= by;
                        list.scroll_to(top);
                        cx.notify(view);
                    }
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .size_full()
    }

    /// Opens or closes something, below the line that was clicked.
    fn toggle(&mut self, id: &str, ix: usize, cx: &mut Context<Self>) {
        self.hold();
        if !self.expanded.remove(id) {
            self.expanded.insert(id.to_owned());
        }
        self.list.remeasure_items(ix..ix + 1);
        cx.notify();
    }

    fn render_thinking(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let message = &self.replica.messages[ix];
        if message.thinking.is_empty() {
            return None;
        }
        let id = message.id.clone();
        let open = self.expanded.contains(&id);
        let label = if message.is_streaming && message.text.is_empty() { "Thinking…" } else { "Thought" };
        Some(
            div()
                .text_size(ui::words(13.))
                .text_color(theme.muted)
                .child(
                    activity_row(("thinking", ix), "thought", label, theme)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle(&id, ix, cx)))
                        .child(
                            ui::icon(if open { "down" } else { "right" }, theme).size(px(10.)).text_color(theme.faint),
                        ),
                )
                .when(open, |d| {
                    let text = message.thinking.clone();
                    d.child(div().my_1().ml(px(6.)).pl(px(16.)).border_l_2().border_color(theme.hairline).child(text))
                })
                .into_any_element(),
        )
    }

    /// What the agent is waiting for, or a sign that it is working.
    fn render_tail(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let meta = &self.replica.meta;
        let content = if let Some(dialog) = &meta.dialog {
            let confirm = ["Allow", "Deny"].map(str::to_owned);
            let options = if dialog.method == "confirm" { &confirm[..] } else { &dialog.options[..] };
            let is_confirm = dialog.method == "confirm";
            let is_secret = dialog.method == "secret";
            let buttons = options.iter().enumerate().map(|(ix, option)| {
                let value = option.clone();
                div()
                    .id(("option", ix))
                    .reachable(theme)
                    .aria_label(option.clone())
                    .px_3()
                    .py(px(6.))
                    .rounded(px(10.))
                    .text_size(ui::words(13.))
                    .cursor_pointer()
                    .map(|d| {
                        if ix == 0 && !is_secret {
                            d.glass_of(theme.accent, 9.).text_color(gpui::white())
                        } else {
                            d.glass(Glass::Button, 9., theme).hover(|s| s.bg(theme.active))
                        }
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let answer = if is_confirm { json!({"confirmed": ix == 0}) } else { json!({"value": value}) };
                        this.respond(answer, cx);
                    }))
                    .child(option.clone())
            });
            Some(
                div()
                    .p_4()
                    .glass(Glass::Card, 16., theme)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(dialog.title.clone()))
                    .when(!dialog.message.is_empty(), |d| {
                        d.child(div().text_color(theme.muted).child(dialog.message.clone()))
                    })
                    .children(self.answer.as_ref().map(|(_, input, _)| div().mt_3().child(ui::field(input, theme))))
                    .child(
                        div()
                            .mt_3()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .when(self.answer.is_some(), |d| {
                                let label = if is_secret { "Give" } else { "Send" };
                                d.child(ui::primary("answer", label, theme).on_click(cx.listener(|this, _, _, cx| {
                                    let value = this.answer_field().map(|i| i.read(cx).text().to_owned());
                                    this.answer_with(&value.unwrap_or_default(), cx);
                                })))
                            })
                            .children(buttons)
                            // A permission already has a way to say no.
                            .when(
                                !dialog.options.iter().any(|option| option == "No")
                                    && !is_confirm
                                    && !(dialog.method == "select" && meta.access.is_some()),
                                |d| {
                                    d.child(ui::button("cancel", "Cancel", theme).on_click(
                                        cx.listener(|this, _, _, cx| this.respond(json!({"cancelled": true}), cx)),
                                    ))
                                },
                            ),
                    )
                    .into_any_element(),
            )
        } else if let Some(problem) = &meta.problem {
            let continues = cx.listener(|_, _, _, cx| cx.emit(Asked::Continue));
            Some(
                div()
                    .p_4()
                    .glass(Glass::Card, 16., theme)
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(ui::dot(theme.removed))
                                    .child(div().font_weight(FontWeight::SEMIBOLD).child(problem.title.clone())),
                            )
                            .child(
                                div().text_size(ui::words(13.)).text_color(theme.muted).child(problem.advice.clone()),
                            )
                            .child(
                                div()
                                    .mt_1()
                                    .text_size(ui::words(12.))
                                    .text_color(theme.faint)
                                    .child(problem.detail.clone()),
                            ),
                    )
                    .child(ui::button("continue", "Continue", theme).on_click(continues))
                    .into_any_element(),
            )
        } else if let Some(note) = &meta.note {
            Some(div().text_size(ui::words(12.5)).text_color(theme.muted).child(note.clone()).into_any_element())
        } else if self.replica.is_loading() && self.replica.messages.is_empty() {
            // A chat just opened: say so rather than leave the page blank.
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .h(px(20.))
                    .text_size(ui::words(13.))
                    .text_color(theme.muted)
                    .child(ui::working("tail-loading", theme))
                    .into_any_element(),
            )
        } else if meta.busy {
            let seconds = self.working_since.map_or(0, |since| since.elapsed().as_secs());
            let elapsed = match seconds {
                0..=2 => String::new(),
                3..=59 => format!("{seconds}s"),
                _ => format!("{}m {}s", seconds / 60, seconds % 60),
            };
            Some(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(ui::words(13.))
                    .text_color(theme.muted)
                    .h(px(20.))
                    .child(ui::working("tail-working", theme))
                    .child(div().text_color(theme.faint).child(elapsed))
                    .into_any_element(),
            )
        } else {
            None
        };
        div()
            .w_full()
            .flex()
            .justify_center()
            .px_6()
            .pt_2()
            .pb(self.bottom_inset)
            .child(div().w_full().max_w(px(COLUMN)).children(content))
            .into_any_element()
    }

    /// What a screen reader says of a message, whose text is drawn by hand.
    fn said(&mut self, ix: usize) -> Option<String> {
        // Below the last one is only how things stand.
        self.replica.messages.get(ix)?;
        let text = self.fragments(ix).join("\n");
        let message = self.replica.messages.get(ix)?;
        match message.role {
            Role::User => Some(format!("You: {text}")),
            Role::Assistant if !text.trim().is_empty() => Some(format!("Agent: {text}")),
            Role::Tool => {
                let what = message.tool_name.clone().unwrap_or_default();
                Some(format!("Step: {what} {}", message.tool_command.as_deref().or(message.tool_path.as_deref())?))
            }
            Role::Assistant => None,
        }
    }

    fn render_message(&mut self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        if ix >= self.tail() {
            return self.render_tail(theme, cx);
        }
        let head = self.starts_answer(ix).then(|| self.render_head(ix, theme));
        let run = self.run_of(ix);
        if !run.is_empty() {
            let activity = self.render_activity(ix, run, theme, cx);
            return div().w_full().children(head).child(activity).into_any_element();
        }
        if let Some(notice) = self.replica.messages[ix].notice() {
            let line = div().flex().items_center().gap_2().text_size(ui::words(12.5)).text_color(theme.faint);
            let line =
                line.child(ui::icon("check", theme).size(px(12.)).text_color(theme.faint)).child(notice.to_owned());
            return row(px(8.), line.into_any_element());
        }
        let content = match self.replica.messages[ix].role {
            Role::User => {
                let text = Rich { text: self.replica.messages[ix].text.clone(), spans: Vec::new() };
                let attachments = self.render_attachments(ix, ATTACHED, theme, cx);
                div()
                    .group("prompt")
                    .pt_5()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_2()
                    .children(attachments)
                    .when(!text.text.is_empty(), |d| {
                        d.child(
                            div()
                                .max_w(px(COLUMN * 0.8))
                                .px_4()
                                .py(px(9.))
                                .glass(Glass::Row, 16., theme)
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                        let Some(message) = this.replica.messages.get(ix) else { return };
                                        cx.emit(Asked::Menu(message.id.clone(), event.position));
                                    }),
                                )
                                .child(self.text((ix, 0), &text, theme)),
                        )
                    })
                    .children(self.render_versions(ix, theme, cx))
                    .child({
                        let (copied, id) = (text.text.clone(), self.replica.messages[ix].id.clone());
                        let back = id.clone();
                        // Takes no room of its own: it lies in the gap below.
                        div().h(px(4.)).child(
                            div()
                                .flex()
                                .invisible()
                                .group_hover("prompt", |s| s.visible())
                                .child(
                                    ui::icon_button(("copy-prompt", ix), "copy", theme)
                                        .size(px(26.))
                                        .hint("Copy")
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                                            cx.emit(Asked::Copied);
                                        })),
                                )
                                .child(
                                    ui::icon_button(("edit-prompt", ix), "edit", theme)
                                        .size(px(26.))
                                        .hint("Edit and send again")
                                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Asked::Edit(id.clone())))),
                                )
                                .child(
                                    ui::icon_button(("back-prompt", ix), "undo", theme)
                                        .size(px(26.))
                                        .hint("Go back to here…")
                                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(Asked::Back(back.clone())))),
                                )
                                .child(self.branch_button(ix, theme, cx)),
                        )
                    })
                    .into_any_element()
            }
            Role::Assistant => {
                let blocks = self.blocks(ix);
                let live = self.live.as_ref().filter(|live| live.id == self.replica.messages[ix].id);
                let height = live.map(|_| self.rises.clone());
                self.fresh = live.map(|live| fading(&live.stream, &blocks, ix)).unwrap_or_default();
                // The summary of the work before an answer covers its thinking.
                let before = ix.checked_sub(1).map(|ix| self.run_of(ix)).filter(|run| !run.is_empty());
                let covered =
                    before.is_some_and(|run| run.len() > FOLD && !self.expanded.contains(&self.run_key(&run)));
                let thinking = if covered { None } else { self.render_thinking(ix, theme, cx) };
                let is_item = |part: usize| matches!(blocks.get(part), Some(Block::Item { .. }));
                let id = self.replica.messages[ix].id.clone();
                let hidden = match live {
                    Some(live) => self.parts.borrow().out_of_sight(&blocks, live.stream.settled(), self.sight, ix),
                    None => Vec::new(),
                };
                let mut rows = Vec::new();
                let mut drawn = Vec::new();
                for (part, block) in blocks.iter().enumerate() {
                    if let Some((run, height)) = hidden.iter().find(|(run, _)| run.contains(&part)) {
                        if part == run.start {
                            rows.push(div().h(px(*height)));
                            drawn.push(part);
                        }
                        continue;
                    }
                    drawn.push(part);
                    // The items of a list stay together.
                    let gap = match part {
                        0 => 0.,
                        _ if is_item(part) && is_item(part - 1) => 5.,
                        _ => 12.,
                    };
                    let content = match block {
                        // Its pictures are asked for by the message they are in, and this is none.
                        Block::Picture { path, about } if self.is_page => {
                            file_label(if about.is_empty() { path } else { about }.clone(), theme)
                        }
                        Block::Picture { path, .. } => {
                            let name = path.rsplit('/').next().unwrap_or(path).to_owned();
                            self.render_picture(picture_id(&id, path), name, PICTURE, theme, cx)
                        }
                        Block::Sound { path, about } => self.render_song(&id, path, about, theme, cx),
                        _ => self.render_block((ix, part), block, theme, cx),
                    };
                    rows.push(div().pt(px(gap)).child(content));
                }
                let message = &self.replica.messages[ix];
                let answered = match self.replica.messages.get(ix + 1) {
                    Some(next) => next.role == Role::User,
                    None => !self.replica.meta.busy,
                };
                let copy = (answered && !message.is_streaming && !self.is_page).then(|| {
                    let text = message.text.clone();
                    div()
                        .h(ui::row(26.))
                        .ml(px(-6.))
                        .pt_1()
                        .flex()
                        .invisible()
                        .group_hover("answer", |s| s.visible())
                        .child(ui::icon_button(("copy-answer", ix), "copy", theme).size(px(26.)).hint("Copy").on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                                cx.emit(Asked::Copied);
                            }),
                        ))
                        .child(self.branch_button(ix, theme, cx))
                });
                let mut body = div().children(rows);
                if height.is_some() {
                    let parts = self.parts.clone();
                    body = body.on_children_prepainted(move |bounds, _, _| parts.borrow_mut().note(&drawn, &bounds));
                }
                let answer = div()
                    .group("answer")
                    .children(thinking.map(|t| div().pb(px(6.)).child(t)))
                    .child(body)
                    .children(copy)
                    .into_any_element();
                if let Some(height) = height.filter(|_| self.width > px(0.)) {
                    return motion::grows(height, self.width, row(px(8.), answer)).into_any_element();
                }
                answer
            }
            Role::Tool if self.replica.messages[ix].starts_agents() => self.render_started(ix, theme, cx),
            Role::Tool if !self.replica.messages[ix].shows().is_empty() => self.render_shown(ix, theme, cx),
            // A picture it made; any other tool is activity.
            Role::Tool => {
                let pictures = self.render_attachments(ix, PICTURE, theme, cx);
                div().flex().flex_col().gap_2().children(pictures).into_any_element()
            }
        };
        div().w_full().children(head).child(row(px(8.), content)).into_any_element()
    }

    /// A prompt that was said in several ways leads to the others.
    fn render_versions(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.replica.messages[ix].id.clone();
        let [at, count] = *self.replica.meta.versions.as_ref()?.get(&id)?;
        let busy = self.replica.meta.busy;
        let step = |name: &'static str, icon: &'static str, tip: &'static str, to: usize| {
            let (id, there) = (id.clone(), (1..=count).contains(&to) && !busy);
            ui::icon_button((name, ix), icon, theme).size(px(22.)).hint(tip).when(!there, |d| d.opacity(0.35)).when(
                there,
                |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        this.replica.command("version", json!({"message": id, "to": to}));
                        cx.notify();
                    }))
                },
            )
        };
        let line = div()
            .flex()
            .items_center()
            .gap(px(2.))
            .text_size(ui::words(12.))
            .text_color(theme.muted)
            .child(step("version-before", "back", "What came of it before", at - 1))
            .child(format!("{at} of {count}"))
            .child(step("version-after", "right", "What came of it after", at + 1));
        Some(line.into_any_element())
    }

    /// Whether this is the first that the agent does after a prompt.
    fn starts_answer(&self, ix: usize) -> bool {
        let messages = &self.replica.messages;
        let is_prompt = |at: usize| messages.get(at).is_some_and(|m| m.role == Role::User && m.notice().is_none());
        !self.is_page && !is_prompt(ix) && ix.checked_sub(1).is_some_and(is_prompt)
    }

    /// Who answers.
    fn render_head(&self, ix: usize, theme: &Theme) -> AnyElement {
        // In a chat that changed agent, each message says whose it is.
        let own = self.replica.messages[ix].agent.as_deref();
        let agent = own.map_or_else(|| self.replica.current_agent(), |own| self.replica.agent(own));
        let name = agent.map_or_else(|| self.replica.meta.agent.clone(), |agent| agent.name.clone());
        let id = agent.map_or("pi", |agent| &agent.id);
        let line = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .text_size(ui::words(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.muted)
            .child(ui::agent_icon(id, theme).size(px(14.)).text_color(theme.soft))
            .child(name);
        row(px(4.), line.into_any_element())
    }

    /// The files that a tool put here for the user.
    fn render_shown(&mut self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let hover = theme.raised;
        let files = self.replica.messages[ix].shows().into_iter().enumerate().map(|(at, file)| {
            let name = file.path.rsplit(['/', '\\']).next().unwrap_or(&file.path).to_owned();
            let id = |what: &str| SharedString::from(format!("{what} {ix} {at}"));
            let [opens, shows, saves] = [(); 3].map(|()| file.path.clone());
            let button = |what: &'static str| ui::button(id(what), what, theme);
            div()
                .id(id("shown"))
                .px(px(12.))
                .py(px(10.))
                .glass(Glass::Card, 14., theme)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Asked::File(opens.clone()))))
                .flex()
                .items_center()
                .gap(px(11.))
                .child(
                    div()
                        .flex_none()
                        .size(px(34.))
                        .rounded(px(10.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(theme.active)
                        .child(ui::file_icon(&name, theme).size(px(17.))),
                )
                .child(
                    div().flex_1().min_w_0().child(div().truncate().font_weight(FontWeight::MEDIUM).child(name)).child(
                        div().text_size(ui::words(12.5)).text_color(theme.faint).child(crate::files::weight(file.size)),
                    ),
                )
                .child(button("Open").on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(Asked::File(shows.clone()));
                })))
                .child(button("Save").on_click(cx.listener(move |_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(Asked::Save(saves.clone()));
                })))
        });
        div().flex().flex_col().gap_2().children(files.collect::<Vec<_>>()).into_any_element()
    }

    /// The agents that a tool started, each with what it does and asks and the
    /// pictures it made.
    fn render_started(&mut self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let message = self.replica.messages[ix].id.clone();
        let all = self.replica.started_by(&self.replica.messages[ix]);
        let lines = all.into_iter().map(|one| self.render_agent(&message, one, theme, cx));
        let lines: Vec<_> = lines.collect();
        div().flex().flex_col().gap_2().children(lines).into_any_element()
    }

    fn render_agent(
        &mut self,
        message: &str,
        one: tive_core::replica::Block,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use tive_core::replica::BlockState::{Failed, Waiting, Working};
        let id = |what: &str| SharedString::from(format!("{what} {}", one.id));
        let pictures = one.made.iter().map(|path| {
            let name = path.rsplit('/').next().unwrap_or(path).to_owned();
            self.render_picture(picture_id(message, path), name, PICTURE, theme, cx)
        });
        let pictures: Vec<_> = pictures.collect();
        let runs = matches!(one.state, Working | Waiting);
        let seconds = (now_ms() - one.since).max(0) / 1000;
        let time = match seconds {
            _ if one.state != Working || one.since == 0 => String::new(),
            0..60 => format!("{seconds}s"),
            _ => format!("{}m {}s", seconds / 60, seconds % 60),
        };
        let color = match one.state {
            Waiting => theme.working,
            Failed => theme.removed,
            _ => theme.soft,
        };
        let is_code = one.verb.starts_with("wants");
        let sign = div()
            .flex_none()
            .size(px(28.))
            .rounded(px(9.))
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.active)
            .child(ui::agent_icon(&one.agent, theme).size(px(15.)).text_color(color));
        let sentence = div()
            .flex()
            .items_center()
            .gap(px(5.))
            .min_w_0()
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(theme.text).child(one.name.clone()))
            .child(div().flex_none().text_color(theme.muted).child(one.verb.clone()))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.text)
                    .when(is_code, |d| d.font_family(MONO).text_size(ui::words(12.)))
                    .child(one.about.lines().next().unwrap_or_default().to_owned()),
            );
        // What it came to is only worth a line if there is no picture to see.
        let detail = one.detail.split_whitespace().collect::<Vec<_>>().join(" ");
        let detail = Some(detail).filter(|text| !text.is_empty() && !is_code && pictures.is_empty());
        let (opens, stops, again) = (one.id.clone(), one.id.clone(), one.id.clone());
        let answers = one.dialog.as_ref().filter(|_| one.state == Waiting).map(|dialog| {
            let confirms = dialog.method == "confirm";
            let options = if confirms { ["Allow", "Deny"].map(str::to_owned).to_vec() } else { dialog.options.clone() };
            let buttons = options.into_iter().enumerate().map(|(at, option)| {
                let (sid, asked, value) = (one.id.clone(), dialog.id.clone(), option.clone());
                let button = if at == 0 { ui::primary } else { ui::button };
                button(id(&format!("answer {at}")), option, theme).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    let mut answer = json!({"type": "ui_response", "sid": sid, "id": asked});
                    match confirms {
                        true => answer["confirmed"] = (at == 0).into(),
                        false => answer["value"] = value.clone().into(),
                    }
                    this.replica.request(answer);
                    cx.notify();
                }))
            });
            div().mt(px(10.)).ml(px(39.)).flex().flex_wrap().gap_2().children(buttons.collect::<Vec<_>>())
        });
        let hover = theme.raised;
        let dragged = crate::beside::Dragged { sid: one.id.clone(), title: one.name.clone() };
        let card =
            div()
                .id(id("agent"))
                .group("agent")
                .reachable(theme)
                .aria_label(format!("{} {} {}", one.name, one.verb, one.about.lines().next().unwrap_or_default()))
                .px(px(12.))
                .py(px(10.))
                .glass(Glass::Card, 14., theme)
                .cursor_pointer()
                .hover(move |s| s.bg(hover))
                .text_size(ui::words(13.5))
                .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Asked::Agent(opens.clone()))))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(11.))
                        .child(sign)
                        .child(div().flex_1().min_w_0().child(sentence).children(detail.map(|text| {
                            div().truncate().text_size(ui::words(12.5)).text_color(theme.faint).child(text)
                        })))
                        .when(one.state == Working, |d| {
                            d.child(div().flex_none().text_size(ui::words(12.5)).text_color(theme.faint).child(time))
                                .child(ui::working("agent-working", theme))
                        })
                        .when(one.state == Failed, |d| {
                            d.child(ui::button(id("again"), "Try again", theme).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.replica.command(
                                        "block_tell",
                                        json!({"block": again, "text": "Try again.", "tells": true}),
                                    );
                                    cx.notify();
                                },
                            )))
                        })
                        .when(runs, |d| {
                            d.child(ui::icon_button(id("stop"), "stop", theme).size(px(24.)).hint("Stop it").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.replica.command("block_close", json!({"block": stops}));
                                    cx.notify();
                                }),
                            ))
                        }),
                )
                .children(answers);
        div().child(card).children(pictures.into_iter().map(|one| div().mt_2().child(one))).into_any_element()
    }

    fn branch_button(&self, ix: usize, theme: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let id = self.replica.messages[ix].id.clone();
        ui::icon_button(("branch", ix), "fork", theme)
            .size(px(26.))
            .hint("Branch into a new chat")
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(Asked::Branch(id.clone()))))
    }

    /// Finished work folds into one line. Work in progress shows its last steps.
    fn render_activity(&mut self, ix: usize, run: Range<usize>, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let folds = run.len() > FOLD;
        let key = self.run_key(&run);
        let open = self.expanded.contains(&key);
        let live = run.end == self.tail() && self.replica.meta.busy;
        let summary = (folds && ix == run.start).then(|| {
            let end = run.end;
            let summary = self.summarize(run.clone());
            div()
                .id(("run", ix))
                .py(px(3.))
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(ui::words(13.))
                .text_color(theme.muted)
                .cursor_pointer()
                .hover(|s| s.text_color(theme.text))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle(&key, ix, cx);
                    // The answer after it shows its thinking only when open.
                    this.list.remeasure_items(ix..(end + 1).min(this.list.item_count()));
                }))
                .child(summary)
                .child(ui::icon(if open { "down" } else { "right" }, theme).size(px(11.)))
        });
        let messages = &self.replica.messages;
        let is_latest = || match messages[ix].role {
            Role::Tool => messages[ix..run.end].iter().filter(|m| m.role == Role::Tool).count() <= FOLD,
            _ => messages[ix].is_streaming,
        };
        let shown = !folds || open || (live && is_latest());
        let step = shown.then(|| match self.replica.messages[ix].role {
            Role::Tool => Some(self.render_tool(ix, theme, cx)),
            _ => self.render_thinking(ix, theme, cx),
        });
        let step = step.flatten();
        if summary.is_none() && step.is_none() {
            return div().into_any_element();
        }
        row(px(1.), div().children(summary).children(step).into_any_element())
    }

    /// "Edited 2 files, ran 5 commands".
    fn summarize(&self, run: Range<usize>) -> String {
        let (mut edited, mut read) = (HashSet::new(), HashSet::new());
        let (mut commands, mut others) = (0, 0);
        for message in &self.replica.messages[run] {
            let path = message.tool_path.as_deref().unwrap_or_default();
            match message.tool_name.as_deref() {
                Some("edit" | "write") => drop(edited.insert(path)),
                Some("read") => drop(read.insert(path)),
                Some("bash") => commands += 1,
                Some(_) => others += 1,
                None => {}
            }
        }
        let count = |n: usize, verb: &str, one: &str| {
            (n > 0).then(|| format!("{verb} {n} {one}{}", if n == 1 { "" } else { "s" }))
        };
        let parts = [
            count(edited.len(), "edited", "file"),
            count(read.len(), "read", "file"),
            count(commands, "ran", "command"),
            count(others, "used", "other tool"),
        ];
        let summary = parts.into_iter().flatten().collect::<Vec<_>>().join(", ");
        if summary.is_empty() { "Thought".into() } else { crate::palette::capitalized(&summary) }
    }
}

/// `TIVE_FRAMES=1`: reports every 300 frames how far apart they are while an answer is written.
fn note_frame(is_writing: bool) {
    thread_local!(static FRAMES: RefCell<(Option<Instant>, Vec<f64>)> = RefCell::default());
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("TIVE_FRAMES").is_some());
    if !*ON {
        return;
    }
    FRAMES.with_borrow_mut(|(last, frames)| {
        let now = Instant::now();
        let before = std::mem::replace(last, is_writing.then_some(now));
        frames.extend(before.map(|before| (now - before).as_secs_f64() * 1000.));
        if frames.len() == 300 {
            frames.sort_by(f64::total_cmp);
            let slow = frames.iter().filter(|ms| **ms > 25.).count();
            eprintln!(
                "frames p50 {:.1} p95 {:.1} p99 {:.1} max {:.1} ms, {slow} over 25",
                frames[150], frames[285], frames[297], frames[299]
            );
            frames.clear();
        }
    });
}

/// The same while the system saves power, without words that appear softly.
const CALM: std::time::Duration = std::time::Duration::from_millis(110);
/// How long until more of an answer is shown: every other frame.
const TICK: std::time::Duration = std::time::Duration::from_millis(28);
/// A little less, as a frame can come early.
const STEP: f64 = 0.025;

/// Room for what is above an answer in its row, which its parts are not counted from.
const MARGIN: f32 = 200.;

/// The part of the list in sight: the message at the top, how much of that is
/// above it, and how high it is.
#[derive(Clone, Copy, Default)]
struct Sight {
    top: (usize, f32),
    height: f32,
    /// The end is in sight, wherever that is by now.
    at_end: bool,
}

impl Sight {
    fn of(list: &ListState) -> Self {
        let top = list.logical_scroll_top();
        Self {
            top: (top.item_ix, f32::from(top.offset_in_item)),
            height: f32::from(list.viewport_bounds().size.height),
            at_end: list.is_following_tail() || top.item_ix >= list.item_count(),
        }
    }
}

/// Where the parts of the answer being written begin, from the top of the first.
#[derive(Default)]
struct Parts {
    tops: Vec<f32>,
    fits: (Pixels, f32),
}

impl Parts {
    /// Forgets everything when text wraps in other places than before.
    fn fit(&mut self, width: Pixels, text: f32) {
        if self.fits != (width, text) {
            *self = Self { tops: Vec::new(), fits: (width, text) };
        }
    }

    fn note(&mut self, drawn: &[usize], bounds: &[gpui::Bounds<Pixels>]) {
        let Some(first) = bounds.first() else { return };
        for (part, bounds) in drawn.iter().zip(bounds) {
            if self.tops.len() <= *part {
                self.tops.resize(part + 1, f32::NAN);
            }
            self.tops[*part] = f32::from(bounds.top() - first.top());
        }
    }

    /// The stretches of parts nobody sees, and the room they take. Only what
    /// will stay as it is counts.
    fn out_of_sight(&self, blocks: &[Block], settled: usize, sight: Sight, ix: usize) -> Vec<(Range<usize>, f32)> {
        let known = settled.min(self.tops.len().saturating_sub(1));
        let Some(end) = self.tops.last().filter(|_| sight.height > 0.) else { return Vec::new() };
        let from = match () {
            () if sight.at_end => end - sight.height,
            () if sight.top.0 == ix => sight.top.1,
            () if sight.top.0 < ix => 0.,
            () => *end,
        };
        let (from, to) = (from - MARGIN, from + sight.height + MARGIN);
        let mut hidden: Vec<(Range<usize>, f32)> = Vec::new();
        for part in 0..known {
            let (top, bottom) = (self.tops[part], self.tops[part + 1]);
            // A picture can still change its size.
            let is_hidden = (bottom < from || top > to) && !matches!(blocks[part], Block::Picture { .. });
            if !is_hidden || top.is_nan() || bottom.is_nan() {
                continue;
            }
            match hidden.last_mut() {
                Some((run, height)) if run.end == part => {
                    run.end += 1;
                    *height = bottom - self.tops[run.start];
                }
                _ => hidden.push((part..part + 1, bottom - top)),
            }
        }
        hidden
    }
}

/// How far each new word is from being there, in the parts of a message.
fn fading(stream: &Stream, blocks: &[Block], ix: usize) -> HashMap<Fragment, Vec<(Range<usize>, HighlightStyle)>> {
    let mut fading: HashMap<Fragment, Vec<_>> = HashMap::new();
    let fresh: Vec<_> = stream.fresh(seconds()).filter(|(_, there)| *there < 1.).collect();
    let Some(first) = fresh.iter().map(|(range, _)| range.start).min() else { return fading };
    let mut start = 0;
    for (part, block) in blocks.iter().enumerate() {
        let end = start + block.length();
        if end <= first {
            start = end;
            continue;
        }
        let text = block.plain();
        for (range, there) in &fresh {
            let (from, to) = (range.start.max(start), range.end.min(end));
            if from < to && text.is_char_boundary(from - start) && text.is_char_boundary(to - start) {
                let style = HighlightStyle { fade_out: Some(1. - there), ..HighlightStyle::default() };
                fading.entry((ix, part)).or_default().push((from - start..to - start, style));
            }
        }
        start = end;
    }
    fading
}

/// A mouse wheel turns in steps, which are run through as a trackpad would.
#[derive(Default)]
struct Wheel {
    /// Where all steps so far lead, and how far that has come, in points.
    target: f32,
    place: Glide,
    was: f32,
}

/// Paths inside the project without the folder everyone knows they are in.
fn within_project(text: &str, project: &str) -> String {
    let folder = format!("{}/", project.trim_end_matches('/'));
    if folder.len() < 3 {
        return text.to_owned();
    }
    let mut short = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(&folder) {
        let (before, after) = rest.split_at(at);
        // macOS has `/private/tmp` for `/tmp`.
        let start = before.strip_suffix("/private").unwrap_or(before);
        let begins = !start.ends_with(|c: char| c.is_alphanumeric() || "/._-~".contains(c));
        short.push_str(if begins { start } else { before });
        if !begins {
            short.push_str(&folder);
        }
        rest = &after[folder.len()..];
    }
    short + rest
}

/// The most room a picture takes, in points.
const PICTURE: (f32, f32) = (620., 460.);
/// And one that the user sent.
const ATTACHED: (f32, f32) = (360., 280.);

fn file_label(name: String, theme: &Theme) -> AnyElement {
    let row = div().flex().items_center().gap_2().text_size(ui::words(12.)).text_color(theme.muted);
    row.child(ui::file_icon(&name, theme)).child(name).into_any_element()
}

/// A picture no larger than it is shown: a screenshot takes 9 MB as it is.
pub fn decode_picture(data: &str, most: (f32, f32)) -> Option<Arc<RenderImage>> {
    picture_of(&base64::engine::general_purpose::STANDARD.decode(data).ok()?, most)
}

pub fn picture_of(bytes: &[u8], most: (f32, f32)) -> Option<Arc<RenderImage>> {
    let mut picture = image::load_from_memory(bytes).ok()?;
    let (width, height) = ((most.0 * 2.) as u32, (most.1 * 2.) as u32);
    if picture.width() > width || picture.height() > height {
        picture = picture.resize(width, height, image::imageops::FilterType::Triangle);
    }
    let mut pixels = picture.into_rgba8();
    // GPUI wants blue first.
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

/// Steps shown as they are; longer stretches fold.
const FOLD: usize = 3;

/// A row of the transcript, on its reading column.
fn row(gap: Pixels, content: AnyElement) -> AnyElement {
    div()
        .w_full()
        .flex()
        .justify_center()
        .px_6()
        .py(gap)
        .child(div().w_full().max_w(px(COLUMN)).child(content))
        .into_any_element()
}

fn activity_row(
    id: (&'static str, usize),
    icon: &'static str,
    label: impl Into<SharedString>,
    theme: &Theme,
) -> gpui::Stateful<gpui::Div> {
    let theme = *theme;
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .py(px(2.))
        .text_size(ui::words(13.))
        .text_color(theme.muted)
        .cursor_pointer()
        .hover(move |s| s.text_color(theme.text))
        .child(ui::icon(icon, &theme).size(px(13.)).text_color(theme.faint))
        .child(div().flex_none().child(label.into()))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Icon and name for a tool.
fn tool_label(name: &str) -> (&'static str, String) {
    match name {
        "bash" => ("terminal", "Shell".into()),
        "read" => ("file", "Read".into()),
        "edit" => ("edit", "Edit".into()),
        "write" => ("edit", "Write".into()),
        "grep" | "find" | "ls" => ("search", "Search".into()),
        name if name.contains("search") || name.contains("browser") => {
            ("globe", crate::palette::capitalized(&name.replace('_', " ")))
        }
        name => ("tool", crate::palette::capitalized(&name.replace('_', " "))),
    }
}

/// The word around a byte offset.
fn word_at(text: &str, offset: usize) -> Range<usize> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let offset = (0..=offset.min(text.len())).rev().find(|ix| text.is_char_boundary(*ix)).unwrap_or(0);
    let start =
        text[..offset].char_indices().rev().take_while(|(_, c)| is_word(*c)).last().map_or(offset, |(ix, _)| ix);
    let end = text[offset..].find(|c| !is_word(c)).map_or(text.len(), |len| offset + len);
    start..end
}

impl Render for Transcript {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::new(window.appearance());
        self.painted.borrow_mut().clear();
        self.width = self.list.viewport_bounds().size.width;
        let size = cx.global::<Prefs>().text_size;
        self.sight = Sight::of(&self.list);
        self.parts.borrow_mut().fit(self.width, size);
        self.write_on(cx);
        note_frame(self.live.is_some());
        self.roll(window, cx);
        if self.list.logical_scroll_top().item_ix < 20 && self.replica.load_earlier() {
            self.send_soon(cx);
        }
        let row = cx.processor(move |this: &mut Self, ix: usize, window: &mut Window, cx| {
            let row = this.render_message(ix, &theme, cx);
            // Only while someone listens, as it is all of the text once more.
            match window.is_a11y_active().then(|| this.said(ix)).flatten() {
                Some(said) => {
                    let row = div().w_full().child(row);
                    row.id(("message", ix)).role(gpui::Role::Article).aria_label(said).into_any_element()
                }
                None => row,
            }
        });
        div()
            .size_full()
            .id("transcript")
            .key_context("Transcript")
            .track_focus(&self.focus)
            .map(|d| match &self.lifts {
                Some(text) => {
                    let text = DraggedText { text: text.clone(), language: None };
                    d.cursor_grab().on_drag(text, |text, _, _, cx| cx.new(|_| text.clone()))
                }
                None => d.cursor_text(),
            })
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .text_size(px(size))
            .line_height(px((size * 1.57).round()))
            .text_color(theme.text)
            .child(self.render_lead())
            .child(list(self.list.clone(), row).size_full())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn what_is_out_of_sight_keeps_its_room() {
        use super::{Block, Parts, Sight};
        let blocks: Vec<Block> = tive_core::markdown::parse(&"some words\n\n".repeat(40));
        let parts = Parts { tops: (0..40).map(|ix| ix as f32 * 100.).collect(), ..Parts::default() };
        let hidden = |sight| parts.out_of_sight(&blocks, 38, sight, 3);
        let at = |ix, offset| Sight { top: (ix, offset), height: 500., at_end: false };
        // The last 500, and a margin above that.
        assert_eq!(hidden(Sight { at_end: true, ..at(4, 0.) }), [(0..31, 3100.)]);
        // Scrolled to somewhere in the middle, there is something on both sides.
        assert_eq!(hidden(at(3, 2000.)), [(0..17, 1700.), (28..38, 1000.)]);
        assert_eq!(hidden(at(2, 0.)), [(8..38, 3000.)]);
        // Nothing is known before it was drawn.
        assert!(Parts::default().out_of_sight(&blocks, 38, at(3, 0.), 3).is_empty());
    }

    #[test]
    fn only_whole_paths_are_shortened() {
        let short = |text| super::within_project(text, "/tmp/repo");
        assert_eq!(short("cat /tmp/repo/a.txt > '/tmp/repo/b'"), "cat a.txt > 'b'");
        assert_eq!(short("tail /private/tmp/repo/a"), "tail a");
        assert_eq!(short("ls /old/tmp/repo/a"), "ls /old/tmp/repo/a");
        assert_eq!(super::within_project("ls /a", "/"), "ls /a");
    }
}
