//! `tive computer setup user@host`: puts Tive on another computer, with one `ssh`
//! and nothing but a shell there. It needs no screen, no root and no open port.

use std::io::IsTerminal as _;
use std::path::PathBuf;
use std::process::Stdio;

use anyhow::{Context as _, bail, ensure};
use serde_json::json;
use tive_core::computers::{Book, Computer};
use tive_core::ssh::Place;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

use super::out::Out;
use super::words::Words;
use crate::failure::{Code, Failure};

/// Says what computer it is, and puts in place what it is then given: first how many
/// bytes, then these. No quotes and no backslashes, as any shell may have to pass it on.
const THERE: &str = "\
echo TIVE SETUP $(uname -s) $(uname -m)
read size how || exit 0
umask 077
mkdir -p ~/.tivecode/bin && cd ~/.tivecode/bin || exit 1
head -c $size > new.part
test $(wc -c < new.part) -eq $size || { rm -f new.part; echo it broke off >&2; exit 1; }
chmod 755 new.part && mv -f new.part tive-bridge && ln -sf tive-bridge tive || exit 1
./tive service $how </dev/null || exit 1
echo TIVE DONE";

/// As `uname` says it, and as we do.
fn system(kernel: &str, machine: &str) -> Option<(&'static str, &'static str)> {
    let kernel = match kernel {
        "Darwin" => "macos",
        "Linux" => "linux",
        _ => return None,
    };
    let machine = match machine {
        "arm64" | "aarch64" => "aarch64",
        "x86_64" | "amd64" => "x86_64",
        _ => return None,
    };
    Some((kernel, machine))
}

/// The bridge for such a computer: this one, or one that was put into `programs`.
fn program(os: &str, machine: &str) -> anyhow::Result<PathBuf> {
    if (os, machine) == (std::env::consts::OS, std::env::consts::ARCH) {
        let ours = std::env::current_exe()?;
        return Ok(crate::config::real(&ours).unwrap_or(ours));
    }
    let kept = super::state().join("programs").join(format!("tive-bridge-{os}-{machine}"));
    if kept.is_file() {
        return Ok(kept);
    }
    let why = Failure::new(Code::NotFound, format!("that is {os} on {machine}, and there is no bridge for it here"));
    Err(why.with_next(format!("--program FILE names one, or put it at {}", kept.display())).into())
}

pub async fn run(mut words: Words, out: &Out) -> anyhow::Result<()> {
    if super::far::is_agent() {
        bail!(Failure::new(Code::NotAllowed, "only the user sets Tive up on another computer"));
    }
    let (name, given) = (words.option("--name")?, words.option("--program")?);
    let how = if words.flag("--no-service") { "none" } else { "try" };
    let wanted = words.rest();
    let known = Book::load(&super::far::list()).find(&wanted).and_then(Computer::ssh);
    let place = known.or_else(|| Place::parse(&wanted)).ok_or_else(|| {
        Failure::new(Code::BadRequest, "say how ssh gets there, as in: tive computer setup user@host")
    })?;
    ensure!(place.program.is_none(), "it is put at the usual place, so leave out the path");
    let quiet = !std::io::stdin().is_terminal();
    let mut command = place.command(&format!("exec sh -c '{THERE}'"), quiet);
    let mut ssh = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().context("ssh does not start")?;
    let (mut to, from) = (ssh.stdin.take().context("no way in")?, ssh.stdout.take().context("no way out")?);
    let mut from = BufReader::new(from);
    // Startup files print things too.
    let system = loop {
        let mut line = String::new();
        if from.read_line(&mut line).await? == 0 {
            bail!(Failure::new(Code::Away, format!("ssh did not get to {}", place.host)));
        }
        if let Some((_, said)) = line.split_once("TIVE SETUP ") {
            let (kernel, machine) = said.trim().split_once(' ').unwrap_or((said.trim(), ""));
            break system(kernel, machine).with_context(|| format!("Tive does not run on {}", said.trim()))?;
        }
    };
    let program = given.map_or_else(|| program(system.0, system.1), |path| Ok(path.into()))?;
    let bytes = tokio::fs::read(&program).await.with_context(|| format!("cannot read {}", program.display()))?;
    out.line(format!("{} is {} on {}; sending {} MB", place.host, system.0, system.1, bytes.len() >> 20));
    let sent = async {
        to.write_all(format!("{} {how}\n", bytes.len()).as_bytes()).await?;
        to.write_all(&bytes).await?;
        to.shutdown().await
    };
    let sent = sent.await;
    drop(to);
    let mut said = String::new();
    from.read_to_string(&mut said).await?;
    ssh.wait().await?;
    if !said.contains("TIVE DONE") {
        sent.context("it broke off")?;
        bail!("it could not be set up there: {}", said.trim());
    }
    for line in said.lines().filter(|line| !line.contains("TIVE DONE")) {
        out.line(line);
    }
    let computer = Computer::by_ssh(&place, name);
    Book::change(&super::far::list(), |book| {
        if !book.computers.iter().any(|one| one.id == computer.id) {
            book.add(computer.clone());
        }
    })?;
    let far = super::far::Far::connect(computer.clone(), "").await.context("it is in place, but does not answer")?;
    out.value(&json!({"id": far.computer.id, "name": computer.name, "system": system.0, "machine": system.1}));
    out.line(format!("Tive is on {0} now: tive --on {0} status, or choose it in the app", computer.name));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_shell_can_pass_it_on() {
        assert!(!THERE.contains(['\'', '\\', '"', '`', '!']));
        assert_eq!(system("Linux", "x86_64"), Some(("linux", "x86_64")));
        assert_eq!(system("Darwin", "arm64"), Some(("macos", "aarch64")));
        assert_eq!(system("FreeBSD", "amd64"), None);
    }
}
