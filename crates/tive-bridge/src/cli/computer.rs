//! `tive computer`: the other computers this one knows, how each is reached and
//! whether it is; and what goes between them: `tive copy` and `tive forward`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, bail, ensure};
use serde_json::{Value, json};
use tive_core::computers::{Book, Computer};
use tive_core::ssh::Place;
use tive_proto::link::Link;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};

use super::far::{At, Far, find, list};
use super::help;
use super::out::{Cell, Ink, Out};
use super::words::Words;
use crate::copy::Load;
use crate::failure::{Code, Failure};

pub async fn run(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let action = if words.0.is_empty() { "list".into() } else { words.0.remove(0) };
    if ["rename", "remove"].contains(&&*action) {
        change(|_| ())?;
    }
    match &*action {
        "list" => {
            words.nothing_left("computer")?;
            listed(&Book::load(&list()).computers, out);
            Ok(())
        }
        "add" => add(words, out).await,
        "check" => check(words, out).await,
        "find" => {
            words.nothing_left("computer")?;
            let all = tokio::task::spawn_blocking(tive_core::nearby::all).await?;
            found(&all, out);
            Ok(())
        }
        "rename" => {
            let id = find(&words.next("which computer")?)?.id;
            let name = named(&words.rest())?;
            change(|book| {
                book.computers.iter_mut().filter(|one| one.id == id).for_each(|one| one.name = name.clone())
            })?;
            out.value(&json!({"id": id, "name": name}));
            out.line(format!("it is called {name} now"));
            Ok(())
        }
        "remove" => {
            let gone = find(&words.next("which computer")?)?;
            words.nothing_left("computer")?;
            change(|book| book.computers.retain(|one| one.id != gone.id))?;
            out.value(&json!({"id": gone.id, "removed": true}));
            out.line(format!("{} is not in the list any more", gone.name));
            if gone.ssh().is_none() {
                out.line("It still lets this computer in, until it is removed there: Settings, Devices.");
            }
            Ok(())
        }
        "setup" => super::setup::run(words, out).await,
        _ => Err(help::no_such("computer", &action)),
    }
}

/// An agent does not decide which computers there are.
fn change<T>(change: impl FnOnce(&mut Book) -> T) -> anyhow::Result<T> {
    if super::far::is_agent() {
        bail!(Failure::new(Code::NotAllowed, "only the user changes the list of computers"));
    }
    Ok(Book::change(&list(), change)?.1)
}

/// A name that can stand before a colon.
fn named(name: &str) -> anyhow::Result<String> {
    let name = name.trim();
    let is_good = !name.is_empty() && name.chars().count() <= 40 && !name.contains([':', '/', '\\', '@']);
    ensure!(is_good, Failure::new(Code::BadRequest, "a name is up to 40 letters, without : / \\ or @"));
    Ok(name.to_owned())
}

fn wire(computer: &Computer) -> Value {
    json!({"id": computer.id, "name": computer.name, "way": if computer.ssh().is_some() { "ssh" } else { "key" }})
}

fn listed(all: &[Computer], out: &Out) {
    out.value(&json!({"computers": all.iter().map(wire).collect::<Vec<_>>()}));
    if all.is_empty() {
        out.line("No other computer is known yet: tive computer add user@host");
    }
    let rows: Vec<_> = all.iter().map(|one| vec![Cell::new(one.name.clone()), Cell::dim(one.way())]).collect();
    out.table(&rows, 1);
}

/// Those that could be added.
fn found(all: &[tive_core::nearby::Near], out: &Out) {
    let known = Book::load(&list()).computers;
    let is_known = |address: &str| known.iter().any(|one| one.ssh().is_some_and(|place| place.host.ends_with(address)));
    let wire = |near: &tive_core::nearby::Near| {
        json!({"address": near.address, "name": near.name, "from": near.from, "on": near.is_on,
            "known": is_known(&near.address)})
    };
    out.value(&json!({"computers": all.iter().map(wire).collect::<Vec<_>>()}));
    if all.is_empty() {
        out.line("None is named in your settings of ssh, and there is no Tailscale network here");
    }
    let rows: Vec<_> = all
        .iter()
        .map(|near| {
            let state = match (is_known(&near.address), near.is_on) {
                (true, _) => "in the list",
                (_, Some(true)) => "on",
                (_, Some(false)) => "off",
                _ => "",
            };
            vec![Cell::new(near.address.clone()), Cell::dim(near.from), Cell::dim(state)]
        })
        .collect();
    out.table(&rows, 0);
}

