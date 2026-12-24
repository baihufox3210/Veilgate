//! Phones get the chat, its history and personal settings. The routing
//! panel, the overview, demos and gateway administration need the room of a
//! computer screen, so they are not rendered there at all.

use std::rc::Rc;

use dioxus::dioxus_core::use_hook_with_cleanup;
use dioxus::prelude::*;
use wasm_bindgen::{closure::Closure, JsCast};

use crate::util::window;

/// The same width as the phone layout in style.css.
const PHONE: &str = "(max-width: 767px)";

#[derive(Clone, Copy, PartialEq)]
pub struct Phone(Signal<bool>);

impl Phone {
    pub fn get(self) -> bool {
        (self.0)()
    }
}

pub fn use_phone_provider() -> Phone {
    let query = use_hook(|| window().match_media(PHONE).ok().flatten());
    let mut phone = use_signal(|| query.as_ref().is_some_and(web_sys::MediaQueryList::matches));
    use_hook_with_cleanup(
        move || {
            let update = Callback::new(move |matches: bool| phone.set(matches));
            let listener = Closure::<dyn FnMut(web_sys::MediaQueryListEvent)>::new(
                move |event: web_sys::MediaQueryListEvent| update.call(event.matches()),
            );
            if let Some(query) = &query {
                let _ = query
                    .add_event_listener_with_callback("change", listener.as_ref().unchecked_ref());
            }
            Rc::new((query, listener))
        },
        |held| {
            if let Some(query) = &held.0 {
                let _ = query
                    .remove_event_listener_with_callback("change", held.1.as_ref().unchecked_ref());
            }
        },
    );
    use_context_provider(|| Phone(phone))
}

pub fn use_phone() -> bool {
    use_context::<Phone>().get()
}
