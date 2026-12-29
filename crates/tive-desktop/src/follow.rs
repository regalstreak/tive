//! Following a link: at once if it leads where it says, and after a question if
//! it says another place, or opens another app than the browser.

use crate::workspace::Workspace;
use gpui::{App, PromptLevel, Window};
use tive_core::links::{is_plain, is_web, leads_elsewhere};

pub fn follow(shown: &str, target: &str, window: &mut Window, cx: &mut App) {
    let elsewhere = leads_elsewhere(shown, target);
    if is_web(target) && !elsewhere && is_plain(target) {
        return open(target, window, cx);
    }
    // What a link may never do: run or open something of this computer without a word.
    let scheme = target.split_once(':').map_or("", |(scheme, _)| scheme).to_lowercase();
    if scheme.is_empty() || matches!(&*scheme, "javascript" | "data" | "vbscript") {
        return;
    }
    let shown: String = shown.chars().take(120).collect();
    let (question, detail) = match elsewhere {
        true => ("This link does not lead where it says", format!("It says {shown}, and leads to\n{target}")),
        false if is_web(target) => {
            ("This address is not what it looks like", format!("It leads to\n{}", target.escape_default()))
        }
        false => ("Open this in another app?", target.to_owned()),
    };
    let answer = window.prompt(PromptLevel::Warning, question, Some(&detail), &["Open", "Cancel"], cx);
    let target = target.to_owned();
    window
        .spawn(cx, async move |cx| {
            if answer.await == Ok(0) {
                cx.update(|window, cx| open(&target, window, cx)).ok();
            }
        })
        .detach();
}

/// By way of the window, as the link may be one of another computer. Later, as
/// whoever was clicked is still at work.
fn open(target: &str, window: &mut Window, cx: &mut App) {
    let Some(Some(workspace)) = window.root::<Workspace>() else { return cx.open_url(target) };
    let target = target.to_owned();
    window.defer(cx, move |window, cx| workspace.update(cx, |this, cx| this.follow_there(&target, window, cx)));
}