/// `tive computer add user@host`, or the link that another one shows.
async fn add(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let name = words.option("--name")?.map(|name| named(&name)).transpose()?;
    let wanted = words.rest();
    change(|_| ())?;
    if let Some(link) = Link::parse(&wanted) {
        let name = name.unwrap_or(link.name);
        let computer = Computer { id: link.bridge, name, relay: link.relay, code: None };
        let key = change(Book::key)?;
        pair(&computer, link.code, key).await?;
        change(|book| book.add(computer.clone()))?;
        out.value(&wire(&computer));
        out.line(format!("{} is connected: tive --on \"{}\" list", computer.name, computer.name));
        return Ok(());
    }
    let place = Place::parse(&wanted).ok_or_else(|| {
        Failure::new(Code::BadRequest, "say how ssh gets there, as in user@host, or paste the link the other one shows")
    })?;
    let computer = Computer::by_ssh(&place, name);
    ensure!(
        !Book::load(&list()).computers.iter().any(|one| one.name == computer.name && one.id != computer.id),
        Failure::new(
            Code::Conflict,
            format!("another one is called {} already: give this one a --name", computer.name)
        )
    );
    // In the list even if it is off now, or Tive is not there yet.
    change(|book| book.add(computer.clone()))?;
    let reached = Far::connect(computer.clone(), "").await;
    let mut told = wire(&computer);
    told["reached"] = reached.is_ok().into();
    out.value(&told);
    out.line(format!("{} is in the list", computer.name));
    match reached {
        Ok(_) => out.line(format!("and answers: tive --on {} list", computer.name)),
        Err(why) => {
            out.line(format!("but not reached yet: {why:#}"));
            if let Some(next) = why.downcast_ref::<Failure>().and_then(|failure| failure.next.clone()) {
                out.line(format!("  {next}"));
            }
        }
    }
    Ok(())
}

/// The first time, with the code, which lets in the keys of commands as well.
async fn pair(computer: &Computer, code: String, key: [u8; 32]) -> anyhow::Result<()> {
    use tive_core::client::Event;
    let (mut client, _wake, _tunnels) = tive_core::remote::connect(tive_core::remote::Bridge {
        id: computer.id.clone(),
        relay: computer.relay.clone(),
        key,
        name: crate::config::hostname(),
        code: Some(code),
        from_computer: true,
        also: tive_core::computers::command_ids(&key),
    });
    let paired = async {
        loop {
            match client.events.recv().await {
                Some(Event::Frame(_)) => break,
                Some(Event::Refused(why)) => bail!(Failure::new(Code::NotAllowed, why)),
                Some(_) => {}
                None => bail!(Failure::new(Code::Away, "the other computer does not answer")),
            }
        }
        // The keys were said right after; its answer to this comes behind them.
        client.commands.send(json!({"type": "ping"})).ok();
        while let Some(event) = client.events.recv().await {
            if matches!(&event, Event::Frame(frame) if frame["type"] == "pong") {
                break;
            }
        }
        Ok(())
    };
    let late = |_| Failure::new(Code::Timeout, "the other computer does not answer; is its code still shown?");
    tokio::time::timeout(Duration::from_secs(60), paired).await.map_err(late)?
}

