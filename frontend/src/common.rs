use dioxus::prelude::*;
use wasm_bindgen::JsCast;

use crate::api::User;
use crate::icons;
use crate::motion::{leave, use_linger};

/// A closed ring with one gate in it, and something on its way out.
const LOGO: &str = r#"<path class="logo-wall" d="M28.8 11.5A16 16 0 1 0 36.5 19.2"/><circle class="logo-out" cx="37.5" cy="10.5" r="6"/>"#;

#[component]
pub fn LogoMark() -> Element {
    rsx! { svg { class: "logo-mark", view_box: "0 0 48 48", "aria-hidden": "true", dangerous_inner_html: LOGO } }
}

#[component]
pub fn Brand() -> Element {
    rsx! {
        LogoMark {}
        span { class: "wordmark", "Veilgate" }
    }
}

/// Which side a message goes to: a full dot for your server, a blue one for
/// the cloud and an open one while either is possible.
#[component]
pub fn RouteMark(route: String) -> Element {
    rsx! { i { class: "route-mark {route}", "aria-hidden": "true" } }
}

#[component]
pub fn Footer() -> Element {
    rsx! { footer { class: "site-footer", "Copyright © 2026 Baihu Veilgate AI Gateway. Released under the MIT License." } }
}

/// The page in front of the app, with one thing to do on it.
#[component]
pub fn Front(children: Element) -> Element {
    rsx! {
        main { class: "auth-page",
            div { class: "brand", Brand {} }
            section { class: "auth-card", {children} }
            Footer {}
        }
    }
}

#[component]
pub fn Avatar(user: User, #[props(default)] class: String) -> Element {
    rsx! {
        span { class: "avatar {class}", aria_hidden: "true",
            if let Some(src) = user.avatar.clone().filter(|a| !a.is_empty()) {
                img { src: "{src}", alt: "" }
            } else {
                {user.username.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default()}
            }
        }
    }
}

#[component]
pub fn Spinner(#[props(default = "Loading".to_string())] label: String) -> Element {
    rsx! { span { class: "spinner", role: "status", aria_label: "{label}" } }
}

#[component]
pub fn Icon(d: &'static str) -> Element {
    rsx! { svg { class: "icon", view_box: "0 0 24 24", "aria-hidden": "true", dangerous_inner_html: "<path d=\"{d}\"/>" } }
}

/// A modal dialog in the browser's top layer: it keeps focus inside, closes
/// on Escape or a click outside, and gives focus back when it goes away.
#[component]
pub fn Modal(
    on_close: EventHandler<()>,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let mut shown = use_signal(|| None::<web_sys::HtmlDialogElement>);
    // Closing it, rather than only removing it, is what gives focus back.
    use_drop(move || {
        if let Some(dialog) = shown.peek().as_ref() {
            leave(dialog, "");
            dialog.close();
        }
    });
    rsx! {
        dialog {
            class: "modal {class}",
            onmounted: move |event| {
                let data = event.data();
                let dialog = data
                    .downcast::<web_sys::Element>()
                    .and_then(|e| e.dyn_ref::<web_sys::HtmlDialogElement>());
                if let Some(dialog) = dialog {
                    let _ = dialog.show_modal();
                    shown.set(Some(dialog.clone()));
                }
            },
            oncancel: move |event| { event.prevent_default(); on_close.call(()); },
            onmousedown: move |_| on_close.call(()),
            div { class: "modal-body", onmousedown: move |event| event.stop_propagation(), {children} }
        }
    }
}

/// A button's menu. Closes on Escape or a click elsewhere.
#[component]
pub fn Popover(
    open: Signal<bool>,
    #[props(default)] class: String,
    trigger: Element,
    children: Element,
) -> Element {
    let mut open = open;
    let shown = use_linger(open());
    rsx! {
        div {
            class: "popover-anchor {class}",
            onkeydown: move |event| if open() && event.key() == Key::Escape { event.prevent_default(); open.set(false); },
            {trigger}
            if open() { div { class: "popover-scrim", onmousedown: move |_| open.set(false) } }
            if shown { div { class: "popover", class: if !open() { "leaving" }, "inert": if !open() { "true" }, {children} } }
        }
    }
}

/// A short message over the page.
#[component]
pub fn Toast(
    message: String,
    #[props(default)] error: bool,
    on_close: EventHandler<()>,
) -> Element {
    let mut shown = use_signal(|| None::<web_sys::Element>);
    use_drop(move || {
        if let Some(toast) = shown.peek().as_ref() {
            leave(toast, "");
        }
    });
    rsx! {
        div { class: "toast", class: if error { "error" }, role: "status",
            onmounted: move |event| shown.set(event.data().downcast::<web_sys::Element>().cloned()),
            span { "{message}" }
            button { r#type: "button", class: "icon-button", onclick: move |_| on_close.call(()), "aria-label": "Dismiss", Icon { d: icons::CLOSE } }
        }
    }
}

/// The bar shown while several items are being picked.
#[component]
pub fn SelectionBar(
    count: usize,
    what: &'static str,
    all_label: &'static str,
    all_chosen: bool,
    on_all: EventHandler<()>,
    on_cancel: EventHandler<()>,
    on_delete: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "selection-bar", role: "toolbar", "aria-label": "Selected {what}",
            span { class: "selection-count", role: "status", "{count} selected" }
            button { r#type: "button", class: "button quiet", onclick: move |_| on_all.call(()), if all_chosen { "Clear" } else { "{all_label}" } }
            button { r#type: "button", class: "button quiet", onclick: move |_| on_cancel.call(()), "Cancel" }
            button { r#type: "button", class: "button primary", disabled: count == 0, onclick: move |_| on_delete.call(()), Icon { d: icons::TRASH } "Delete" }
        }
    }
}
