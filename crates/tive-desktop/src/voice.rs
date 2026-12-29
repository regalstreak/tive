//! Dictation: while someone speaks, a wave takes the place of the message box, and
//! then what they said is in it. The bridge writes it down (`speech.rs` there).

use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use gpui::{
    AnimationExt as _, AnyElement, Context, Entity, FontWeight, Keystroke, Window, canvas, div, fill, point,
    prelude::*, px, size,
};
use serde_json::{Value, json};
use tive_core::replica::SpeechModel;

use crate::glass::{Glass, Material as _};
use crate::input::{InputEvent, TextInput};
use crate::lang::tr;
use crate::mic::Mic;
use crate::motion;
use crate::prefs::Prefs;
use crate::settings::SettingsTab;
use crate::theme::Theme;
use crate::ui::{self, Hinted as _, Reachable as _};
use crate::workspace::{Page, Workspace};

/// Of the box while someone speaks: one line, as the message box is when empty.
pub const HEIGHT: f32 = 52.;
/// Someone who forgot about it should not fill the disk.
const LONGEST: Duration = Duration::from_secs(10 * 60);
/// Of one bar of the wave, and from one to the next.
const BAR: (f32, f32) = (3., 5.5);
/// The dictation of the system, which types by itself.
pub const OF_SYSTEM: &str = "system";

pub struct Voice {
    /// The chat it is for, and whether it is sent without being looked at.
    sid: Option<String>,
    sends: bool,
    /// Tells its answer from one that is no longer wanted.
    id: String,
    stage: Stage,
    /// As it was at the end, to be seen while it is written down.
    wave: Vec<f32>,
}

enum Stage {
    Listening(Mic),
    Writing { audio: Vec<u8>, since: Instant },
    Failed { audio: Vec<u8>, why: String },
}

/// The key for a service, being typed.
pub struct KeyField {
    input: Entity<TextInput>,
    _events: gpui::Subscription,
}

/// The model that listens on this computer alone, if it is not that of all devices.
fn own_model(cx: &gpui::App) -> Option<String> {
    let chosen = &cx.global::<Prefs>().dictation;
    (!chosen.is_empty() && chosen != OF_SYSTEM).then(|| chosen.clone())
}

impl Voice {
    /// How loud it was for so long, if it listens, and whether it is being written down.
    pub fn hears(&self, lately: Duration) -> (Option<f32>, bool) {
        match &self.stage {
            Stage::Listening(mic) => {
                let beats = (lately.as_millis() / crate::mic::BEAT.as_millis()) as usize;
                (Some(mic.levels(beats).0.into_iter().fold(0., f32::max)), false)
            }
            Stage::Writing { .. } => (None, true),
            Stage::Failed { .. } => (None, false),
        }
    }

    pub fn has_failed(&self) -> bool {
        matches!(self.stage, Stage::Failed { .. })
    }
}

fn clock(time: Duration) -> String {
    format!("{}:{:02}", time.as_secs() / 60, time.as_secs() % 60)
}

fn weight(bytes: u64) -> String {
    if bytes < 1_000_000_000 { format!("{} MB", bytes / 1_000_000) } else { format!("{:.1} GB", bytes as f64 / 1e9) }
}

/// What was there, and what was said after it.
fn joined(before: &str, said: &str) -> String {
    let before = before.trim_end();
    if before.is_empty() { said.to_owned() } else { format!("{before} {said}") }
}