/// `tive computer check`: whether each is reached, how, and how fast.
async fn check(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let all = match words.0.is_empty() {
        true => Book::load(&list()).computers,
        false => vec![find(&words.next("which computer")?)?],
    };
    words.nothing_left("computer")?;
    // One after another, as each may ask for a passphrase.
    let (mut rows, mut told) = (Vec::new(), Vec::new());
    for computer in all {
        let mut one = wire(&computer);
        let name = Cell::new(computer.name.clone());
        let looked = async {
            let mut far = Far::connect(computer, "Look whether it is reached").await?;
            let time = far.time().await?;
            anyhow::Ok((time, far.tunnels.is_direct()))
        };
        match looked.await {
            Ok((time, direct)) => {
                let ms = (time.as_secs_f64() * 1000.).round() as u64;
                let how = match one["way"] == "ssh" {
                    true => "by ssh",
                    false if direct == Some(true) => "directly",
                    false => "by way of a relay",
                };
                (one["reached"], one["how"], one["ms"]) = (true.into(), how.into(), ms.into());
                let state = Cell { text: "reached".into(), ink: Ink::Good };
                rows.push(vec![name, state, Cell::new(format!("{how}, {ms} ms there and back"))]);
            }
            Err(why) => {
                (one["reached"], one["why"]) = (false.into(), format!("{why:#}").into());
                rows.push(vec![name, Cell { text: "away".into(), ink: Ink::Bad }, Cell::dim(format!("{why:#}"))]);
            }
        }
        told.push(one);
    }
    out.value(&json!({"computers": told}));
    out.table(&rows, 2);
    let away = told.iter().filter(|one| one["reached"] == false).count();
    ensure!(away == 0, Failure::new(Code::Away, format!("{away} of {} not reached", told.len())));
    Ok(())
}

// --- copying ---

/// `tive copy [--over] FROM... TO`, each here or `computer:path`.
pub async fn copy(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let over = words.flag("--over");
    let to = words.0.pop().filter(|_| !words.0.is_empty());
    let to = to.ok_or_else(|| Failure::new(Code::BadRequest, "say what to copy, and where to"))?;
    if let Some(option) = words.0.iter().chain([&to]).find(|word| word.starts_with("--")) {
        bail!(Failure::new(Code::BadRequest, format!("no idea what “{option}” means; see: tive help copy")));
    }
    let to = At::parse(&to);
    let from: Vec<_> = words.0.iter().map(|word| At::parse(word)).collect();
    let mut ways = Ways::default();
    let first = from.first().map(|from| match from {
        At::Here(path) => path.display().to_string(),
        At::There(name, path) => format!("{name}:{path}"),
    });
    let more = if from.len() > 1 { format!(" and {} more", from.len() - 1) } else { String::new() };
    super::quiet::start("copy", format!("Copy {}{more}", first.unwrap_or_default()));
    let mut made = Vec::new();
    for from in from {
        let what = match (&from, &to) {
            (At::Here(path), At::There(_, to)) => format!("Copy {} to {to}", path.display()),
            (At::There(_, path), At::Here(to)) => format!("Copy {path} from it to {}", to.display()),
            (At::There(_, from), At::There(_, to)) => format!("Copy {from} to {to}"),
            (At::Here(_), At::Here(_)) => String::new(),
        };
        let path = copy_one(&from, &to, over, &what, &mut ways, out).await?;
        out.line(&path);
        made.push(path);
    }
    out.value(&json!({"copied": made}));
    Ok(())
}

/// The computers a copy talks to, each once.
#[derive(Default)]
pub struct Ways(Vec<(String, Far)>);

impl Ways {
    async fn to(&mut self, name: &str, what: &str) -> anyhow::Result<&mut Far> {
        let at = match self.0.iter().position(|(known, _)| known == name) {
            Some(at) => at,
            None => {
                self.0.push((name.to_owned(), Far::to(name, what).await?));
                self.0.len() - 1
            }
        };
        // Frames about chats there arrive all the time.
        self.0[at].1.drain();
        Ok(&mut self.0[at].1)
    }
}

type Stream = tokio::io::Join<tive_core::mux::Reading, tive_core::mux::Writing>;

