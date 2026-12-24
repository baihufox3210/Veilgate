use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen::{closure::Closure, JsCast};

use crate::api::{self, User};
use crate::chat::{
    send_turn, use_chat, AbortSlot, AGENT_KEY, PROVIDER_SELECTION_KEY, THINKING_KEY,
};
use crate::common::{Icon, Modal, Popover, SelectionBar};
use crate::composer::{Composer, ConversationPromptDialog};
use crate::deletion::Deletion;
use crate::device::use_phone_provider;
use crate::export::download_conversation;
use crate::icons;
use crate::overview::Overview;
use crate::request_log::text_of;
use crate::route_panel::{ModelsStatus, RoutePanel};
use crate::selection::Selection;
use crate::settings::Settings;
use crate::share::ShareDialog;
use crate::shared::IMPORT_STORAGE;
use crate::sidebar::Sidebar;
use crate::store::use_store;
use crate::thread::{EmptyChat, Thread};
use crate::types::{Conversation, Phase, RouteInfo, SettingsPage, SyncStatus, ToolOption};
use crate::util::{
    document, focus_element, local_get, local_set, now_ms, session_get, session_remove, window,
};

const TOOLS_KEY: &str = "veilgate-tools";
const SIDEBAR_KEY: &str = "veilgate-sidebar";
const ROUTE_PANEL_KEY: &str = "veilgate-route-panel";
pub const PROMPT_ID: &str = "request-prompt";

#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Chat,
    Overview,
}

#[derive(Clone, PartialEq)]
pub struct Notice {
    pub ok: bool,
    pub message: String,
}