impl Workspace {
    /// Starts to listen, or ends and leaves what was said in the message box.
    pub fn toggle_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.voice.as_ref().map(|voice| &voice.stage) {
            Some(Stage::Listening(_)) => self.finish_voice(false, cx),
            Some(_) => {}
            None => self.start_voice(window, cx),
        }
    }

    pub fn start_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wants_voice = false;
        if self.page != Page::Chat || self.voice.is_some() {
            return;
        }
        if cfg!(mac) && cx.global::<Prefs>().dictation == OF_SYSTEM {
            return self.composer.iter().for_each(crate::mac::Composer::dictate);
        }
        let replica = &self.transcript.read(cx).replica;
        if !replica.connected {
            return self.show_toast("Your computer writes down what you say, and cannot be reached".into(), cx);
        }
        let Some(speech) = &replica.speech else {
            // It says so in a moment, and then this goes on.
            self.wants_voice = true;
            return self.request(json!({"type": "speech"}), cx);
        };
        let own = own_model(cx);
        // Whoever chose one for this computer knows where it is.
        let news = speech.news.clone().filter(|_| own.is_none());
        let model = own.or_else(|| speech.model.clone());
        // An older bridge leaves it to the user to choose from what is ready.
        let none_ready = speech.models.iter().all(|model| model.state != "ready");
        if model.is_none() && none_ready && cfg!(mac) {
            Prefs::change(cx, |prefs| prefs.dictation = OF_SYSTEM.into());
            let which = "Dictating with macOS, in one language at a time. There are better ones in Settings, Dictation";
            self.show_toast(which.into(), cx);
            return self.composer.iter().for_each(crate::mac::Composer::dictate);
        }
        if model.is_none() {
            self.settings_tab = SettingsTab::Dictation;
            self.show_page(Page::Settings, window, cx);
            return;
        }
        #[cfg(mac)]
        if let Some(why) = crate::mac::microphone_refused() {
            return self.show_toast(why.into(), cx);
        }
        let sid = self.transcript.read(cx).replica.open.clone();
        self.request(json!({"type": "speech_warm"}), cx);
        if let Some(news) = news {
            self.show_toast(news, cx);
            self.request(json!({"type": "speech_set", "told": model}), cx);
        }
        self.voice = Some(Voice {
            sid,
            sends: false,
            id: uuid::Uuid::new_v4().simple().to_string(),
            stage: Stage::Listening(Mic::listen()),
            wave: Vec::new(),
        });
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn finish_voice(&mut self, sends: bool, cx: &mut Context<Self>) {
        // What goes into the message box is for the hands, which ends talking.
        match &mut self.talking {
            Some(talking) if sends => talking.talk.sent(),
            _ => self.talking = None,
        }
        let Some(mut voice) = self.voice.take() else { return };
        let Stage::Listening(mic) = voice.stage else {
            // It is known by then whether it is to be sent.
            voice.sends |= sends;
            self.voice = Some(voice);
            return cx.notify();
        };
        voice.wave = mic.levels(400).0;
        voice.sends = sends;
        voice.stage = Stage::Writing { audio: mic.finish(), since: Instant::now() };
        self.voice = Some(voice);
        self.write_down(cx);
    }

    fn write_down(&mut self, cx: &mut Context<Self>) {
        let Some(Voice { sid, id, stage: Stage::Writing { audio, .. }, .. }) = &self.voice else { return };
        let command = json!({"type": "transcribe", "id": id, "sid": sid, "mime": "audio/wav",
            "data": BASE64_STANDARD.encode(audio), "model": own_model(cx)});
        self.request(command, cx);
        cx.notify();
    }

    pub fn cancel_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.voice = None;
        if self.talking.take().is_some() {
            self.voice_aloud = None;
        }
        self.focus_main(window, cx);
        cx.notify();
    }

    /// `transcribed`: what was said, or why it is not known.
    pub fn voice_written(&mut self, frame: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut voice) = self.voice.take_if(|voice| frame["id"] == *voice.id) else { return };
        cx.notify();
        let Some(said) = frame["text"].as_str() else {
            let why = frame["problem"].as_str().unwrap_or("It could not be written down").to_owned();
            if let Stage::Writing { audio, .. } = voice.stage {
                voice.stage = Stage::Failed { audio, why };
                self.voice = Some(voice);
            }
            return;
        };
        if self.transcript.read(cx).replica.open != voice.sid {
            // Another chat has the message box now.
            if let Some(sid) = voice.sid {
                let draft = self.drafts.entry(sid).or_default();
                *draft = joined(draft, said);
                self.show_toast("What you said waits in its chat".into(), cx);
            }
            return;
        }
        let Some(composer) = &self.composer else { return };
        let text = joined(&composer.text(), said);
        composer.set_text(if voice.sends { "" } else { &text });
        if voice.sends && !text.is_empty() {
            self.send(&text, window, cx);
        }
        self.focus_main(window, cx);
    }

    /// The bridge does not answer any more, so what was asked of it is lost. What
    /// was said is not.
    pub fn voice_interrupted(&mut self) {
        let Some(mut voice) = self.voice.take() else { return };
        voice.stage = match voice.stage {
            Stage::Writing { audio, .. } => {
                Stage::Failed { audio, why: "Your computer went away. What you said is still here".into() }
            }
            stage => stage,
        };
        self.voice = Some(voice);
    }

    /// Keys mean something else while the message box is away. Returns whether this one did.
    pub fn voice_key(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        if self.voice.is_none() || key.modifiers.platform || key.modifiers.control {
            return false;
        }
        match &*key.key {
            "enter" => self.finish_voice(true, cx),
            "space" => self.finish_voice(false, cx),
            _ => return false,
        }
        true
    }

    /// Nobody is listened to out of sight, or for ever.
    pub fn mind_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Voice { sid, stage: Stage::Listening(mic), .. }) = &self.voice else { return };
        let (problem, lasts) = (mic.problem(), mic.lasts());
        let is_away = self.page != Page::Chat || self.transcript.read(cx).replica.open != *sid;
        if let Some(why) = problem {
            self.cancel_voice(window, cx);
            self.show_toast(why, cx);
        } else if is_away || lasts > LONGEST {
            self.finish_voice(false, cx);
        }
    }

    /// Whether that is there in the place of the message box.
    pub fn has_voice_bar(&self) -> bool {
        self.voice.is_some() || self.talking.is_some()
    }

    pub fn render_voice(&self, theme: Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.page != Page::Chat || !self.has_voice_bar() {
            return None;
        }
        let at = self.composer_at;
        let round = |id: &'static str, icon: &'static str, tip: &'static str| {
            ui::icon_button(id, icon, &theme).size(px(32.)).rounded_full().hint(tip)
        };
        let cancel =
            round("voice-cancel", "close", "Throw it away (Esc)").on_click(cx.listener(|this, _, window, cx| {
                this.cancel_voice(window, cx);
            }));
        let send = div()
            .id("voice-send")
            .reachable(&theme)
            .aria_label("Send")
            .flex_none()
            .size(px(32.))
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .hover(|s| s.opacity(0.85))
            .hint("Send it as it is (Return)")
            .on_click(cx.listener(|this, _, _, cx| this.finish_voice(true, cx)))
            .child(gpui::img(ui::bead()).absolute().inset_0().size_full())
            .child(ui::icon("arrow-up", &theme).relative().text_color(gpui::white()));
        let note = |text: String| div().flex_none().text_size(ui::words(12.5)).text_color(theme.muted).child(text);
        let doing = self.talking.as_ref().map(|talking| talking.talk.doing());
        let content = match self.voice.as_ref().map(|voice| (voice, &voice.stage)) {
            // The agent has the word.
            None => {
                let now = round("talk-now", "mic", "Say something now")
                    .glass(Glass::Quiet, 16., &theme)
                    .on_click(cx.listener(|this, _, window, cx| this.talk_now(window, cx)));
                vec![
                    cancel.into_any_element(),
                    ui::working("talk-works", &theme).into_any_element(),
                    div()
                        .flex_1()
                        .text_size(ui::words(13.))
                        .text_color(theme.muted)
                        .child(doing.unwrap_or_default())
                        .into_any_element(),
                    now.into_any_element(),
                ]
            }
            Some((_, Stage::Listening(mic))) => {
                window.request_animation_frame();
                let (levels, along) = mic.levels(400);
                let stop = round("voice-stop", "stop", "Stop, and put it in the message (Space)")
                    .glass(Glass::Quiet, 16., &theme)
                    .on_click(cx.listener(|this, _, _, cx| this.finish_voice(false, cx)));
                let time = note(clock(mic.lasts())).w(px(34.)).text_right();
                vec![
                    cancel.into_any_element(),
                    wave(levels, along, None, &theme).into_any_element(),
                    time.into_any_element(),
                    stop.into_any_element(),
                    send.into_any_element(),
                ]
            }
            Some((voice, Stage::Writing { since, .. })) => {
                window.request_animation_frame();
                let doing = if voice.sends { "Sending…" } else { "Writing…" };
                vec![
                    cancel.into_any_element(),
                    wave(voice.wave.clone(), 0., Some(since.elapsed()), &theme).into_any_element(),
                    note(doing.into()).pr(px(8.)).into_any_element(),
                ]
            }
            Some((_, Stage::Failed { why, .. })) => {
                let again = ui::button("voice-again", "Try again", &theme).on_click(cx.listener(|this, _, _, cx| {
                    let Some(voice) = &mut this.voice else { return };
                    if let Stage::Failed { audio, .. } = &mut voice.stage {
                        let audio = std::mem::take(audio);
                        voice.stage = Stage::Writing { audio, since: Instant::now() };
                        this.write_down(cx);
                    }
                }));
                let settings =
                    ui::button("voice-settings", "Settings", &theme).on_click(cx.listener(|this, _, window, cx| {
                        this.settings_tab = SettingsTab::Dictation;
                        this.show_page(Page::Settings, window, cx);
                    }));
                vec![
                    cancel.into_any_element(),
                    div().flex_1().min_w_0().truncate().text_size(ui::words(13.)).child(why.clone()).into_any_element(),
                    settings.into_any_element(),
                    div().pr(px(4.)).child(again).into_any_element(),
                ]
            }
        };
        let bar = div()
            .absolute()
            .left(px(at.left))
            .top(px(at.top))
            .w(px(at.width))
            .h(px(HEIGHT))
            .occlude()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .glass(Glass::Menu, 24., &theme)
            .text_color(theme.text)
            .children(content);
        Some(bar.with_animation("voice", motion::fade(), |d, t| d.opacity(t)).into_any_element())
    }

    // --- settings ---

    fn edit_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| TextInput::new("Paste your key for the Gemini API", "", cx));
        let events = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::Submit => this.save_key(window, cx),
            InputEvent::Cancel => {
                this.speech_key = None;
                this.focus_main(window, cx);
                cx.notify();
            }
            _ => {}
        });
        window.focus(&gpui::Focusable::focus_handle(input.read(cx), cx), cx);
        self.speech_key = Some(KeyField { input, _events: events });
        cx.notify();
    }

    fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.speech_key.take() else { return };
        self.focus_main(window, cx);
        let key = field.input.read(cx).text().trim().to_owned();
        if !key.is_empty() {
            self.show_toast("Asking Google whether the key works…".into(), cx);
            Prefs::change(cx, |prefs| prefs.dictation.clear());
            self.request(json!({"type": "speech_set", "key": key, "model": "gemini"}), cx);
        }
        cx.notify();
    }

    pub fn render_dictation(&self, theme: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let replica = &self.transcript.read(cx).replica;
        let keys = crate::keys::find("voice").map(|s| s.display(cx.global::<Prefs>())).unwrap_or_default();
        let press = match keys.is_empty() {
            true => "Press the microphone and speak, in any language.".to_owned(),
            false => format!("Press the microphone or {keys} and speak, in any language."),
        };
        // Whoever pressed it before anything was chosen is brought here.
        let is_open = replica.speech.as_ref().is_none_or(|speech| speech.model.is_some());
        let about =
            if is_open { press } else { format!("Choose what listens to you, once for all your devices. {press}") };
        let page =
            ui::page("Dictation", &theme).child(div().mt(px(-8.)).mb(px(14.)).text_color(theme.muted).child(format!(
                "{about} {} turns it into text, also for your phone.",
                if self.is_here() { "This computer".into() } else { self.computer_name(cx) }
            )));
        let Some(speech) = replica.speech.clone() else {
            return page.child(ui::working("speech", &theme));
        };
        let of_system = cfg!(mac) && cx.global::<Prefs>().dictation == OF_SYSTEM;
        let own = own_model(cx);
        let is_own = own.is_some();
        let chosen = own.or_else(|| speech.model.clone()).filter(|_| !of_system);
        let mut rows: Vec<_> = Vec::new();
        for model in &speech.models {
            let is_chosen = chosen.as_ref() == Some(&model.id);
            rows.push(self.render_speech_model(model, is_chosen, theme, cx));
            if model.id == "gemini"
                && let Some(field) = &self.speech_key
            {
                rows.push(self.render_key(field, theme, cx));
            }
        }
        if cfg!(mac) {
            let control = used(of_system, "system", &theme).on_click(cx.listener(|this, _, window, cx| {
                this.focus_main(window, cx);
                Prefs::change(cx, |prefs| prefs.dictation = OF_SYSTEM.into());
            }));
            let detail = "One language at a time, the one of your Mac. Only here, not on your phone".to_owned();
            let icon = ui::icon("mic", &theme);
            rows.push(crate::settings::row(
                icon,
                "Dictation of macOS".into(),
                detail,
                control.into_any_element(),
                of_system,
                theme,
            ));
        }
        let where_it_goes = match chosen.as_deref() {
            Some("gemini") => {
                "What you say goes to Google, which Tive tells not to keep it. With a free key, Google may still use it to improve its products. The names of the files in your project go along, so that they are spelled right."
            }
            Some("openrouter") => {
                "What you say goes to Google by way of OpenRouter, and is paid from your balance there. The names of the files in your project go along, so that they are spelled right."
            }
            Some(_) => "What you say stays on this computer.",
            None if of_system => "Apple decides where this is turned into text.",
            None => {
                "Nothing is chosen yet. Gemini is the most accurate; the models on this computer keep what you say to yourself."
            }
        };
        let tidies = (chosen.as_deref() == Some("gemini")).then(|| {
            let tidy = speech.tidy;
            let toggle = ui::toggle("speech-tidy", tidy, &theme).aria_label("Tidy up what I say").on_click(cx.listener(move |this, _, _, cx| {
                this.request(json!({"type": "speech_set", "tidy": !tidy}), cx);
            }));
            let detail = "Leaves out “um” and what you take back. But it also follows what sounds like an order to it, such as “make that shorter”";
            let row = ui::setting("Tidy up what I say", Some(detail.into()), toggle, &theme);
            div().mt(px(14.)).child(ui::card([row.into_any_element()], &theme))
        });
        let alone = chosen.clone().map(|model| {
            let toggle = ui::toggle("speech-own", is_own, &theme).aria_label(tr("Only for this computer")).on_click(
                move |_, _, cx| {
                    let model = if is_own { String::new() } else { model.clone() };
                    Prefs::change(cx, |prefs| prefs.dictation = model);
                },
            );
            let row = ui::setting(
                "Only for this computer",
                Some("Your other devices keep the one they have".into()),
                toggle,
                &theme,
            );
            div().mt(px(14.)).child(ui::card([row.into_any_element()], &theme))
        });
        let words = match &speech.words[..] {
            [] => "Add some".to_owned(),
            [one] => one.clone(),
            [first, more @ ..] => format!("{first} and {} more", more.len()),
        };
        let words =
            ui::button("speech-words", words, &theme).max_w(px(240.)).on_click(cx.listener(|this, _, window, cx| {
                this.show_palette(crate::palette::Kind::SpokenWords, window, cx);
            }));
        let detail =
            "Names and terms that are to be spelled right, on all your devices. They go along with what you say";
        let words = ui::setting("Your own words", Some(detail.into()), words, &theme).into_any_element();
        let words = (!of_system).then(|| div().mt(px(14.)).child(ui::card([words], &theme)));
        page.child(ui::card(rows, &theme))
            .children(words)
            .children(tidies)
            .children(alone)
            .child(div().mt(px(12.)).px(px(4.)).text_size(ui::words(12.)).text_color(theme.faint).child(where_it_goes))
    }

    fn render_speech_model(
        &self,
        model: &SpeechModel,
        is_chosen: bool,
        theme: Theme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = model.id.clone();
        let ask = move |kind: &'static str| {
            let id = id.clone();
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                // The button makes way for another, and would take the keyboard along.
                this.focus_main(window, cx);
                if kind == "speech_download" {
                    // Whoever gets one wants to use it.
                    Prefs::change(cx, |prefs| prefs.dictation.clear());
                }
                this.request(json!({"type": kind, "model": id}), cx);
            })
        };
        let id = model.id.clone();
        let button = |kind: &str, label: String| {
            ui::button(gpui::ElementId::Name(format!("{kind} {}", model.id).into()), label, &theme)
        };
        let controls = match &*model.state {
            "key" => vec![
                button("key", "Add key…".into())
                    .on_click(cx.listener(|this, _, window, cx| this.edit_key(window, cx)))
                    .into_any_element(),
            ],
            "absent" => vec![
                button("get", format!("Download {}", weight(model.size)))
                    .on_click(ask("speech_download"))
                    .into_any_element(),
            ],
            "loading" => vec![
                div()
                    .text_color(theme.muted)
                    .child(format!("{} of {}", weight(model.done), weight(model.size)))
                    .into_any_element(),
                button("stop", "Cancel".into()).on_click(ask("speech_stop")).into_any_element(),
            ],
            _ => {
                let choose = used(is_chosen, &model.id, &theme).on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_main(window, cx);
                    if own_model(cx).is_some() {
                        return Prefs::change(cx, |prefs| prefs.dictation.clone_from(&id));
                    }
                    Prefs::change(cx, |prefs| prefs.dictation.clear());
                    this.request(json!({"type": "speech_set", "model": id}), cx);
                }));
                let remove = (model.size > 0 && !is_chosen).then(|| {
                    button("remove", "Remove".into())
                        .text_color(theme.removed)
                        .on_click(ask("speech_remove"))
                        .into_any_element()
                });
                let forget = model.own_key.then(|| {
                    button("change", "Change key…".into())
                        .on_click(cx.listener(|this, _, window, cx| this.edit_key(window, cx)))
                        .into_any_element()
                });
                forget.into_iter().chain(remove).chain([choose.into_any_element()]).collect()
            }
        };
        let icon = if model.place == "This computer" { "laptop" } else { "globe" };
        let name = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().font_weight(FontWeight::MEDIUM).child(model.name.clone()))
            .when(model.recommended, |d| {
                d.child(
                    div()
                        .px(px(6.))
                        .rounded(px(5.))
                        .bg(theme.accent.opacity(0.18))
                        .text_size(ui::words(11.))
                        .text_color(theme.accent)
                        .child(tr("Recommended")),
                )
            });
        let progress = (model.state == "loading").then(|| {
            let share = (model.done as f32 / model.size.max(1) as f32).clamp(0., 1.);
            div()
                .mt(px(6.))
                .h(px(3.))
                .rounded_full()
                .bg(theme.active)
                .child(div().h_full().rounded_full().bg(theme.accent).w(gpui::relative(share)))
        });
        let detail = format!("{}. {}", model.place, model.detail);
        div()
            .px(px(14.))
            .py(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(crate::settings::tile(ui::icon(icon, &theme), is_chosen, &theme))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(name)
                    .child(div().text_size(ui::words(12.)).text_color(theme.muted).child(detail))
                    .children(progress),
            )
            .child(div().flex_none().flex().items_center().gap_2().children(controls))
            .into_any_element()
    }

    fn render_key(&self, field: &KeyField, theme: Theme, cx: &Context<Self>) -> AnyElement {
        div()
            .px(px(14.))
            .pb(px(12.))
            .pt(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(ui::field(&field.input, &theme))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(ui::words(12.))
                            .text_color(theme.muted)
                            .child(tr("It stays on this computer, readable only by you.")),
                    )
                    .child(
                        ui::button("get-key", "Get a free key", &theme)
                            .on_click(|_, _, cx| cx.open_url("https://aistudio.google.com/apikey")),
                    )
                    .child(
                        ui::primary("save-key", "Save", &theme)
                            .on_click(cx.listener(|this, _, window, cx| this.save_key(window, cx))),
                    ),
            )
            .into_any_element()
    }
}