/// Asks for a path there, or offers to put something at it.
async fn request(far: &Far, method: &str, path: &str, over: bool) -> anyhow::Result<Stream> {
    let (reading, writing) = far.tunnels.files().await?;
    let path = percent_encoding::utf8_percent_encode(path, percent_encoding::NON_ALPHANUMERIC);
    let over = if over { "&over=1" } else { "" };
    let mut stream = tokio::io::join(reading, writing);
    stream.write_all(format!("{method} /copy?path={path}{over} HTTP/1.1\r\nhost: bridge\r\n\r\n").as_bytes()).await?;
    stream.flush().await?;
    Ok(stream)
}

/// The head of an answer, by name. A refusal is an error with its code.
async fn answered<R: AsyncRead + Unpin>(stream: &mut R) -> anyhow::Result<impl Fn(&str) -> Option<String> + use<R>> {
    let mut start = Vec::new();
    while !start.ends_with(b"\r\n\r\n") {
        ensure!(start.len() < 16 << 10, "that is not an answer of Tive");
        let next = stream.read_u8().await;
        start.push(next.map_err(|_| Failure::new(Code::Away, "the other computer went away"))?);
    }
    let start = String::from_utf8_lossy(&start).into_owned();
    if !start.starts_with("HTTP/1.1 20") {
        let mut why = String::new();
        stream.take(16 << 10).read_to_string(&mut why).await?;
        let why: Value = serde_json::from_str(&why).unwrap_or_default();
        let known = "its Tive is too old to copy files this way";
        let code = why["code"].as_str().map_or(Code::Failed, Code::parse);
        let failure = Failure::new(code, format!("there: {}", why["error"].as_str().unwrap_or(known)));
        bail!(if code == Code::Conflict {
            failure.with_next("another name, or --over to replace it")
        } else {
            failure
        });
    }
    Ok(move |name: &str| {
        let line = start.lines().filter_map(|line| line.split_once(": ")).find(|(key, _)| *key == name);
        line.map(|(_, value)| value.trim().to_owned())
    })
}

/// Shows how far it is, to a person who waits.
fn progress(size: u64, out: &Out) -> impl FnMut(u64) + use<> {
    let mut last = 0;
    let shows = !out.json && std::io::IsTerminal::is_terminal(&std::io::stderr()) && size > 4 << 20;
    let mut told = std::time::Instant::now();
    move |done| {
        let part = (done.min(size) * 100).checked_div(size).unwrap_or(100);
        if std::mem::replace(&mut last, part) != part {
            super::quiet::says(None, Some(part));
        }
        if shows && (told.elapsed() > Duration::from_millis(200) || done >= size) {
            told = std::time::Instant::now();
            eprint!("\r{part:>3}% of {} MB{}", size >> 20, if done >= size { "\r\x1b[K" } else { " " });
        }
    }
}

fn skipped(count: usize) {
    if count > 0 {
        eprintln!("left out {count} that are no files, such as sockets");
    }
}

async fn load(path: &Path) -> anyhow::Result<Load> {
    let path = std::path::absolute(path)?;
    let load = tokio::task::spawn_blocking(move || Load::of(&path)).await??;
    skipped(load.skipped);
    Ok(load)
}

