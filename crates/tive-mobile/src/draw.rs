//! What changed, as JSON that a phone can draw without thinking.

use serde_json::{Value, json};
use tive_core::chart;
use tive_core::diff::{self, Kind};
use tive_core::highlight::{self, Token, highlight};
use tive_core::kind;
use tive_core::markdown::{self, Block, Marker, Rich, parse, picture_id};
use tive_core::replica::{Change, Replica, SessionRow};
use tive_core::stream::Live;
use tive_proto::{ChatMessage, Role};

pub fn everything(replica: &Replica, live: Option<&Live>) -> Vec<Value> {
    // The open chat first, or none would seem to be open.
    let mut all = vec![status(replica), reset(replica, live), meta(replica), sessions(replica), schedules(replica)];
    all.extend([
        plugins(replica),
        views(replica),
        prompts(replica),
        settings(replica),
        usage(replica),
        updates(replica),
    ]);
    all.extend(replica.seen.keys().filter_map(|id| view(replica, id)));
    all
}

/// The folders in a folder, each with its whole path as that computer writes it.
fn listing(frame: &Value) -> Value {
    let path = frame["path"].as_str().unwrap_or_default();
    let between = if path.contains('\\') { '\\' } else { '/' };
    let whole = |name: &str| format!("{}{between}{name}", path.trim_end_matches(between));
    let folders = frame["entries"].as_array().into_iter().flatten().filter_map(|entry| entry["name"].as_str());
    let folders: Vec<_> = folders.map(|name| json!({"name": name, "path": whole(name)})).collect();
    let up = frame["parent"].as_str().filter(|up| *up != path);
    json!({"t": "listing", "path": frame["path"], "up": up, "folders": folders, "problem": frame["problem"]})
}

