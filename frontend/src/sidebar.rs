//! The list of chats, and the way to everything around them.

use dioxus::prelude::*;

use crate::api::User;
use crate::common::{Avatar, Brand, Icon, SelectionBar, Spinner};
use crate::device::use_phone;
use crate::icons;
use crate::motion::use_glide;
use crate::selection::Selection;
use crate::store::Store;
use crate::types::{Conversation, SyncStatus};
use crate::util::today_start_ms;

const DAY_MS: f64 = 86_400_000.0;

/// Only what is worth knowing: that chats are being saved goes without saying.
fn sync_note(status: &SyncStatus) -> Option<&'static str> {
    match status {
        SyncStatus::Local => Some("Chats stay in this browser"),
        SyncStatus::Error => Some("Not saved, trying again"),
        SyncStatus::Loading | SyncStatus::Synced | SyncStatus::Saving => None,
    }
}

/// The heading a chat is listed under, by when it was last used.
fn age(updated_at: f64, today: f64) -> &'static str {
    if updated_at >= today {
        "Today"
    } else if updated_at >= today - DAY_MS {
        "Yesterday"
    } else if updated_at >= today - 7.0 * DAY_MS {
        "Previous 7 days"
    } else {
        "Older"
    }
}

fn matches(conversation: &Conversation, needle: &str) -> bool {
    needle.is_empty()
        || conversation.title.to_lowercase().contains(needle)
        || conversation.turns.iter().any(|t| {
            t.user.to_lowercase().contains(needle)
                || t.result
                    .as_ref()
                    .is_some_and(|r| r.content.to_lowercase().contains(needle))
        })
}

#[component]
fn RenameChat(title: String, on_done: EventHandler<Option<String>>) -> Element {
    let mut text = use_signal(move || title.clone());
    rsx! {
        form { class: "rename", onsubmit: move |event| { event.prevent_default(); on_done.call(Some(text())); },
            input {
                value: "{text}",
                maxlength: "80",
                "aria-label": "Chat title",
                onmounted: move |event| { spawn(async move { let _ = event.set_focus(true).await; }); },
                oninput: move |event| text.set(event.value()),
                onblur: move |_| on_done.call(Some(text())),
                onkeydown: move |event| if event.key() == Key::Escape { event.prevent_default(); on_done.call(None); },
            }
        }
    }
}