pub async fn copy_one(
    from: &At,
    to: &At,
    over: bool,
    what: &str,
    ways: &mut Ways,
    out: &Out,
) -> anyhow::Result<String> {
    match (from, to) {
        (At::Here(from), At::Here(to)) => {
            let (load, to) = (load(from).await?, std::path::absolute(to)?);
            ensure!(!load.holds(&to), Failure::new(Code::BadRequest, "a folder cannot be copied into itself"));
            let (mut output, input) = crate::copy::pipe();
            let packing = tokio::task::spawn_blocking(move || load.write(&mut output));
            let path = tokio::task::spawn_blocking(move || crate::copy::unpack(input, &to, over)).await??;
            packing.await??;
            Ok(path.display().to_string())
        }
        (At::Here(from), At::There(name, to)) => {
            let load = load(from).await?;
            let far = ways.to(name, what).await?;
            let (reading, mut writing) = request(far, "PUT", &far.place(to)?, over).await?.into_inner();
            let told = progress(load.size, out);
            let sending = async {
                crate::copy::send(load, &mut writing, told).await?;
                anyhow::Ok(writing.shutdown().await?)
            };
            finish(sending, reading, name).await
        }
        (At::There(name, from), At::Here(to)) => {
            let far = ways.to(name, what).await?;
            let mut stream = request(far, "GET", &far.place(from)?, false).await?;
            let about = answered(&mut stream).await?;
            let number = |name: &str| about(name).and_then(|value| value.parse().ok()).unwrap_or_default();
            skipped(number("x-tive-skipped") as usize);
            let told = progress(number("x-tive-size"), out);
            let made = crate::copy::receive(&mut stream, std::path::absolute(to)?, over, told).await?;
            Ok(made.display().to_string())
        }
        (At::There(name, from), At::There(other, to)) => {
            let far = ways.to(name, what).await?;
            let mut source = request(far, "GET", &far.place(from)?, false).await?;
            let _ = answered(&mut source).await?;
            let far = ways.to(other, what).await?;
            let (reading, mut writing) = request(far, "PUT", &far.place(to)?, over).await?.into_inner();
            // By way of this computer, which keeps nothing of it.
            let sending = async {
                tokio::io::copy(&mut source, &mut writing).await?;
                anyhow::Ok(writing.shutdown().await?)
            };
            finish(sending, reading, other).await
        }
    }
}

/// Sends all of it, and says where it is then. The other side may say no before it
/// has all of it, and takes nothing more after that.
async fn finish(
    sending: impl Future<Output = anyhow::Result<()>>,
    mut reading: impl AsyncRead + Unpin,
    name: &str,
) -> anyhow::Result<String> {
    let answering = async {
        let _ = answered(&mut reading).await?;
        let mut said = String::new();
        reading.read_to_string(&mut said).await?;
        let said: Value = serde_json::from_str(&said)?;
        Ok(format!("{name}:{}", said["path"].as_str().unwrap_or_default()))
    };
    let mut answering = std::pin::pin!(answering);
    let sent = tokio::select! {
        biased;
        answer = &mut answering => return answer,
        sent = sending => sent,
    };
    // If it broke off here, that is the better reason.
    match (answering.await, sent) {
        (Err(why), Err(broke)) if crate::failure::code_for(&why) == Code::Away => Err(broke),
        (answer, _) => answer,
    }
}

// --- ports ---

/// `tive forward PORT --on COMPUTER`: a port of the other one is a port here, or with
/// `--back` one of here is a port there. Until Ctrl-C.
pub async fn forward(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let Some((name, _)) = super::far::wanted() else {
        bail!(Failure::new(Code::BadRequest, "say which computer, as in: tive forward 3000 --on mini"));
    };
    let back = words.flag("--back");
    let wanted = words.next("which port")?;
    words.nothing_left("help forward")?;
    if wanted == "ssh-agent" {
        #[cfg(unix)]
        return lend(name, Lent::Agent, out).await;
        #[cfg(not(unix))]
        bail!("not on Windows");
    }
    let number = |text: &str| -> anyhow::Result<u16> {
        text.parse().ok().filter(|port| *port > 0).with_context(|| format!("a port is a number, not “{text}”"))
    };
    let (first, second) = match wanted.split_once(':') {
        Some((first, second)) => (number(first)?, Some(number(second)?)),
        None => (number(&wanted)?, None),
    };
    if back {
        return lend(name, Lent::Port { here: first, there: second.unwrap_or(first) }, out).await;
    }
    // As with ssh: the port here, then the one there.
    let there = second.unwrap_or(first);
    let far = Far::to(name, &format!("Use its port {there} from this computer")).await?;
    let (here, _serving) = far.tunnels.open_as(there, first).await?;
    ensure!(
        second.is_none() || here == first,
        Failure::new(Code::Conflict, format!("port {first} is in use on this computer"))
    );
    out.value(&json!({"address": format!("http://localhost:{here}"), "port": here, "there": there}));
    if here != first {
        out.line(format!("port {first} is in use here, so another one stands in for it"));
    }
    out.line(format!("http://localhost:{here} leads to port {there} of {}, until Ctrl-C", far.computer.name));
    super::quiet::start("forward", format!("localhost:{here} to {}:{there}", far.computer.name));
    watch(far, out).await
}