pub fn changes(replica: &Replica, live: Option<&Live>, changes: Vec<Change>, out: &mut Vec<Value>) {
    for change in changes {
        let update = match change {
            Change::Status => status(replica),
            Change::Sessions => sessions(replica),
            Change::Meta => meta(replica),
            Change::Reset => reset(replica, live),
            Change::Schedules => schedules(replica),
            Change::Prompts => prompts(replica),
            Change::Issues(issues, problem) => json!({"t": "issues", "issues": issues, "problem": problem}),
            Change::Usage => usage(replica),
            Change::Updates => updates(replica),
            Change::Report(text) => json!({"t": "report", "text": text}),
            Change::SavedTabs => json!({"t": "saved_tabs", "tabs": replica.saved_tabs}),
            Change::Looks => json!({"t": "looks", "looks": replica.looks}),
            Change::ProjectClosed(folder, name) => json!({"t": "project_closed", "folder": folder, "name": name}),
            Change::Accounts => json!({"t": "accounts", "accounts": replica.accounts, "agents": replica.with_accounts}),
            Change::Kit => json!({"t": "kit", "kit": replica.kit}),
            Change::Comments => json!({"t": "comments", "comments": replica.comments}),
            Change::Settings => settings(replica),
            Change::ScheduleSaved => json!({"t": "schedule_saved"}),
            Change::Inserted { at, count } => {
                let messages = replica.messages.get(at..at + count).unwrap_or_default();
                json!({"t": "insert", "at": at, "earlier": replica.earlier, "messages": list(messages, live)})
            }
            // More of it is shown at a pace of its own.
            Change::Updated(at)
                if live.is_some_and(|live| {
                    live.stream.is_behind() && replica.messages.get(at).is_some_and(|message| message.id == live.id)
                }) =>
            {
                continue;
            }
            Change::Updated(at) => match replica.messages.get(at) {
                Some(next) => {
                    // Only the last of several changes to one message counts.
                    if out.last().is_some_and(|last| last["t"] == "update" && last["at"] == at) {
                        out.pop();
                    }
                    json!({"t": "update", "at": at, "message": message(next, live)})
                }
                None => continue,
            },
            Change::Removed(at) => json!({"t": "remove", "at": at}),
            Change::Toast(text) => json!({"t": "toast", "text": text}),
            Change::Asked(frame) if frame["do"] == "open" => {
                json!({"t": "shown", "address": frame["address"], "path": frame["path"], "sid": frame["sid"]})
            }
            Change::Asked(frame) => json!({"t": "toast", "text": frame["text"]}),
            Change::Returns => json!({"t": "returns", "returns": replica.returns}),
            Change::Clients => json!({"t": "clients", "clients": replica.clients}),
            Change::WentBack(text) => json!({"t": "went_back", "text": text}),
            Change::Needs { sid, title, what, .. } => json!({"t": "needs", "sid": sid, "title": title, "what": what}),
            Change::Done { sid, title, snippet } => {
                json!({"t": "done", "sid": sid, "title": title, "snippet": snippet})
            }
            Change::Files { query, files } => json!({"t": "files", "query": query, "files": files}),
            Change::Found { query, chats, complete } => {
                json!({"t": "found", "query": query, "chats": chats, "complete": complete})
            }
            Change::Matches { query, at } => json!({"t": "matches", "query": query, "at": at}),
            Change::Terminals => terminals(replica),
            Change::TerminalClosed(id, name) => json!({"t": "terminal_closed", "terminal": id, "name": name}),
            Change::Pages => pages(replica),
            Change::Page(frame) => json!({"t": "page", "page": frame["page"], "data": frame["data"],
                "width": frame["width"], "height": frame["height"]}),
            Change::TerminalNotice(frame) => {
                let part = |key: &str| frame[key].as_str().filter(|part| !part.is_empty());
                let said = [part("title"), part("text")].into_iter().flatten().collect::<Vec<_>>().join(": ");
                json!({"t": "program_says", "terminal": frame["terminal"], "name": frame["name"], "text": said,
                    "allowed": frame["allowed"] == true})
            }
            // Only asked for on a computer.
            Change::Site(_) => continue,
            // Handled before, as it has more to it than the replica knows.
            Change::Terminal(_)
            | Change::BrowserAsk(_)
            | Change::AppAsk(_)
            | Change::Board
            | Change::Layouts
            | Change::Layout(_)
            | Change::PictureAsk(_) => continue,
            Change::Plugins => plugins(replica),
            Change::Views => views(replica),
            // Only the last of several changes to one view counts.
            Change::View(id) => match view(replica, &id) {
                Some(update) => {
                    out.retain(|earlier| earlier["t"] != "view" || earlier["view"] != update["view"]);
                    update
                }
                None => continue,
            },
            Change::Plugin(frame) => json!({"t": "plugin", "frame": frame}),
            Change::Speech => json!({"t": "speech", "speech": replica.speech}),
            Change::Transcribed(frame) => {
                json!({"t": "transcribed", "id": frame["id"], "text": frame["text"], "problem": frame["problem"]})
            }
            Change::Listing(frame) => listing(&frame),
            Change::Registry(agents, problem) => json!({"t": "registry", "agents": agents, "problem": problem}),
            Change::AgentAdded(name) => json!({"t": "toast", "text": format!("Added {name}. Asking what it offers…")}),
            Change::File(frame) => crate::tools::file(frame),
            Change::Servers(frame) => json!({"t": "servers", "servers": frame["servers"]}),
            Change::Git(frame) => json!({"t": "git", "frame": frame}),
            Change::Blob { blob, mime, data } => json!({"t": "blob", "blob": blob, "mime": mime, "data": data}),
        };
        out.push(update);
    }
}

fn status(replica: &Replica) -> Value {
    json!({"t": "status", "connected": replica.connected, "agents": replica.agents, "missing": replica.missing,
        "defaultCwd": replica.default_cwd})
}

