//! What every settings page is made of: a heading, and under it a panel of
//! rows. A row says what something is on the left and how it stands on the
//! right. A row with an arrow opens in place.

use dioxus::prelude::*;

use crate::common::Icon;
use crate::icons;
use crate::widgets::{Probe, Status};

/// A panel of rows, with a heading above it and its state beside that.
#[component]
pub fn Group(
    #[props(default)] title: String,
    #[props(default)] value: String,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    rsx! {
        section { class: "group {class}", "aria-label": if !title.is_empty() { "{title}" },
            if !title.is_empty() {
                header { class: "group-head",
                    h2 { "{title}" }
                    if !value.is_empty() { span { "{value}" } }
                }
            }
            div { class: "panel", {children} }
        }
    }
}

#[component]
pub fn RowText(
    label: String,
    #[props(default)] badge: String,
    #[props(default)] hint: String,
) -> Element {
    rsx! {
        span { class: "row-text",
            b { "{label}" if !badge.is_empty() { i { class: "badge", "{badge}" } } }
            if !hint.is_empty() { small { "{hint}" } }
        }
    }
}

/// Something to read, or a control that is not a text field.
#[component]
pub fn Row(label: String, #[props(default)] hint: String, children: Element) -> Element {
    rsx! {
        div { class: "row",
            RowText { label, hint }
            div { class: "row-end", {children} }
        }
    }
}

/// On or off. The whole row is the switch.
#[component]
pub fn Toggle(
    label: String,
    #[props(default)] hint: String,
    checked: bool,
    #[props(default)] disabled: bool,
    on_change: EventHandler<bool>,
) -> Element {
    rsx! {
        label { class: "row toggle",
            RowText { label, hint }
            span { class: "switch",
                input { r#type: "checkbox", role: "switch", checked, disabled, onchange: move |e| on_change.call(e.checked()) }
                span { "aria-hidden": "true" }
            }
        }
    }
}

/// A text field: its name beside it, or above it on a phone.
#[component]
pub fn Field(label: String, #[props(default)] hint: String, children: Element) -> Element {
    rsx! {
        label { class: "row field",
            RowText { label, hint }
            span { class: "field-input", {children} }
        }
    }
}

/// A row that opens in place.
#[component]
pub fn Drawer(
    title: String,
    #[props(default)] badge: String,
    #[props(default)] hint: String,
    #[props(default)] value: String,
    #[props(default)] more: String,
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
                RowText { label: title, badge, hint }
                if !value.is_empty() || !more.is_empty() {
                    span { class: "row-value",
                        if !value.is_empty() { b { "{value}" } }
                        if !more.is_empty() { small { "{more}" } }
                    }
                }
                Icon { d: icons::CHEVRON }
            }
            if open { div { class: "drawer-body", {children} } }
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
/// while a long panel scrolls.
#[component]
pub fn Foot(
    #[props(default)] status: Option<Status>,
    #[props(default)] children: Element,
) -> Element {
    rsx! {
        div { class: "foot",
            Probe { status }
            {children}
        }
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