#[component]
pub fn Sidebar(
    active_id: Option<String>,
    busy: bool,
    user: Option<User>,
    picked: Signal<Option<Selection>>,
    in_overview: bool,
    on_new: EventHandler<()>,
    on_overview: EventHandler<()>,
    on_select: EventHandler<String>,
    on_delete: EventHandler<Vec<String>>,
    on_close: EventHandler<()>,
    on_open_settings: EventHandler<()>,
    /// Only for administrators.
    on_open_admin: Option<EventHandler<()>>,
) -> Element {
    let store = use_context::<Store>();
    let phone = use_phone();
    let mut picked = picked;
    let mut query = use_signal(String::new);
    let mut renaming = use_signal(|| None::<String>);

    let conversations = (store.conversations)();
    let status = (store.status)();
    let needle = query().trim().to_lowercase();
    let today = today_start_ms();
    let shown: Vec<Conversation> = conversations
        .iter()
        .filter(|c| matches(c, &needle))
        .cloned()
        .collect();
    let mut groups: Vec<(&'static str, Vec<Conversation>)> = Vec::new();
    for conversation in &shown {
        let label = age(conversation.updated_at, today);
        match groups.iter_mut().find(|(l, _)| *l == label) {
            Some((_, items)) => items.push(conversation.clone()),
            None => groups.push((label, vec![conversation.clone()])),
        }
    }

    let order: Vec<String> = groups
        .iter()
        .flat_map(|(_, items)| items.iter().map(|c| c.id.clone()))
        .collect();
    use_glide(".history :is(h2,.chat-row)", order.clone());
    // Only what is listed counts, so a search never deletes hidden chats.
    let picking = picked();
    let chosen = picking
        .as_ref()
        .map(|p| p.among(&order))
        .unwrap_or_default();
    // "Select all" leaves shared chats alone: other people use them too.
    let own: Vec<String> = groups
        .iter()
        .flat_map(|(_, items)| {
            items
                .iter()
                .filter(|c| c.shared.is_none())
                .map(|c| c.id.clone())
        })
        .collect();
    let some_shared = own.len() < order.len();
    let all_label = if some_shared {
        "All but shared"
    } else {
        "Select all"
    };
    let all_chosen = !own.is_empty() && own.iter().all(|id| chosen.contains(id));
    let pick = {
        let order = order.clone();
        Callback::new(move |(id, range): (String, bool)| {
            let mut next = picked().unwrap_or_default();
            next.click(&order, &id, range);
            picked.set(Some(next));
        })
    };
    let rename = {
        let store = store.clone();
        Callback::new(move |(id, title): (String, Option<String>)| {
            // Leaving the field after Enter or Escape must not save again.
            if renaming.peek().as_ref() != Some(&id) {
                return;
            }
            renaming.set(None);
            let title = title.map(|t| t.trim().to_string()).unwrap_or_default();
            let mut conversations = store.conversations;
            let changed = conversations
                .peek()
                .iter()
                .any(|c| c.id == id && c.title != title);
            if !title.is_empty() && changed {
                if let Some(item) = conversations.write().iter_mut().find(|c| c.id == id) {
                    item.title = title;
                }
            }
        })
    };

    rsx! {
        aside { class: "sidebar", "aria-label": "Chats",
            header {
                span { class: "brand", Brand {} }
                button { r#type: "button", class: "icon-button", onclick: move |_| on_close.call(()), "aria-label": "Hide sidebar", title: "Hide sidebar", Icon { d: if phone { icons::CLOSE } else { icons::SIDEBAR } } }
            }
            nav { class: "sidebar-nav", "aria-label": "Veilgate",
                button { r#type: "button", onclick: move |_| on_new.call(()), disabled: busy, title: "Ctrl or ⌘ + K", Icon { d: icons::NEW_CHAT } "New chat" }
                if !phone {
                    button { r#type: "button", class: if in_overview { "active" }, "aria-current": if in_overview { "page" }, onclick: move |_| on_overview.call(()), Icon { d: icons::CHART } "Overview" }
                }
                if let Some(open) = on_open_admin {
                    button { r#type: "button", onclick: move |_| open.call(()), Icon { d: icons::SERVER } "Admin" }
                }
            }
            if !conversations.is_empty() {
                div { class: "history-tools",
                    label { class: "search",
                        Icon { d: icons::SEARCH }
                        span { class: "sr-only", "Search chats" }
                        input {
                            r#type: "search",
                            value: "{query}",
                            placeholder: "Search chats",
                            oninput: move |event| query.set(event.value()),
                            onkeydown: move |event| if event.key() == Key::Escape && !query.peek().is_empty() { event.prevent_default(); query.set(String::new()); },
                        }
                    }
                    button { r#type: "button", class: "icon-button", class: if picking.is_some() { "on" }, disabled: busy, "aria-pressed": "{picking.is_some()}", "aria-label": "Select chats", title: "Select chats",
                        onclick: move |_| { let next = if picked().is_some() { None } else { Some(Selection::default()) }; picked.set(next); },
                        Icon { d: icons::SELECT }
                    }
                }
            }
            div { class: "history", class: if picking.is_some() { "picking" },
                if conversations.is_empty() {
                    if status == SyncStatus::Loading {
                        div { class: "history-empty", Spinner { label: "Loading your chats" } }
                    }
                } else if shown.is_empty() {
                    p { class: "history-empty", "No chat contains “{query}”." }
                }
                for (label, items) in groups {
                    section { key: "{label}", "aria-label": "{label}",
                        h2 { "{label}" }
                        ul {
                            {items.into_iter().map(|conversation| {
                                    let id = conversation.id.clone();
                                    let title = conversation.title.clone();
                                    let active = active_id.as_ref() == Some(&id);
                                    let checked = chosen.contains(&id);
                                    let members = conversation.shared.as_ref().map(|s| format!("Shared with {}", s.members.join(", ")));
                                    rsx! {
                                        li { key: "{id}", class: "chat-row", class: if active { "active" }, class: if checked { "picked" },
                                            if picking.is_some() {
                                                button { r#type: "button", class: "chat-link", role: "checkbox", "aria-checked": "{checked}", title: "{title}",
                                                    onclick: { let id = id.clone(); move |event| pick.call((id.clone(), event.modifiers().shift())) },
                                                    span { class: "tick", "aria-hidden": "true", if checked { Icon { d: icons::CHECK } } }
                                                    span { class: "chat-title", "{title}" }
                                                    if let Some(members) = members { span { class: "shared-mark", title: "{members}", Icon { d: icons::PEOPLE } } }
                                                }
                                            } else if renaming().as_ref() == Some(&id) {
                                                RenameChat { title: title.clone(), on_done: { let id = id.clone(); move |next| rename.call((id.clone(), next)) } }
                                            } else {
                                                button { r#type: "button", class: "chat-link", title: "{title}", disabled: busy && !active, "aria-current": if active { "true" },
                                                    onclick: { let id = id.clone(); move |_| on_select.call(id.clone()) },
                                                    span { class: "chat-title", "{title}" }
                                                    if let Some(members) = members { span { class: "shared-mark", title: "{members}", Icon { d: icons::PEOPLE } } }
                                                }
                                                if !phone {
                                                    span { class: "row-actions",
                                                        button { r#type: "button", class: "icon-button", disabled: busy, "aria-label": "Rename {title}", title: "Rename",
                                                            onclick: { let id = id.clone(); move |_| renaming.set(Some(id.clone())) }, Icon { d: icons::EDIT } }
                                                        button { r#type: "button", class: "icon-button", disabled: busy, "aria-label": "Delete {title}", title: "Delete",
                                                            onclick: { let id = id.clone(); move |_| on_delete.call(vec![id.clone()]) }, Icon { d: icons::TRASH } }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                })}
                        }
                    }
                }
            }
            if picking.is_some() {
                SelectionBar {
                    count: chosen.len(),
                    what: "chats",
                    all_label,
                    all_chosen,
                    on_all: move |_| {
                        let mut next = Selection::default();
                        next.choose_all(if all_chosen { Vec::new() } else { own.clone() });
                        picked.set(Some(next));
                    },
                    on_cancel: move |_| picked.set(None),
                    on_delete: move |_| on_delete.call(chosen.clone()),
                }
            } else {
                button { r#type: "button", class: "account-button", onclick: move |_| on_open_settings.call(()), "aria-label": "Settings",
                    if let Some(user) = user.clone() { Avatar { user, class: "small" } }
                    span { class: "account-copy",
                        b { {user.as_ref().map_or("Settings", |u| u.username.as_str())} }
                        if let Some(note) = sync_note(&status) {
                            small { class: if status == SyncStatus::Error { "sync-error" }, title: "{(store.sync_error)()}", "{note}" }
                        }
                    }
                    Icon { d: icons::GEAR }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chats_are_grouped_by_calendar_day() {
        let today = 10.0 * DAY_MS;
        assert_eq!(age(today, today), "Today");
        assert_eq!(age(today - 1.0, today), "Yesterday");
        assert_eq!(age(today - DAY_MS - 1.0, today), "Previous 7 days");
        assert_eq!(age(today - 7.0 * DAY_MS - 1.0, today), "Older");
    }
}
