//! Web pages that nobody has looked at for a while give their memory back. Where they were, how far
//! down, and the way there stay here, and they are back once someone looks, a person or an agent.
//!
//! One that plays, listens, or in which something was typed stays as it is, as do those that say
//! that leaving them would lose something.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Context, Window};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;

use crate::panes::Web;
use crate::prefs::Prefs;
use crate::workspace::Workspace;

pub struct Asleep {
    state: Option<Retained<AnyObject>>,
    pub picture: Option<Arc<gpui::RenderImage>>,
}

/// Whether something would be lost. Asked where the page cannot change the answer.
const BUSY: &str = "(() => {
    const typed = [...document.querySelectorAll('input, textarea, select')].some(one =>
        one.type === 'checkbox' || one.type === 'radio' ? one.checked !== one.defaultChecked
        : one.tagName === 'SELECT' ? [...one.options].some(it => it.selected !== it.defaultSelected) && one.selectedIndex > 0
        : one.type !== 'hidden' && one.value !== one.defaultValue);
    const writes = [...document.querySelectorAll('[contenteditable]')].some(one => one.isContentEditable);
    const frames = [...document.querySelectorAll('iframe')].some(one => {
        const at = one.getBoundingClientRect();
        return at.width * at.height > innerWidth * innerHeight / 2;
    });
    return typed || writes || frames ? 'busy' : '';
})()";

impl Workspace {
    /// Sends those to sleep that were out of sight for long, and wakes the ones in sight.
    pub fn rest_pages(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let after = Duration::from_secs(cx.global::<Prefs>().pages_sleep * 60);
        let after = match std::env::var("TIVE_PAGES_SLEEP").ok().and_then(|seconds| seconds.parse().ok()) {
            Some(seconds) => Duration::from_secs(seconds),
            None => after,
        };
        let Some(browser) = &mut self.browser else { return };
        let pointing = browser.pointing;
        let mut wakes = Vec::new();
        for tab in browser.tabs.values_mut().flat_map(|tabs| &mut tabs.all) {
            if tab.is_seen.get() {
                tab.used = Instant::now();
                wakes.extend(tab.asleep.is_some().then_some(tab.id));
                continue;
            }
            let Some(web) = tab.web.clone() else { continue };
            let is_old = !after.is_zero() && tab.used.elapsed() > after;
            if !is_old || tab.visit.loading || pointing == Some(tab.id) || !tab.has_page() {
                continue;
            }
            // Asked again after the same time if it wants to stay.
            tab.used = Instant::now();
            let (id, asked) = (tab.id, tab.used);
            cx.spawn_in(window, async move |this, cx| {
                let is_busy = web.is_busy(BUSY).await;
                let picture = web.taken().await;
                this.update(cx, |this, cx| {
                    let browser = this.browser.iter_mut();
                    let mut tabs = browser.flat_map(|browser| browser.tabs.values_mut()).flat_map(|tabs| &mut tabs.all);
                    let Some(tab) = tabs.find(|tab| tab.id == id && !is_busy) else { return };
                    // Someone looked, or it went elsewhere meanwhile.
                    let is_same = tab.web.as_ref().is_some_and(|now| Rc::ptr_eq(now, &web));
                    if !is_same || tab.is_seen.get() || tab.used != asked || web.visit() != tab.visit {
                        return;
                    }
                    tab.asleep = Some(Asleep { state: web.state(), picture });
                    tab.web = None;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        wakes.into_iter().for_each(|id| self.wake_page(id, window, cx));
    }

    /// The page as it was, which loads again.
    pub fn wake_page(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(browser) = &mut self.browser else { return };
        let wishes = browser.wishes.clone();
        let found = browser.tabs.iter_mut().find_map(|(folder, tabs)| {
            tabs.all.iter_mut().find(|tab| tab.id == id && tab.asleep.is_some()).map(|tab| (folder, tab))
        });
        let Some((folder, tab)) = found else { return };
        let own = Some(folder.as_str()).filter(|folder| cx.global::<Prefs>().own_logins.contains(*folder));
        let Some(web) = Web::new(wishes, own, window) else { return };
        if let Some(screen) = tab.screen {
            web.set_screen(Some((screen.width, screen.height)), screen.phone);
        }
        let state = tab.asleep.take().and_then(|asleep| asleep.state);
        let has_state = state.is_some_and(|state| web.set_state(&state));
        (tab.web, tab.visit.loading, tab.used) = (Some(Rc::new(web)), true, Instant::now());
        let address = browser.forwards.there(&tab.visit.address);
        if !has_state {
            self.load(id, &address, window, cx);
        }
        cx.notify();
    }
}
