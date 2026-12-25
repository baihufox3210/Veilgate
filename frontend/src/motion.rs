//! The motion that CSS cannot do by itself: what closes stays for a moment, so
//! that it can be seen closing, and what changes place goes there instead of
//! jumping. Everything else is in style.css, and so is how long things take.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use serde_json::json;
use wasm_bindgen::{closure::Closure, prelude::wasm_bindgen, JsCast, JsValue};
use web_sys::Element as Node;

use crate::util::{document, sleep, window};

/// As long as `--move` in style.css, and moving like `--ease`.
const MOVE_MS: u32 = 240;
/// As long as `--quick`.
const QUICK_MS: u32 = 140;
const EASE: &str = "cubic-bezier(.2,.8,.2,1)";
/// Tells our own animations from the ones in style.css.
const GLIDE: &str = "glide";

#[wasm_bindgen]
extern "C" {
    type Moving;
    #[wasm_bindgen(method)]
    fn animate(this: &Moving, frames: &JsValue, options: &JsValue) -> Motion;
    #[wasm_bindgen(method, js_name = getAnimations)]
    fn animations(this: &Moving) -> js_sys::Array;

    type Motion;
    #[wasm_bindgen(method, getter)]
    fn id(this: &Motion) -> String;
    #[wasm_bindgen(method)]
    fn cancel(this: &Motion);

    type Page;
    #[wasm_bindgen(method, js_name = startViewTransition)]
    fn start_view_transition(this: &Page, change: &JsValue) -> JsValue;
}

/// Whether the person asked their device for less motion.
pub fn still() -> bool {
    window()
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches())
}

/// `open`, and a moment longer, so that closing can be seen.
pub fn use_linger(open: bool) -> bool {
    let mut shown = use_signal(|| open);
    let mut turn = use_signal(|| 0u32);
    use_effect(use_reactive!(|open| {
        let this = *turn.peek() + 1;
        turn.set(this);
        if *shown.peek() == open {
            return;
        }
        if open || still() {
            shown.set(open);
            return;
        }
        spawn(async move {
            sleep(MOVE_MS).await;
            if *turn.peek() == this {
                shown.set(false);
            }
        });
    }));
    open || shown()
}

/// Something that is taken off the page now leaves a copy where it was, which
/// is only there to be looked at. How it goes is up to `.ghost` in style.css,
/// and to `class` for more than one way.
pub fn leave(element: &Node, class: &str) {
    if still() || !element.is_connected() {
        return;
    }
    let copy = element.clone_node_with_deep(true).ok();
    let copy = copy.and_then(|node| node.dyn_into::<web_sys::HtmlElement>().ok());
    let (Some(copy), Some(body)) = (copy, document().body()) else {
        return;
    };
    let place = element.get_bounding_client_rect();
    let style = copy.style();
    for (name, value) in [
        ("left", place.left()),
        ("top", place.top()),
        ("width", place.width()),
        ("height", place.height()),
    ] {
        let _ = style.set_property(name, &format!("{value}px"));
    }
    copy.set_class_name(&format!("{} ghost {class}", copy.class_name()));
    let _ = copy.set_attribute("aria-hidden", "true");
    let _ = copy.set_attribute("inert", "");
    let _ = body.append_child(&copy);
    copy.set_scroll_top(element.scroll_top());
    wasm_bindgen_futures::spawn_local(async move {
        sleep(QUICK_MS).await;
        copy.remove();
    });
}

/// The elements on or near the screen, and where they are.
fn places(selector: &str) -> Vec<(Node, f64, f64)> {
    let height = window().inner_height().ok().and_then(|h| h.as_f64());
    let height = height.unwrap_or_default();
    let Ok(found) = document().query_selector_all(selector) else {
        return Vec::new();
    };
    (0..found.length())
        .filter_map(|index| found.item(index)?.dyn_into::<Node>().ok())
        .map(|element| {
            let place = element.get_bounding_client_rect();
            (element, place.left(), place.top(), place.bottom())
        })
        .filter(|(.., top, bottom)| *bottom > -height && *top < 2.0 * height)
        .map(|(element, left, top, _)| (element, left, top))
        .collect()
}

fn glide(element: &Node, left: f64, top: f64) {
    if !element.is_connected() {
        return;
    }
    let moving: &Moving = element.unchecked_ref();
    for motion in moving.animations().iter() {
        let motion: Motion = motion.unchecked_into();
        if motion.id() == GLIDE {
            motion.cancel();
        }
    }
    let now = element.get_bounding_client_rect();
    let (x, y) = (left - now.left(), top - now.top());
    if x.abs() < 1.0 && y.abs() < 1.0 {
        return;
    }
    let parse = |value: serde_json::Value| js_sys::JSON::parse(&value.to_string());
    let frames =
        json!([{"transform": format!("translate({x}px,{y}px)")}, {"transform": "translate(0,0)"}]);
    let options = json!({"id": GLIDE, "duration": MOVE_MS, "easing": EASE});
    if let (Ok(frames), Ok(options)) = (parse(frames), parse(options)) {
        moving.animate(&frames, &options);
    }
}

struct Before<T> {
    order: Option<T>,
    places: Vec<(Node, f64, f64)>,
    changes: u32,
}

/// When `order` changes, whatever `selector` finds goes from where it was to
/// where it is now. The page still shows the old state while a component runs,
/// and the new one once its effects do.
pub fn use_glide<T: PartialEq + 'static>(selector: &'static str, order: T) {
    let before = use_hook(|| {
        Rc::new(RefCell::new(Before {
            order: None,
            places: Vec::new(),
            changes: 0,
        }))
    });
    let changes = {
        let mut before = before.borrow_mut();
        let changed = before.order.as_ref().is_some_and(|old| *old != order);
        if changed && !still() {
            before.places = places(selector);
            before.changes += 1;
        }
        before.order = Some(order);
        before.changes
    };
    use_effect(use_reactive!(|changes| {
        let _ = changes;
        let places = std::mem::take(&mut before.borrow_mut().places);
        for (element, left, top) in places {
            glide(&element, left, top);
        }
    }));
}

/// Changes how the whole page looks, from one look into the other.
pub fn cross_fade(change: impl FnOnce() + 'static) {
    let page = document();
    let able = js_sys::Reflect::has(&page, &"startViewTransition".into()).unwrap_or(false);
    if able && !still() {
        let page: &Page = page.unchecked_ref();
        page.start_view_transition(&Closure::once_into_js(change));
    } else {
        change();
    }
}

/// Opens and closes in place. What is in it is only there while it is open.
#[component]
pub fn Reveal(open: bool, #[props(default)] class: String, children: Element) -> Element {
    let shown = use_linger(open);
    rsx! {
        div { class: "reveal {class}", class: if open { "open" },
            div { if shown { {children} } }
        }
    }
}
