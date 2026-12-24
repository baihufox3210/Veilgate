//! What every settings page is made of: panels of rows. A row says what
//! something is on the left and how it stands on the right. A row with an
//! arrow opens in place.
//!
//! The name of a row has to be enough. There is no place for a line that
//! explains it.

use dioxus::prelude::*;

use crate::common::Icon;
use crate::icons;
use crate::motion::Reveal;
use crate::widgets::{Probe, Status};

/// A panel of rows. It has a heading only when the page does not say already
/// what it is about; `label` names it for screen readers then.
#[component]
pub fn Group(
    #[props(default)] title: String,
    #[props(default)] label: String,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let name = if title.is_empty() { &label } else { &title };
    rsx! {
        section { class: "group {class}", "aria-label": if !name.is_empty() { "{name}" },
            if !title.is_empty() { h2 { "{title}" } }
            div { class: "panel", {children} }
        }
    }
}

#[component]
pub fn RowText(label: String, #[props(default)] badge: String) -> Element {
    rsx! {
        span { class: "row-text",
            b { "{label}" if !badge.is_empty() { i { class: "badge", "{badge}" } } }
        }
    }
}

/// Something to read, or a control that is not a text field.
#[component]
pub fn Row(label: String, #[props(default)] badge: String, children: Element) -> Element {
    rsx! {
        div { class: "row",
            RowText { label, badge }
            div { class: "row-end", {children} }
        }
    }
}

/// On or off. The whole row is the switch.
#[component]
pub fn Toggle(
    label: String,
    checked: bool,
    #[props(default)] disabled: bool,
    on_change: EventHandler<bool>,
) -> Element {
    rsx! {
        label { class: "row toggle",
            RowText { label }
            span { class: "switch",
                input { r#type: "checkbox", role: "switch", checked, disabled, onchange: move |e| on_change.call(e.checked()) }
                span { "aria-hidden": "true" }
            }
        }
    }
}

/// A text field: its name beside it, or above it on a phone.
#[component]
pub fn Field(label: String, children: Element) -> Element {
    rsx! {
        label { class: "row field",
            RowText { label }
            span { class: "field-input", {children} }
        }
    }
}

/// A row that opens in place.
#[component]
pub fn Drawer(
    title: String,
    #[props(default)] badge: String,
    #[props(default)] value: String,
    #[props(default)] lead: Option<Element>,
    #[props(default)] dim: bool,
    open: bool,
    on_toggle: EventHandler<()>,
    children: Element,
) -> Element {
    rsx! {
        div { class: "drawer", class: if open { "open" }, class: if dim { "dim" },
            button { r#type: "button", class: "row", "aria-expanded": "{open}", onclick: move |_| on_toggle.call(()),
                {lead}
                RowText { label: title, badge }
                if !value.is_empty() { span { class: "row-value", "{value}" } }
                Icon { d: icons::CHEVRON }
            }
            Reveal { open, div { class: "drawer-body", {children} } }
        }
    }
}

/// The last row of a list: adds one more.
#[component]
pub fn AddRow(label: String, on_add: EventHandler<()>) -> Element {
    rsx! {
        button { r#type: "button", class: "row add-row", onclick: move |_| on_add.call(()), Icon { d: icons::PLUS } "{label}" }
    }
}

/// What can be done with the rows above, and how that went. It stays in view
/// while a long panel scrolls. With `shown` it comes and goes.
#[component]
pub fn Foot(
    #[props(default)] status: Option<Status>,
    #[props(default)] shown: Option<bool>,
    #[props(default)] children: Element,
) -> Element {
    let foot = rsx! {
        div { class: "foot",
            Probe { status }
            {children}
        }
    };
    match shown {
        Some(open) => rsx! { Reveal { class: "foot-reveal", open, {foot} } },
        None => foot,
    }
}

/// A text area as tall as its text, so nothing in it is ever cut off.
#[component]
pub fn TextBox(
    value: String,
    label: String,
    #[props(default)] placeholder: String,
    #[props(default = 1)] rows: u32,
    #[props(default)] max_length: Option<usize>,
    #[props(default)] disabled: bool,
    #[props(default)] mono: bool,
    on_input: EventHandler<String>,
) -> Element {
    // The hidden copy of the text beneath it is what sets the height.
    let shown = if value.is_empty() {
        &placeholder
    } else {
        &value
    };
    rsx! {
        span { class: "text-box", class: if mono { "mono" }, "data-text": "{shown}",
            textarea {
                value: "{value}",
                rows: "{rows}",
                maxlength: max_length.map(|m| m.to_string()),
                placeholder: "{placeholder}",
                "aria-label": "{label}",
                spellcheck: if mono { "false" },
                disabled,
                oninput: move |e| on_input.call(e.value()),
            }
        }
    }
}