fn read_json_list(key: &str) -> Vec<String> {
    local_get(key)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// The agents and the tools the signed-in person can use.
async fn load_tools() -> Option<(Vec<(String, String)>, Vec<ToolOption>)> {
    let body = api::load::<Value>("/v1/veilgate/tools").await.ok()?;
    let items = |key: &str| body[key].as_array().cloned().unwrap_or_default();
    let agents = items("agents")
        .iter()
        .map(|t| (text_of(&t["id"]), text_of(&t["name"])))
        .collect();
    if body["enabled"].as_bool() == Some(false) {
        return Some((agents, Vec::new()));
    }
    let mut options: Vec<ToolOption> = Vec::new();
    for (key, group) in [("builtin", "builtin"), ("tools", "tool")] {
        options.extend(items(key).iter().map(|t| ToolOption {
            name: text_of(&t["name"]),
            description: text_of(&t["description"]),
            group,
        }));
    }
    options.extend(items("mcp").iter().map(|server| {
        let count = server["tools"].as_array().map_or(0, Vec::len);
        let about = text_of(&server["description"]);
        ToolOption {
            name: text_of(&server["name"]),
            description: format!(
                "{count} tool{}{}{about}",
                if count == 1 { "" } else { "s" },
                if about.is_empty() { "" } else { ". " },
            ),
            group: "mcp",
        }
    }));
    Some((agents, options))
}

#[component]
pub fn App(
    user: Option<User>,
    on_sign_out: EventHandler<()>,
    on_delete_account: EventHandler<Value>,
    deleting_account: bool,
    delete_error: String,
    on_user_change: EventHandler<User>,
    notice: Option<Notice>,
    on_dismiss_notice: EventHandler<()>,
) -> Element {
    let mut chat = use_chat();
    let phone = use_phone_provider().get();
    let mut view = use_signal(|| View::Chat);
    let mut drawer_open = use_signal(|| false);
    let mut sidebar_open = use_signal(|| local_get(SIDEBAR_KEY).as_deref() != Some("closed"));
    let mut route_open = use_signal(|| local_get(ROUTE_PANEL_KEY).as_deref() == Some("open"));
    let mut menu_open = use_signal(|| false);
    let mut picked_chats = use_signal(|| None::<Selection>);
    let mut deletion = use_signal(|| None::<Deletion>);
    let mut configured = use_signal(|| (String::new(), String::new()));
    let mut models_ready = use_signal(|| true);
    let mut models_status = use_signal(|| ModelsStatus::Loading);
    let mut models_version = use_signal(|| 0u32);
    let mut tool_options = use_signal(|| None::<Vec<ToolOption>>);
    let mut enabled_tools = use_signal(|| read_json_list(TOOLS_KEY));
    let mut share_open = use_signal(|| false);
    let mut prompt_open = use_signal(|| false);
    let mut settings_page = use_signal(|| None::<SettingsPage>);
    let mut copy_notice = use_signal(|| None::<String>);
    let abort: AbortSlot = use_hook(|| Rc::new(RefCell::new(None)));

    let busy = use_memo(move || (chat.phase)().busy());
    let store = use_store(user.clone(), busy);
    use_context_provider(|| store.clone());

    use_effect(move || {
        local_set(
            TOOLS_KEY,
            &serde_json::to_string(&enabled_tools()).unwrap_or_default(),
        )
    });
    use_effect(move || local_set(AGENT_KEY, &(chat.agent)()));
    use_effect(move || local_set(THINKING_KEY, &(chat.thinking)()));
    use_effect(move || local_set(PROVIDER_SELECTION_KEY, &(chat.provider_selection)()));
    use_effect(move || local_set(SIDEBAR_KEY, if sidebar_open() { "open" } else { "closed" }));
    use_effect(move || {
        local_set(
            ROUTE_PANEL_KEY,
            if route_open() { "open" } else { "closed" },
        )
    });

    // Settings can change the tools, so they are read again when it closes.
    let settings_open = settings_page().is_some();
    let user_id = user.as_ref().map(|u| u.id.clone());
    use_effect(use_reactive!(|(settings_open, user_id)| {
        let _ = &user_id;
        if settings_open {
            return;
        }
        spawn(async move {
            let Some((agents, options)) = load_tools().await else {
                return;
            };
            chat.agents.set(agents);
            let known = |name: &String| options.iter().any(|o| &o.name == name);
            let current = enabled_tools.peek().clone();
            if !current.iter().all(known) {
                enabled_tools.set(current.into_iter().filter(known).collect());
            }
            tool_options.set(Some(options));
        });
    }));

    use_effect(use_reactive!(|models_version| {
        let _ = models_version;
        spawn(async move {
            match api::load::<Value>("/v1/veilgate/config").await {
                Ok(data) if data["local_model"].is_string() && data["cloud_model"].is_string() => {
                    models_ready.set(data["configured"].as_bool() != Some(false));
                    configured.set((
                        text_of(&data["local_model"]).trim().to_string(),
                        text_of(&data["cloud_model"]).trim().to_string(),
                    ));
                    models_status.set(ModelsStatus::Loaded);
                }
                _ => models_status.set(ModelsStatus::Error),
            }
        });
    }));

    // A shared conversation opened from its link arrives as a copy.
    let pending_copy = use_hook(|| {
        let stored = session_get(IMPORT_STORAGE);
        session_remove(IMPORT_STORAGE);
        stored
            .and_then(|s| serde_json::from_str::<Conversation>(&s).ok())
            .filter(|c| !c.id.is_empty())
    });
    let copy_handled = use_hook(|| Rc::new(RefCell::new(false)));
    {
        let store = store.clone();
        use_effect(move || {
            let status = (store.status)();
            let list = (store.conversations)();
            let Some(copy) = pending_copy.clone() else {
                return;
            };
            if *copy_handled.borrow() || status == SyncStatus::Loading {
                return;
            }
            *copy_handled.borrow_mut() = true;
            let source = |c: &Conversation| c.shared_from.as_ref().map(|s| s.id.clone());
            let earlier = list
                .iter()
                .find(|c| c.shared_from.is_some() && source(c) == source(&copy))
                .cloned();
            if let Some(earlier) = earlier {
                chat.open(Some(&earlier));
                copy_notice.set(Some(
                    "You already have a copy of this conversation, so it was opened.".into(),
                ));
                return;
            }
            let mut conversations = store.conversations;
            conversations.write().insert(0, copy.clone());
            chat.open(Some(&copy));
            let owner = copy.shared_from.as_ref().map(|s| s.owner.clone());
            let (whose, who) = match owner {
                Some(owner) => (format!("{owner}'s"), owner),
                None => ("a shared".into(), "Its owner".into()),
            };
            copy_notice.set(Some(format!(
                "This is your own copy of {whose} conversation. {who} will not see what you add."
            )));
        });
    }

    let select_conversation = {
        let store = store.clone();
        move |id: String| {
            if busy() {
                return;
            }
            let selected = store
                .conversations
                .peek()
                .iter()
                .find(|c| c.id == id)
                .cloned();
            chat.open(selected.as_ref());
            view.set(View::Chat);
            drawer_open.set(false);
        }
    };
    let new_conversation = Callback::new(move |()| {
        if busy() {
            return;
        }
        chat.open(None);
        view.set(View::Chat);
        drawer_open.set(false);
        focus_element(PROMPT_ID);
    });
    let keyboard = use_hook(move || {
        let handler = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(
            move |event: web_sys::KeyboardEvent| {
                // An open dialog or menu deals with its own keys first.
                let in_dialog = || {
                    document()
                        .query_selector("dialog[open]")
                        .ok()
                        .flatten()
                        .is_some()
                };
                if event.default_prevented() || event.is_composing() || in_dialog() {
                    return;
                }
                if (event.meta_key() || event.ctrl_key()) && event.key().to_lowercase() == "k" {
                    event.prevent_default();
                    new_conversation.call(());
                }
                if event.key() == "Escape" {
                    drawer_open.set(false);
                    chat.picked.set(None);
                    picked_chats.set(None);
                }
            },
        );
        let _ =
            window().add_event_listener_with_callback("keydown", handler.as_ref().unchecked_ref());
        Rc::new(handler)
    });
    {
        let abort = abort.clone();
        use_drop(move || {
            let _ = window().remove_event_listener_with_callback(
                "keydown",
                keyboard.as_ref().as_ref().unchecked_ref(),
            );
            if let Some(controller) = abort.borrow_mut().take() {
                controller.abort();
            }
        });
    }

    let active_id = (chat.active_id)();
    let conversations = (store.conversations)();
    let active = conversations
        .iter()
        .find(|c| Some(&c.id) == active_id.as_ref())
        .cloned();
    let turns = active.as_ref().map(|c| c.turns.clone()).unwrap_or_default();
    let turn_ids: Vec<String> = turns.iter().map(|t| t.id.clone()).collect();
    let conversation_prompt = active.as_ref().map_or_else(
        || (chat.draft_prompt)(),
        |c| c.prompt.clone().unwrap_or_default(),
    );

    let confirm_delete = {
        let store = store.clone();
        move |_| {
            let Some(action) = deletion() else { return };
            if busy() {
                return;
            }
            let mut conversations = store.conversations;
            let left = action.apply(conversations.peek().clone(), now_ms());
            let active_id = (chat.active_id)();
            let active = left
                .iter()
                .find(|c| Some(&c.id) == active_id.as_ref())
                .cloned();
            conversations.set(left);
            match (&active, &action) {
                (Some(conversation), Deletion::Turns(..)) => {
                    chat.inspected.set(None);
                    chat.show_latest(Some(conversation));
                }
                (None, _) if active_id.is_some() => chat.open(None),
                _ => {}
            }
            chat.picked.set(None);
            picked_chats.set(None);
            deletion.set(None);
        }
    };

    let send_feedback = {
        let store = store.clone();
        move |(turn_id, rating): (String, i8)| {
            let Some(conversation_id) = (chat.active_id)() else {
                return;
            };
            let mut request_id = None;
            let mut conversations = store.conversations;
            for turn in conversations
                .write()
                .iter_mut()
                .filter(|c| c.id == conversation_id)
                .flat_map(|c| c.turns.iter_mut())
                .filter(|t| t.id == turn_id)
            {
                request_id = turn.result.as_ref().and_then(|r| r.id.clone());
                if request_id.is_some() {
                    turn.feedback = Some(rating);
                }
            }
            let Some(request_id) = request_id else { return };
            spawn(async move {
                let _ = api::call(
                    "POST",
                    "/v1/veilgate/feedback",
                    Some(json!({"request_id": request_id, "rating": rating})),
                )
                .await;
                chat.stats_version += 1;
            });
        }
    };

    let start_send = {
        let (store, abort, user) = (store.clone(), abort.clone(), user.clone());
        Callback::new(move |(text, replace_from): (String, Option<usize>)| {
            let (store, abort, user) = (store.clone(), abort.clone(), user.clone());
            let tools = enabled_tools.peek().clone();
            spawn(send_turn(
                chat,
                store,
                abort,
                user,
                tools,
                text,
                replace_from,
            ));
        })
    };
    let resend = {
        let turns = turns.clone();
        Callback::new(move |(turn_id, text): (String, Option<String>)| {
            if let Some(index) = turns.iter().position(|t| t.id == turn_id) {
                let text = text.unwrap_or_else(|| turns[index].user.clone());
                start_send.call((text, Some(index)));
            }
        })
    };
    let on_stop = {
        let abort = abort.clone();
        move |_| {
            if let Some(controller) = abort.borrow().as_ref() {
                controller.abort();
            }
        }
    };

    let is_busy = busy();
    let phase = (chat.phase)();
    let in_settings = settings_page();
    let in_overview = view() == View::Overview && !phone;
    let (local_model, cloud_model) = configured();
    let status = models_status();
    let is_admin = user.as_ref().is_none_or(|u| u.is_admin);
    let shared = active.as_ref().and_then(|c| c.shared.clone());
    let has_turns = !turns.is_empty();

    // The panel shows the exchange that was clicked, or the latest one.
    let inspected = (chat.inspected)().and_then(|id| turns.iter().find(|t| t.id == id));
    let shown_turn = inspected.or(turns.last());
    let (shown_phase, route) = match inspected.and_then(|t| t.result.as_ref()) {
        Some(result) => (Phase::Complete, RouteInfo::from_result(result)),
        None => (phase, (chat.route)()),
    };
    let preview = shown_turn.and_then(|t| (chat.previews)().get(&t.id).cloned());
    let route_visible = route_open() && !phone && !in_overview && in_settings.is_none();
    let picking = (chat.picked)();
    let picked = picking
        .as_ref()
        .map(|p| p.among(&turn_ids))
        .unwrap_or_default();
    let all_picked = has_turns && picked.len() == turn_ids.len();
    let confirmation = deletion().map(|d| d.describe(&conversations, user.is_some()));
    let title = active.as_ref().map(|c| c.title.clone()).unwrap_or_default();
    let members = shared.as_ref().map(|s| s.members.join(", "));

    rsx! {
        div {
            class: "app",
            class: if !sidebar_open() && in_settings.is_none() { "sidebar-closed" },
            class: if drawer_open() { "drawer-open" },
            class: if route_visible { "route-open" },
            if let Some(page) = in_settings {
                Settings {
                    user: user.clone(),
                    page,
                    on_page_change: move |p| settings_page.set(Some(p)),
                    on_user_change: move |u| on_user_change.call(u),
                    on_sign_out: {
                        let store = store.clone();
                        move |_| {
                            let store = store.clone();
                            spawn(async move {
                                store.flush().await;
                                on_sign_out.call(());
                            });
                        }
                    },
                    on_close: move |_| settings_page.set(None),
                    on_models_saved: move |_| models_version += 1,
                    on_delete_account,
                    deleting_account,
                    delete_error: delete_error.clone(),
                }
            } else {
            Sidebar {
                active_id: active_id.clone().filter(|_| !in_overview),
                busy: is_busy,
                user: user.clone(),
                picked: picked_chats,
                in_overview,
                on_new: move |_| new_conversation.call(()),
                on_overview: move |_| view.set(View::Overview),
                on_select: select_conversation,
                on_delete: move |ids| deletion.set(Some(Deletion::Conversations(ids))),
                on_close: move |_| if phone { drawer_open.set(false) } else { sidebar_open.set(false) },
                on_open_settings: move |_| { settings_page.set(Some(SettingsPage::General)); drawer_open.set(false); },
                on_open_admin: is_admin.then(|| {
                    let first = if user.is_some() { SettingsPage::Users } else { SettingsPage::Prompt };
                    EventHandler::new(move |_| { settings_page.set(Some(first)); drawer_open.set(false); })
                }),
            }
            div { class: "drawer-scrim", onclick: move |_| drawer_open.set(false), "aria-hidden": "true" }

            main { class: "main",
                header { class: "topbar",
                    if phone {
                        button { r#type: "button", class: "icon-button", onclick: move |_| drawer_open.set(true), "aria-label": "Open chats", "aria-expanded": "{drawer_open()}", Icon { d: icons::MENU } }
                    } else if !sidebar_open() {
                        button { r#type: "button", class: "icon-button", onclick: move |_| sidebar_open.set(true), "aria-label": "Show sidebar", title: "Show sidebar", Icon { d: icons::SIDEBAR } }
                        button { r#type: "button", class: "icon-button", onclick: move |_| new_conversation.call(()), disabled: is_busy, "aria-label": "New chat", title: "New chat", Icon { d: icons::NEW_CHAT } }
                    }
                    h1 { class: "topbar-title", title: if !in_overview { "{title}" }, if in_overview { "Overview" } else { "{title}" } }
                    if !in_overview { div { class: "topbar-tools",
                        if has_turns {
                            if let Some(members) = members {
                                button { r#type: "button", class: "button quiet", title: "Shared with {members}", onclick: move |_| share_open.set(true), Icon { d: icons::PEOPLE } "{shared.as_ref().map_or(0, |s| s.members.len())}" }
                            } else if user.is_some() && !phone {
                                button { r#type: "button", class: "button quiet", onclick: move |_| share_open.set(true), "Share" }
                            }
                            if !phone {
                                button { r#type: "button", class: "button quiet", class: if picking.is_some() { "on" }, disabled: is_busy, "aria-pressed": "{picking.is_some()}", title: "Pick messages to delete",
                                    onclick: move |_| { let next = if (chat.picked)().is_some() { None } else { Some(Selection::default()) }; chat.picked.set(next); },
                                    "Select"
                                }
                            }
                            Popover {
                                open: menu_open,
                                class: "end",
                                trigger: rsx! {
                                    button { r#type: "button", class: "icon-button", "aria-label": "More for this chat", title: "More", "aria-expanded": "{menu_open()}", onclick: move |_| menu_open.set(!menu_open()), Icon { d: icons::MORE } }
                                },
                                div { class: "menu", role: "menu", onclick: move |_| menu_open.set(false),
                                    if phone {
                                        button { r#type: "button", role: "menuitem", disabled: is_busy, onclick: move |_| chat.picked.set(Some(Selection::default())), Icon { d: icons::SELECT } "Select messages" }
                                        if user.is_some() {
                                            button { r#type: "button", role: "menuitem", onclick: move |_| share_open.set(true), Icon { d: icons::SHARE } "Share" }
                                        }
                                    }
                                    for (format, label) in [("markdown", "Export as Markdown"), ("json", "Export as JSON")] {
                                        button { key: "{format}", r#type: "button", role: "menuitem",
                                            onclick: { let active = active.clone(); move |_| if let Some(c) = &active { download_conversation(c, format) } },
                                            Icon { d: icons::COPY } "{label}"
                                        }
                                    }
                                    button { r#type: "button", role: "menuitem", disabled: is_busy,
                                        onclick: { let id = active_id.clone(); move |_| if let Some(id) = id.clone() { deletion.set(Some(Deletion::Conversations(vec![id]))) } },
                                        Icon { d: icons::TRASH } if shared.as_ref().is_some_and(|s| s.role != "owner") { "Leave chat" } else { "Delete chat" }
                                    }
                                }
                            }
                        }
                        if !phone {
                            button { r#type: "button", class: "button quiet", class: if route_visible { "on" }, onclick: move |_| route_open.set(!route_open()), title: "How messages are routed", "aria-pressed": "{route_visible}", "Route" }
                        }
                        if phone {
                            button { r#type: "button", class: "icon-button", onclick: move |_| new_conversation.call(()), disabled: is_busy, "aria-label": "New chat", Icon { d: icons::NEW_CHAT } }
                        }
                    } }
                }

                if in_overview {
                    Overview { phase, refresh_key: (chat.stats_version)(), log: (chat.request_log)(), on_clear_log: move |_| chat.request_log.set(Vec::new()) }
                } else {
                    div { class: "chat", class: if !has_turns { "fresh" },
                        if has_turns {
                            Thread {
                                key: "{active_id.clone().unwrap_or_default()}",
                                chat,
                                user: user.clone(),
                                turns: turns.clone(),
                                memory: active.as_ref().and_then(|c| c.memory.clone()),
                                shared: shared.clone(),
                                busy: is_busy,
                                on_feedback: send_feedback,
                                on_delete_turn: move |turn_id| if let Some(id) = (chat.active_id)() { deletion.set(Some(Deletion::Turns(id, vec![turn_id]))) },
                                on_regenerate: move |turn_id| resend.call((turn_id, None)),
                                on_edit: move |(turn_id, text)| resend.call((turn_id, Some(text))),
                                on_inspect: (!phone).then(|| EventHandler::new(move |turn_id| { chat.inspected.set(Some(turn_id)); route_open.set(true); })),
                            }
                        } else {
                            EmptyChat { ready: models_ready(), can_set_up: is_admin && !phone, is_admin, on_open_models: move |_| settings_page.set(Some(SettingsPage::Models)) }
                        }
                        if picking.is_some() && has_turns {
                            div { class: "dock",
                                SelectionBar {
                                    count: picked.len(),
                                    what: "messages",
                                    all_label: "Select all",
                                    all_chosen: all_picked,
                                    on_all: move |_| {
                                        let ids = if all_picked { Vec::new() } else { turn_ids.clone() };
                                        let mut next = Selection::default();
                                        next.choose_all(ids);
                                        chat.picked.set(Some(next));
                                    },
                                    on_cancel: move |_| chat.picked.set(None),
                                    on_delete: move |_| if let Some(id) = (chat.active_id)() { deletion.set(Some(Deletion::Turns(id, picked.clone()))) },
                                }
                            }
                        } else if models_ready() || has_turns {
                            Composer {
                                chat,
                                busy: is_busy,
                                local_model: local_model.clone(),
                                cloud_model: cloud_model.clone(),
                                cloud_available: status != ModelsStatus::Loaded || !cloud_model.is_empty(),
                                on_submit: move |_| start_send.call(((chat.prompt)(), None)),
                                on_stop,
                                prompt_set: !conversation_prompt.is_empty(),
                                on_open_prompt: user.as_ref().map(|_| EventHandler::new(move |_| prompt_open.set(true))),
                                tool_options: tool_options(),
                                enabled_tools: enabled_tools(),
                                on_tools_change: move |names| enabled_tools.set(names),
                                on_open_tools: move |_| settings_page.set(Some(SettingsPage::Tools)),
                            }
                        }
                    }
                }
            }

            if route_visible {
                RoutePanel {
                    phase: shown_phase,
                    route,
                    preview,
                    message: inspected.map(|t| t.user.clone()).unwrap_or_default(),
                    selection: (chat.provider_selection)(),
                    local_model: local_model.clone(),
                    cloud_model: cloud_model.clone(),
                    models_status: status,
                    log: (chat.request_log)().first().filter(|_| inspected.is_none()).cloned(),
                    on_close: move |_| route_open.set(false),
                }
            }
            }

            if prompt_open() {
                ConversationPromptDialog {
                    prompt: conversation_prompt.clone(),
                    on_close: move |_| prompt_open.set(false),
                    on_save: {
                        let store = store.clone();
                        move |next: String| {
                            if let Some(id) = (chat.active_id)() {
                                let mut conversations = store.conversations;
                                for item in conversations.write().iter_mut().filter(|c| c.id == id) {
                                    item.prompt = (!next.is_empty()).then(|| next.clone());
                                }
                            } else {
                                chat.draft_prompt.set(next);
                            }
                            prompt_open.set(false);
                        }
                    },
                }
            }
            if share_open() {
                if let (Some(conversation), Some(account)) = (active.clone(), user.clone()) {
                    ShareDialog {
                        conversation: conversation.clone(),
                        user: account,
                        on_close: move |_| share_open.set(false),
                        on_shared_chat: {
                            let store = store.clone();
                            let old_id = conversation.id.clone();
                            move |chat_id: String| {
                                let mut conversations = store.conversations;
                                conversations.write().retain(|c| c.id != old_id);
                                chat.active_id.set(Some(chat_id));
                                share_open.set(false);
                                let store = store.clone();
                                spawn(async move { store.refresh_now().await });
                            }
                        },
                        on_membership_changed: {
                            let store = store.clone();
                            move |_| {
                                let store = store.clone();
                                spawn(async move { store.refresh_now().await });
                            }
                        },
                    }
                }
            }
            if let Some((title, text)) = confirmation {
                Modal { class: "small", on_close: move |_| deletion.set(None),
                    section { class: "dialog", role: "alertdialog", "aria-labelledby": "delete-title", "aria-describedby": "delete-description",
                        h2 { id: "delete-title", "{title}" }
                        p { id: "delete-description", "{text}" }
                        div { class: "dialog-actions",
                            button { r#type: "button", class: "button", onclick: move |_| deletion.set(None), "Cancel" }
                            button { r#type: "button", class: "button danger", onclick: confirm_delete, if title.starts_with("Leave") { "Leave" } else { "Delete" } }
                        }
                    }
                }
            }
            if let Some(n) = notice.clone() {
                div { class: "toast", class: if !n.ok { "error" }, role: "status", span { "{n.message}" } button { r#type: "button", class: "icon-button", onclick: move |_| on_dismiss_notice.call(()), "aria-label": "Dismiss", Icon { d: icons::CLOSE } } }
            } else if let Some(message) = copy_notice() {
                div { class: "toast", role: "status", span { "{message}" } button { r#type: "button", class: "icon-button", onclick: move |_| copy_notice.set(None), "aria-label": "Dismiss", Icon { d: icons::CLOSE } } }
            }
        }
    }
}