/// Who needs the user, works, is done or was put away, by id. The same on all devices.
pub fn roster(rows: &[SessionRow]) -> Value {
    json!(tive_core::replica::roster(rows).map(|rows| rows.into_iter().map(|row| &row.sid).collect::<Vec<_>>()))
}

fn sessions(replica: &Replica) -> Value {
    let sessions = tive_core::replica::nested(replica.sessions.clone());
    json!({"t": "sessions", "sessions": sessions, "blocks": replica.blocks(), "started": replica.started(),
        "roster": roster(&replica.sessions)})
}

/// Pages of the computer's own browser.
pub fn pages(replica: &Replica) -> Value {
    json!({"t": "pages", "pages": replica.pages, "blocks": replica.blocks()})
}

fn plugins(replica: &Replica) -> Value {
    json!({"t": "plugins", "plugins": replica.plugins, "gallery": replica.gallery, "openers": replica.openers})
}

fn views(replica: &Replica) -> Value {
    json!({"t": "views", "views": replica.views, "blocks": replica.blocks()})
}

/// What a plugin shows, once there is something.
pub fn view(replica: &Replica, id: &str) -> Option<Value> {
    let tree = replica.seen.get(id)?.shown(false);
    (!tree.is_null()).then(|| json!({"t": "view", "view": id, "tree": dressed(&tree)}))
}

/// The same parts, with their text parsed and coloured.
fn dressed(part: &Value) -> Value {
    let mut out = match part {
        Value::Object(map) => map.iter().map(|(key, value)| (key.clone(), dressed(value))).collect::<Value>(),
        Value::Array(all) => return all.iter().map(dressed).collect(),
        other => return other.clone(),
    };
    let text = |key: &str| part[key].as_str().unwrap_or_default();
    match text("type") {
        "markdown" => out["blocks"] = page(text("text")),
        "code" => {
            let lines = highlight::lines(text("text"), text("language")).into_iter();
            out["lines"] = lines.map(|(line, colors)| json!([line, tokens(&line, colors.into_iter())])).collect();
        }
        "diff" => out["lines"] = diff(text("text"), text("path")),
        "chart" => {
            out["plot"] = json!(chart::chart(part));
            out["spoken"] = chart::spoken(part).into();
            // It is in the plot.
            out["series"] = Value::Null;
            return out;
        }
        _ => return out,
    }
    // It is in the lines.
    out["text"] = Value::Null;
    out
}

fn settings(replica: &Replica) -> Value {
    let look = |look: &Option<tive_core::look::Look>| look.as_ref().map(tive_core::look::Look::made_readable);
    json!({"t": "settings", "steers": !replica.waits, "lookDark": look(&replica.look_dark),
        "lookLight": look(&replica.look_light), "tellsDone": !replica.mutes_done, "oneDevice": !replica.all_devices, "tellsNeeds": !replica.mutes_needs, "doneOn": replica.done_on, "needsOn": replica.needs_on,
        "quiet": replica.quiet})
}

fn prompts(replica: &Replica) -> Value {
    json!({"t": "prompts", "prompts": replica.prompts})
}

fn schedules(replica: &Replica) -> Value {
    json!({"t": "schedules", "schedules": replica.schedules})
}

fn terminals(replica: &Replica) -> Value {
    json!({"t": "terminals", "terminals": replica.terminals, "blocks": replica.blocks()})
}

fn updates(replica: &Replica) -> Value {
    json!({"t": "updates", "updates": replica.updates})
}

fn usage(replica: &Replica) -> Value {
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |now| now.as_millis() as i64);
    let plans = replica.plans.iter().map(|plan| {
        let paces = plan.limits.iter().filter_map(|limit| Some((limit.name.clone(), limit.pace(now)?.into())));
        json!({"agent": plan.agent, "name": plan.name, "left": plan.left(now), "paces": Value::Object(paces.collect())})
    });
    json!({"t": "usage", "plans": plans.collect::<Vec<_>>(), "month": replica.month})
}

