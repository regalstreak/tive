//! What agents do in the browser, asked for with `tive browser …` by way of the
//! bridge. They get tabs of the project of their chat, in plain sight.

use std::rc::Rc;
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use futures::channel::oneshot;
use gpui::{AsyncWindowContext, Context, WeakEntity, Window};
use serde_json::{Value, json};

use crate::browser::Screen;
use crate::panel::Tool;
use crate::panes::Web;
use crate::prefs::Prefs;
use crate::workspace::Workspace;

/// How long a page may take to load before we say how far it is.
const PATIENCE: usize = 75;
const STEP: Duration = Duration::from_millis(200);

/// Defines what the scripts below share. `find` knows an element by the number
/// that reading the page gave it.
const TOOLS: &str = include_str!("agents.js");

impl Workspace {
    /// Tells the bridge whether agents may use the browser of this window.
    pub fn browser_asked(&mut self, ask: Value, window: &mut Window, cx: &mut Context<Self>) {
        let allowed = cx.global::<Prefs>().agents_browse;
        cx.spawn_in(window, async move |this, cx| {
            let answer = if allowed {
                answer(&this, &ask, cx).await
            } else {
                Err("the settings of Tive do not let agents use the browser".into())
            };
            let mut frame = json!({"type": "browser_answer", "from": ask["from"], "id": ask["id"]});
            match answer {
                Ok(answer) => frame["answer"] = answer,
                Err(why) => frame["error"] = why.into(),
            }
            this.update(cx, |this, _| this.request_home(frame)).ok();
        })
        .detach();
    }
}

type Answer = Result<Value, String>;

async fn answer(this: &WeakEntity<Workspace>, ask: &Value, cx: &mut AsyncWindowContext) -> Answer {
    const CLOSED: &str = "the window was closed";
    let folder = ask["folder"].as_str().ok_or("no such project")?.to_owned();
    let action = ask["action"].as_str().unwrap_or_default();
    let text = |key: &str| ask[key].as_str().unwrap_or_default();
    let tab = ask["tab"].as_u64().map(|tab| tab as usize);
    if action == "tabs" {
        return this.update(cx, |this, _| this.pages_of(&folder)).map_err(|_| CLOSED.into());
    }
    if action == "open" {
        let address = crate::browser::address(text("address")).ok_or("that is not an address")?;
        let opened = this.update_in(cx, |this, window, cx| this.open_for_agent(&folder, tab, &address, window, cx));
        let id = opened.map_err(|_| CLOSED)??;
        // It takes a moment until it knows that it loads.
        cx.background_executor().timer(STEP * 2).await;
        return settled(this, &folder, id, cx).await;
    }
    let slept = this.update(cx, |this, _| this.page_sleeps(&folder, tab)).unwrap_or(false);
    let found = this.update_in(cx, |this, window, cx| this.page_of(&folder, tab, window, cx));
    let found = found.map_err(|_| CLOSED)?;
    let (id, web) = found.ok_or("there is no such page; open one with: tive browser open <address>")?;
    if slept {
        // It loads again, and has nothing in it yet.
        cx.background_executor().timer(STEP * 2).await;
        settled(this, &folder, id, cx).await?;
    }
    match action {
        "read" => {
            let page = run(&web, &format!("read({})", json!(text("find"))), true).await?;
            serde_json::from_str(&page).map_err(|error| error.to_string())
        }
        "click" | "type" | "key" | "scroll" => {
            let script = match action {
                "click" => format!("click({})", ask["ref"]),
                "type" => format!("type({}, {}, {})", ask["ref"], json!(text("text")), ask["enter"] == true),
                "key" => format!("key({})", json!(text("key"))),
                _ => format!("scroll({})", json!(text("to"))),
            };
            let said = run(&web, &script, true).await?;
            if !said.is_empty() {
                return Err(said);
            }
            cx.background_executor().timer(STEP * 2).await;
            settled(this, &folder, id, cx).await
        }
        "eval" => {
            let script = format!("evaluate({})", json!(text("script")));
            run(&web, &script, false).await.map(|said| json!({"result": said}))
        }
        "console" | "network" => {
            let script = format!("told({}, {})", json!(action), ask["failed"] == true);
            let said = run(&web, &script, false).await?;
            let all: Value = serde_json::from_str(&said).map_err(|_| said)?;
            Ok(json!({"all": all}))
        }
        "size" => {
            let size = ask["size"].as_array().and_then(|size| Some((size.first()?.as_f64()?, size.get(1)?.as_f64()?)));
            let screen = size.map(|(width, height)| Screen::of_own(width as f32, height as f32, ask["phone"] == true));
            this.update(cx, |this, cx| this.set_screen(id, screen, cx)).map_err(|_| CLOSED)?;
            cx.background_executor().timer(STEP * 2).await;
            settled(this, &folder, id, cx).await
        }
        "picture" => {
            let (send, taken) = oneshot::channel();
            let send = std::cell::Cell::new(Some(send));
            web.picture(move |png| drop(send.take().map(|send| send.send(png))));
            let png = taken.await.map_err(|_| "no picture could be taken")?;
            Ok(json!({"png": BASE64_STANDARD.encode(png)}))
        }
        "back" | "reload" => {
            if action == "back" {
                web.back()
            } else {
                web.reload()
            }
            cx.background_executor().timer(STEP * 2).await;
            settled(this, &folder, id, cx).await
        }
        "close" => {
            this.update(cx, |this, cx| this.close_page(id, cx)).map_err(|_| CLOSED)?;
            Ok(json!({}))
        }
        _ => Err(format!("the browser cannot {action}")),
    }
}