/// Goes on through lost connections, until someone stops it.
async fn watch(mut far: Far, out: &Out) -> anyhow::Result<()> {
    let mut lost = false;
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return Ok(()),
            heard = far.hear() => match heard {
                Ok(Some(_)) if lost => {
                    lost = false;
                    out.line("connected again");
                }
                Ok(Some(_)) => {}
                Ok(None) => bail!(Failure::new(Code::Away, "the connection is gone")),
                Err(why) if !lost => {
                    lost = true;
                    out.line(format!("{why:#}; trying again"));
                }
                Err(_) => {}
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Lent {
    Port {
        here: u16,
        there: u16,
    },
    #[cfg(unix)]
    Agent,
}

/// Something of here, for the other computer.
async fn lend(name: &str, what: Lent, out: &Out) -> anyhow::Result<()> {
    #[cfg(unix)]
    let agent: Option<PathBuf> = std::env::var_os("SSH_AUTH_SOCK").map(Into::into);
    #[cfg(not(unix))]
    let agent: Option<PathBuf> = None;
    let (asks, about) = match what {
        Lent::Port { here, there } => (json!(there), format!("Give it port {here} of this computer")),
        #[cfg(unix)]
        Lent::Agent => {
            ensure!(agent.is_some(), "there is no ssh agent here: SSH_AUTH_SOCK is not set");
            (json!("agent"), "Let it use the keys of your ssh agent".into())
        }
    };
    let far = Far::to(name, &about).await?;
    let (tunnels, computer) = (far.tunnels.clone(), far.computer.name.clone());
    let mut watching = std::pin::pin!(watch(far, out));
    let mut said = false;
    loop {
        let once = async {
            tunnels.ready().await;
            let (mut reading, writing) = tunnels.stream(&json!({"listen": asks})).await?;
            // As long as it is open, the other side listens.
            let _open = writing;
            loop {
                let told = tive_core::remote::read(&mut reading).await?;
                if let Some(problem) = told["problem"].as_str() {
                    return Ok(problem.to_owned());
                }
                if let Some(id) = told["id"].as_str() {
                    let (tunnels, take, agent) = (tunnels.clone(), json!({"take": id}), agent.clone());
                    tokio::spawn(async move {
                        let stream = tunnels.stream(&take).await?;
                        match what {
                            Lent::Port { here, .. } => {
                                let server = match tokio::net::TcpStream::connect(("127.0.0.1", here)).await {
                                    Ok(server) => server,
                                    Err(_) => tokio::net::TcpStream::connect(("::1", here)).await?,
                                };
                                tive_core::mux::join(stream, server).await
                            }
                            #[cfg(unix)]
                            Lent::Agent => {
                                let server = tokio::net::UnixStream::connect(agent.unwrap_or_default()).await?;
                                tive_core::mux::join(stream, server).await
                            }
                        }
                    });
                } else if !said {
                    said = true;
                    out.value(&json!({"at": told["at"]}));
                    match what {
                        Lent::Port { here, .. } => {
                            out.line(format!(
                                "port {} of {computer} leads to port {here} here, until Ctrl-C",
                                told["at"]
                            ));
                        }
                        #[cfg(unix)]
                        Lent::Agent => {
                            let at = told["at"].as_str().unwrap_or_default();
                            out.line(format!("{computer} can use the keys of your ssh agent, until Ctrl-C"));
                            out.line(format!("New terminals of Tive there have it; elsewhere: SSH_AUTH_SOCK={at}"));
                        }
                    }
                }
            }
        };
        let once: std::io::Result<String> = tokio::select! {
            once = once => once,
            over = &mut watching => return over,
        };
        if let Ok(problem) = once {
            bail!(Failure::new(Code::Conflict, format!("{computer}: {problem}")));
        }
        // The connection was lost; it comes back by itself.
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}