fn meta(replica: &Replica) -> Value {
    let parent = replica.parent().map(|row| json!({"sid": row.sid, "title": row.title()}));
    json!({"t": "meta", "open": replica.open, "creating": replica.is_creating(), "loading": replica.is_loading(), "unsent": replica.unsent(),
        "meta": replica.meta, "blocks": replica.blocks(), "started": replica.started(), "parent": parent,
        "undone": replica.meta.undone.map(|undone| undone.says()), "going": replica.going.as_ref().map(|going| json!({
            "message": going.message, "files": going.files.len(), "says": going.says(), "stays": going.stays()}))})
}

fn reset(replica: &Replica, live: Option<&Live>) -> Value {
    json!({"t": "reset", "open": replica.open, "loading": replica.is_loading(), "earlier": replica.earlier,
        "messages": list(&replica.messages, live)})
}

fn list(messages: &[ChatMessage], live: Option<&Live>) -> Vec<Value> {
    messages.iter().map(|one| message(one, live)).collect()
}

/// More of the answer being written: its blocks from the first one that changed,
/// and once all of it is shown, the whole message.
pub fn written(replica: &Replica, live: &Live, from: usize) -> Option<Value> {
    let at = replica.messages.iter().rposition(|message| message.id == live.id)?;
    let whole = &replica.messages[at];
    if !live.stream.is_behind() && !whole.is_streaming {
        return Some(json!({"t": "update", "at": at, "message": message(whole, Some(live))}));
    }
    let blocks = live.stream.blocks();
    let blocks: Vec<_> = blocks.iter().skip(from).map(|part| block(part, &whole.id)).collect();
    Some(json!({"t": "write", "at": at, "from": from, "blocks": blocks}))
}

fn message(message: &ChatMessage, live: Option<&Live>) -> Value {
    let live = live.filter(|live| live.id == message.id);
    let blocks: Vec<_> = match message.role {
        _ if live.is_some() => live
            .into_iter()
            .flat_map(|live| live.stream.blocks().iter().map(|part| block(part, &message.id)).collect::<Vec<_>>())
            .collect(),
        Role::Assistant => parse(&message.text).iter().map(|part| block(part, &message.id)).collect(),
        _ => Vec::new(),
    };
    let files = message.attachments.iter().map(|file| {
        json!({"name": file.name, "mime": file.mime_type, "blob": file.blob, "isText": file.is_text, "data": file.data})
    });
    let count = |sign| message.tool_diff.lines().filter(|line| line.starts_with(sign)).count();
    json!({
        "id": message.id, "role": message.role, "text": message.text, "thinking": message.thinking,
        "streaming": message.is_streaming || live.is_some_and(|live| live.stream.is_behind()), "blocks": blocks, "files": files.collect::<Vec<_>>(),
        "tool": message.tool_name, "path": message.tool_path, "command": message.tool_command,
        "agent": message.agent, "starts": message.starts_agents(), "shows": message.shows(), "notice": message.notice(),
        "made": message.is_picture(), "diff": message.tool_diff, "result": message.tool_result, "added": count('+'), "removed": count('-'),
    })
}

fn block(block: &Block, message: &str) -> Value {
    match block {
        Block::Paragraph(text) => rich("p", text),
        Block::Quote(text) => rich("quote", text),
        Block::Heading { level, text } => {
            let mut out = rich("h", text);
            out["level"] = (*level).into();
            out
        }
        Block::Item { depth, marker, text } => {
            let mut out = rich("item", text);
            out["depth"] = (*depth).into();
            out["marker"] = match marker {
                Marker::Bullet => "•".into(),
                Marker::Number(number) => format!("{number}.").into(),
                Marker::Task(true) => "☑".into(),
                Marker::Task(false) => "☐".into(),
                Marker::None => "".into(),
            };
            out
        }
        Block::Code { language, text, tokens: ranges } => {
            json!({"k": "code", "language": language, "text": text, "tokens": tokens(text, ranges.iter().cloned())})
        }
        Block::Table { rows } => {
            let rows = rows.iter().map(|row| row.iter().map(|cell| rich("p", cell)).collect::<Vec<_>>());
            json!({"k": "table", "rows": rows.collect::<Vec<_>>()})
        }
        Block::Picture { path, about } => {
            let name = path.rsplit('/').next().unwrap_or(path);
            let file = json!({"name": name, "mime": "image/*", "blob": picture_id(message, path)});
            json!({"k": "picture", "text": about, "file": file})
        }
        Block::Sound { path, about } => json!({"k": "sound", "text": about, "path": path}),
        Block::Rule => json!({"k": "rule"}),
    }
}