/// Chooses one of several, or says that it is the one.
fn used(is_chosen: bool, id: &str, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    let id = gpui::ElementId::Name(format!("use {id}").into());
    match is_chosen {
        true => div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(7.))
            .child(tr("In use"))
            .child(ui::icon("check", theme).size(px(13.)).text_color(theme.accent)),
        false => ui::button(id, "Use", theme),
    }
}

/// Bars that move to the left as time goes by, the latest at the right. While it is
/// `written` down they stand still, and a light runs through them.
fn wave(levels: Vec<f32>, along: f32, written: Option<Duration>, theme: &Theme) -> impl IntoElement + use<> {
    let color = theme.text;
    let draw = move |bounds: gpui::Bounds<gpui::Pixels>, (), window: &mut Window, _: &mut gpui::App| {
        let (width, height) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let count = (width / BAR.1) as usize + 1;
        for ix in 0..count {
            let left = width - BAR.0 - (ix as f32 + along) * BAR.1;
            if left < 0. {
                break;
            }
            let level = levels.get(ix).copied().unwrap_or(0.);
            // The newest grows into its place.
            let grown = if ix == 0 && written.is_none() { level * along.max(0.35) } else { level };
            let high = BAR.0 + (height - BAR.0) * grown;
            let place = left / width;
            let light = match written {
                Some(since) => {
                    let at = (since.as_secs_f32() * 0.7).fract() * 1.6 - 0.3;
                    0.28 + 0.62 * (1. - ((place - at) / 0.22).powi(2)).max(0.)
                }
                None if level == 0. => 0.3,
                None => 0.92,
            };
            // Fades out where it leaves.
            let color = color.opacity(light * (place * 5.).min(1.));
            let origin = bounds.origin + point(px(left), px((height - high) / 2.));
            let bar = gpui::Bounds::new(origin, size(px(BAR.0), px(high)));
            window.paint_quad(fill(bar, color).corner_radii(px(BAR.0 / 2.)));
        }
    };
    canvas(|_, _, _| {}, draw).flex_1().h(ui::row(28.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_goes_after_what_is_there() {
        assert_eq!(joined("", "fix it"), "fix it");
        assert_eq!(joined("Please \n", "fix it"), "Please fix it");
        assert_eq!(
            (clock(Duration::from_secs(67)), weight(850_423_456), weight(1_517_290_464)),
            ("1:07".into(), "850 MB".into(), "1.5 GB".into())
        );
    }
}