/// `apart` from the page, unless it is to use what the page made.
async fn run(web: &Rc<Web>, script: &str, apart: bool) -> Result<String, String> {
    let (send, said) = oneshot::channel();
    let send = std::cell::Cell::new(Some(send));
    let script = format!(
        "(() => {{ {TOOLS}\ntry {{ return String({script} ?? ''); }} catch (e) {{ return 'failed: ' + e; }} }})()"
    );
    web.ask(&script, apart, move |answer| drop(send.take().map(|send| send.send(answer))));
    said.await.map_err(|_| "the page is gone".to_owned())?
}

/// Where a page got to, once it has loaded.
async fn settled(this: &WeakEntity<Workspace>, folder: &str, id: usize, cx: &mut AsyncWindowContext) -> Answer {
    for _ in 0..PATIENCE {
        let page = this.update_in(cx, |this, window, cx| this.page_of(folder, Some(id), window, cx)).ok().flatten();
        let Some((_, web)) = page else { return Ok(json!({"closed": true})) };
        if let Some(why) = this.update(cx, |this, _| this.problem_of(folder, id)).ok().flatten() {
            return Err(format!("the page did not load: {why}"));
        }
        let visit = web.visit();
        // One that failed has no address, and says why a moment later.
        if !visit.loading && !visit.address.is_empty() {
            return Ok(json!({"tab": id, "address": visit.address, "title": visit.title}));
        }
        cx.background_executor().timer(STEP).await;
    }
    Ok(json!({"tab": id, "loading": true}))
}

impl Workspace {
    /// Loads an address for an agent, and lets it be seen if its project is open.
    fn open_for_agent(
        &mut self,
        folder: &str,
        tab: Option<usize>,
        address: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<usize, String> {
        let id = self.agent_tab(folder, tab, address, window, cx).ok_or("there is no such tab")?;
        let is_here = self.transcript.read(cx).replica.meta.cwd.as_deref() == Some(folder);
        let is_out = self.browser.as_ref().is_some_and(|browser| browser.is_out(id));
        if is_here && !is_out && !self.shows_tool(Tool::Browser) && !self.is_typing_somewhere(window, cx) {
            self.show_tool(Tool::Browser, window, cx);
        }
        cx.notify();
        Ok(id)
    }
}