/// Counts UTF-16 units, as strings on phones do, for ascending byte offsets.
struct Units<'a> {
    text: &'a str,
    at: usize,
    units: usize,
}

impl<'a> Units<'a> {
    fn new(text: &'a str) -> Self {
        Self { text, at: 0, units: 0 }
    }

    fn at(&mut self, byte: usize) -> usize {
        if let Some(between) = self.text.get(self.at..byte) {
            self.units += between.encode_utf16().count();
            self.at = byte;
        }
        self.units
    }
}

/// `[start, end, style, link]`, with a letter per style: bold, italic,
/// struck out, code.
fn rich(kind: &str, rich: &Rich) -> Value {
    let mut units = Units::new(&rich.text);
    let spans = rich.spans.iter().map(|span| {
        let (start, end) = (units.at(span.range.start), units.at(span.range.end));
        let style = span.style;
        let letters = [(style.bold, 'b'), (style.italic, 'i'), (style.strike, 's'), (style.code, 'c')];
        let letters: String = letters.into_iter().filter(|(on, _)| *on).map(|(_, letter)| letter).collect();
        json!([start, end, letters, span.link])
    });
    let spans: Vec<_> = spans.collect();
    json!({"k": kind, "text": rich.text, "spans": spans})
}

fn tokens(text: &str, ranges: impl Iterator<Item = (std::ops::Range<usize>, Token)>) -> Vec<Value> {
    let mut units = Units::new(text);
    let name = |token| match token {
        Token::Keyword => "k",
        Token::Type => "t",
        Token::Function => "f",
        Token::String => "s",
        Token::Number => "n",
        Token::Comment => "c",
    };
    ranges.map(|(range, token)| json!([units.at(range.start), units.at(range.end), name(token)])).collect()
}

/// The lines of a file: text and colors of each.
pub fn code(text: &str, path: &str) -> Value {
    let lines = highlight::lines(text, &kind::language(path)).into_iter();
    lines.map(|(line, colors)| json!([line, tokens(&line, colors.into_iter())])).collect()
}

/// A file that is written to be read as a page. Its pictures are only named:
/// they are asked for by the message they are in, and this is none.
pub fn page(text: &str) -> Value {
    let blocks = markdown::parse_page(text).into_iter().map(|part| match part {
        Block::Picture { path, about } => json!({"k": "p", "text": if about.is_empty() { path } else { about }}),
        Block::Sound { about, .. } => json!({"k": "p", "text": about}),
        part => block(&part, ""),
    });
    blocks.collect()
}

/// The lines of a unified diff, coloured.
pub fn diff(diff: &str, path: &str) -> Value {
    let language = kind::language(path);
    let lines = diff::parse(diff).into_iter().map(|line| {
        let kind = match line.kind {
            Kind::Context => " ",
            Kind::Added => "+",
            Kind::Removed => "-",
            Kind::Gap => "~",
        };
        let text = line.text.replace('\t', "    ");
        let colors = tokens(&text, highlight(&text, &language).into_iter());
        json!({"kind": kind, "number": line.number, "text": text, "tokens": colors})
    });
    Value::Array(lines.collect())
}
