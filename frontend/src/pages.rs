//! Which settings page is open, in step with the Back button of the browser:
//! on a phone that button is how people leave a page.

use std::rc::Rc;

use dioxus::dioxus_core::use_hook_with_cleanup;
use dioxus::prelude::*;
use wasm_bindgen::{closure::Closure, JsCast, JsValue};

use crate::device::Phone;
use crate::types::SettingsPage;
use crate::util::window;

#[derive(Clone, Copy, PartialEq)]
pub struct Pages {
    open: Signal<Option<SettingsPage>>,
    /// How many entries the settings have put in the browser's history.
    depth: Signal<i32>,
    phone: Phone,
}

fn note(depth: i32, page: SettingsPage) -> JsValue {
    JsValue::from_str(&format!("{depth} {}", page.label()))
}

fn noted(state: Option<String>) -> Option<(i32, SettingsPage)> {
    let state = state?;
    let (depth, label) = state.split_once(' ')?;
    let page = SettingsPage::ALL.into_iter().find(|p| p.label() == label)?;
    Some((depth.parse().ok()?, page))
}

impl Pages {
    pub fn current(self) -> Option<SettingsPage> {
        (self.open)()
    }

    /// Goes to a page. On a phone every page is a step that Back undoes; on a
    /// wide screen the pages stand beside each other, so Back leaves them all.
    pub fn go(mut self, page: SettingsPage) {
        let step = self.open.peek().is_none() || self.phone.get();
        if let Ok(history) = window().history() {
            if step {
                self.depth += 1;
                let _ = history.push_state(&note(*self.depth.peek(), page), "");
            } else {
                let _ = history.replace_state(&note(*self.depth.peek(), page), "");
            }
        }
        self.open.set(Some(page));
    }

    /// From a page to the list of pages.
    pub fn up(mut self) {
        let Ok(history) = window().history() else {
            return;
        };
        if *self.depth.peek() > 1 {
            let _ = history.back();
        } else {
            let _ = history.replace_state(&note(1, SettingsPage::Index), "");
            self.open.set(Some(SettingsPage::Index));
        }
    }

    pub fn close(mut self) {
        let depth = *self.depth.peek();
        self.open.set(None);
        self.depth.set(0);
        if depth > 0 {
            if let Ok(history) = window().history() {
                let _ = history.go_with_delta(-depth);
            }
        }
    }

    fn follow(mut self, state: Option<String>) {
        if self.open.peek().is_none() {
            return;
        }
        let at = noted(state);
        self.depth.set(at.map_or(0, |(depth, _)| depth));
        self.open.set(at.map(|(_, page)| page));
    }
}

pub fn use_pages(phone: Phone) -> Pages {
    let pages = Pages {
        open: use_signal(|| None),
        depth: use_signal(|| 0),
        phone,
    };
    use_hook_with_cleanup(
        move || {
            let follow = Callback::new(move |state: Option<String>| pages.follow(state));
            let listener = Closure::<dyn FnMut()>::new(move || {
                let state = window().history().and_then(|h| h.state()).ok();
                follow.call(state.and_then(|s| s.as_string()));
            });
            // After a reload the entry may still say that a page was open.
            if let Ok(history) = window().history() {
                let _ = history.replace_state(&JsValue::NULL, "");
            }
            let _ = window()
                .add_event_listener_with_callback("popstate", listener.as_ref().unchecked_ref());
            Rc::new(listener)
        },
        |listener| {
            let _ = window().remove_event_listener_with_callback(
                "popstate",
                (*listener).as_ref().unchecked_ref(),
            );
        },
    );
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_noted_page_is_found_again() {
        for page in SettingsPage::ALL {
            let state = format!("2 {}", page.label());
            assert_eq!(noted(Some(state)), Some((2, page)));
        }
        assert_eq!(noted(None), None);
        assert_eq!(noted(Some("2 Nowhere".into())), None);
    }
}
