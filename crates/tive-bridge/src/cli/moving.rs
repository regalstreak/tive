//! `tive move CHAT --to COMPUTER`: a chat goes on on another computer, with its
//! project as it is now, and comes back the same way.

use anyhow::{Context as _, bail, ensure};
use serde_json::{Value, json};

use super::bridge::Bridge;
use super::computer::{Ways, copy_one};
use super::far::{At, Far};
use super::out::Out;
use super::words::Words;
use crate::failure::{Code, Failure};

/// The chat of that name or id, wherever it works.
fn chat<'a>(rows: &'a [Value], wanted: &str) -> anyhow::Result<&'a Value> {
    let title = |row: &Value| ["name", "preview"].iter().find_map(|key| row[*key].as_str().map(str::to_lowercase));
    let wanted = wanted.trim().to_lowercase();
    ensure!(!wanted.is_empty(), Failure::new(Code::BadRequest, "say which chat"));
    let id = |row: &Value| row["sid"].as_str().unwrap_or_default().to_owned();
    let exact = rows.iter().filter(|row| id(row) == wanted || title(row).as_deref() == Some(&wanted));
    let exact: Vec<_> = exact.collect();
    let starts =
        |row: &&Value| id(row).starts_with(&wanted) || title(row).is_some_and(|name| name.starts_with(&wanted));
    let found = if exact.is_empty() { rows.iter().filter(starts).collect() } else { exact };
    match found[..] {
        [one] => Ok(one),
        [] => Err(Failure::new(Code::NotFound, format!("no chat is called “{wanted}”")).into()),
        _ => {
            let some =
                found.iter().take(4).map(|row| format!("{} ({})", &id(row)[..8], title(row).unwrap_or_default()));
            let some = some.collect::<Vec<_>>().join(", ");
            Err(Failure::new(Code::Conflict, format!("several fit “{wanted}”: {some}")).into())
        }
    }
}

pub async fn run(mut words: Words, out: &Out) -> anyhow::Result<()> {
    let to = words
        .option("--to")?
        .ok_or_else(|| Failure::new(Code::BadRequest, "say where: --to COMPUTER, or --to here"))?;
    let wanted = words.rest();
    if super::far::is_agent() {
        bail!(Failure::new(Code::NotAllowed, "only the user moves chats to another computer"));
    }
    let (name, folder) = match super::far::apart(&to) {
        Some((name, folder)) => (name, folder),
        None => (to, None),
    };
    let to_here = name == "here";
    let from = super::far::wanted().map(|(name, _)| name.clone());
    ensure!(
        !to_here || from.is_some(),
        Failure::new(Code::BadRequest, "it is here; say where it comes from: --on NAME")
    );
    let mut source = Bridge::connect().await?;
    source.say(json!({"type": "list_sessions"})).await?;
    // One that was only just begun shows up a moment later.
    let until = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    let mut found = Err(Failure::new(Code::NotFound, "there are no chats").into());
    while let Ok(frame) = tokio::time::timeout_at(until, source.hear()).await {
        let frame = frame?.context("Tive went away")?;
        if frame["type"] == "sessions" {
            found = chat(frame["sessions"].as_array().map_or(&[][..], Vec::as_slice), &wanted).cloned();
            if found.is_ok() {
                break;
            }
        }
    }
    let row = found?;
    let sid = row["sid"].as_str().unwrap_or_default().to_owned();
    // Read from the disk, if it was not looked at lately.
    source.say(json!({"type": "open", "sid": sid, "limit": 1})).await?;
    while source.hear().await?.is_some_and(|frame| frame["type"] != "session" || frame["sid"] != *sid) {}
    let given = source.ask("chat_give", json!({"chat": sid})).await?;
    let files = given["files"].clone();
    let root = files["root"].as_str().or(given["cwd"].as_str()).unwrap_or_default().to_owned();

    let mut target = if to_here { Bridge::here().await? } else { Bridge::to(&name, "").await? };
    // The same place seen from the home, as people have their projects alike everywhere.
    let homes = (source.home(), target.home());
    let folder = match (folder, homes) {
        (Some(folder), (_, Some(home))) => Far::whole(&folder, &home),
        (Some(folder), _) => folder,
        (None, (Some(from), Some(to))) => match root.strip_prefix(&from) {
            Some(rest) => format!("{to}{rest}"),
            None => root.clone(),
        },
        _ => root.clone(),
    };
    let mut room = Value::Null;
    if files.is_object() {
        room = target.ask("chat_take", json!({})).await?["room"].take();
        let (packed, place) = (given["room"].as_str().unwrap_or_default(), room.as_str().unwrap_or_default());
        let mut ways = Ways::default();
        let at = |computer: Option<&String>, path: &str| match computer {
            Some(computer) => At::There(computer.clone(), path.to_owned()),
            None => At::Here(path.into()),
        };
        let (from, to) = (at(from.as_ref(), packed), at(Some(&name).filter(|_| !to_here), place));
        let copied = copy_one(&from, &to, false, "", &mut ways, out).await;
        // What was packed for the way is of no use after it.
        source.ask("chat_give", json!({"done": packed})).await.ok();
        copied?;
    } else {
        eprintln!("{root} is no git project, so only the chat goes, and not the files");
    }
    let taken = json!({"chat": given["chat"], "files": files, "folder": folder, "room": room});
    let made = target.ask("chat_take", taken).await?;
    source.say(json!({"type": "mark", "sid": sid, "archived": true})).await?;
    // It is on its way only once something came back after it.
    source.ask("project", json!({})).await?;
    out.value(&json!({"sid": made["sid"], "folder": made["folder"], "branch": made["branch"], "to": name}));
    let place = made["folder"].as_str().unwrap_or_default();
    let on = if to_here { "here".into() } else { format!("on {name}") };
    out.line(format!("It goes on {on}, in {place}"));
    if let Some(branch) = made["branch"].as_str() {
        out.line(format!("The project was there already, so this is a copy of it, on the branch {branch}"));
    }
    out.line("Here it is put away, not deleted. What git ignores, such as .env files, did not go along.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_is_found_by_what_people_know_of_it() {
        let rows = [
            json!({"sid": "1a2b3c4d5e", "name": "Fix the login"}),
            json!({"sid": "2a2b3c4d5e", "name": null, "preview": "Fix the tests"}),
        ];
        let id = |wanted: &str| chat(&rows, wanted).map(|row| row["sid"].as_str().unwrap()[..2].to_owned()).ok();
        assert_eq!(
            (id("1a2b"), id("fix the LOGIN"), id("Fix the t")),
            (Some("1a".into()), Some("1a".into()), Some("2a".into()))
        );
        assert_eq!((id("fix"), id("nothing"), id("")), (None, None, None));
    }
}
