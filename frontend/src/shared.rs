use dioxus::prelude::*;
use serde::Deserialize;

use crate::api;
use crate::common::{Brand, Footer, RouteMark, Spinner};
use crate::markdown::Markdown;
use crate::types::{ChatResult, Conversation, ConversationTurn, SharedFrom};
use crate::util::{format_date, now_ms, random_hex, session_set};

pub const IMPORT_STORAGE: &str = "veilgate-import-conversation";

#[derive(Clone, PartialEq, Deserialize)]
struct SharedTurn {
    id: String,
    user: String,
    #[serde(default)]
    author: Option<String>,
    #[serde(default)]
    answer: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    stopped: bool,
}

#[derive(Clone, PartialEq, Deserialize)]
struct Shared {
    title: String,
    turns: Vec<SharedTurn>,
    owner: String,
    visibility: String,
    updated_at: f64,
    #[serde(default)]
    is_owner: bool,
}

fn as_conversation(shared: &Shared, share_id: &str) -> Conversation {
    Conversation {
        id: random_hex(16),
        title: shared.title.clone(),
        updated_at: now_ms(),
        shared_from: Some(SharedFrom {
            id: share_id.to_string(),
            owner: shared.owner.clone(),
        }),
        turns: shared
            .turns
            .iter()
            .map(|turn| ConversationTurn {
                id: random_hex(16),
                user: turn.user.clone(),
                result: turn
                    .answer
                    .as_ref()
                    .filter(|a| !a.is_empty())
                    .map(|answer| ChatResult {
                        content: answer.clone(),
                        model: turn.model.clone().unwrap_or_default(),
                        provider: turn.provider.clone().unwrap_or_else(|| "local".into()),
                        stopped: Some(turn.stopped),
                        ..Default::default()
                    }),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn meta(data: &Shared) -> String {
    format!(
        "Shared by {}{} on {}",
        data.owner,
        if data.is_owner { " (you)" } else { "" },
        format_date(data.updated_at)
    )
}

#[component]
pub fn SharedView(
    id: String,
    signed_in: bool,
    on_sign_in: EventHandler<()>,
    on_open_app: EventHandler<()>,
) -> Element {
    let share_id = id.clone();
    let mut shared = use_signal(|| None::<Shared>);
    let mut failure = use_signal(|| None::<(String, bool)>);

    use_hook({
        let id = id.clone();
        move || {
            spawn(async move {
                match api::get(&format!("/v1/veilgate/shares/{}", api::encode(&id))).await {
                    Ok(reply) if reply.ok() => match reply.json::<Shared>() {
                        Ok(data) => {
                            if signed_in && !data.is_owner {
                                session_set(
                                    IMPORT_STORAGE,
                                    &serde_json::to_string(&as_conversation(&data, &id))
                                        .unwrap_or_default(),
                                );
                                on_open_app.call(());
                                return;
                            }
                            shared.set(Some(data));
                        }
                        Err(e) => failure.set(Some((e, false))),
                    },
                    Ok(reply) => {
                        failure.set(Some((reply.error(), reply.status == 401 && !signed_in)))
                    }
                    Err(e) => failure.set(Some((e, false))),
                }
            });
        }
    });

    let continue_copy = move |_| {
        if let Some(data) = shared() {
            session_set(
                IMPORT_STORAGE,
                &serde_json::to_string(&as_conversation(&data, &share_id)).unwrap_or_default(),
            );
            on_open_app.call(());
        }
    };

    rsx! {
        main { class: "shared-page",
            header { class: "topbar",
                button { r#type: "button", class: "brand", title: "Open Veilgate", onclick: move |_| on_open_app.call(()), Brand {} }
                div { class: "topbar-tools",
                    if !signed_in {
                        button { r#type: "button", class: "button primary", onclick: move |_| on_sign_in.call(()), "Sign in to continue" }
                    } else if shared().is_some() {
                        button { r#type: "button", class: "button primary", onclick: continue_copy, "Continue this chat" }
                    }
                }
            }
            div { class: "thread",
                div { class: "thread-column",
                        if let Some((message, sign_in)) = failure() {
                            div { class: "greeting",
                                h2 { "{message}" }
                                if sign_in {
                                    button { r#type: "button", class: "button primary", onclick: move |_| on_sign_in.call(()), "Sign in to open it" }
                                }
                            }
                        } else if let Some(data) = shared() {
                            div { class: "shared-intro",
                                h1 { "{data.title}" }
                                p { {meta(&data)} }
                            }
                        } else {
                            div { class: "greeting", Spinner { label: "Loading the shared chat" } }
                        }
                        for turn in shared().map(|data| data.turns).unwrap_or_default() {
                            section { key: "{turn.id}", class: "turn",
                                div { class: "turn-body",
                                    div { class: "question",
                                        span { class: "question-author", {turn.author.clone().or_else(|| shared().map(|data| data.owner)).unwrap_or_default()} }
                                        p { class: "bubble", "{turn.user}" }
                                    }
                                    if let Some(answer) = turn.answer.clone().filter(|a| !a.is_empty()) {
                                        div { class: "answer",
                                            div { class: "answer-body",
                                                h2 { class: "sr-only", "Kiri" }
                                                Markdown { text: answer }
                                                AnswerSource { provider: turn.provider.clone(), model: turn.model.clone().unwrap_or_default(), stopped: turn.stopped }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                }
                Footer {}
            }
        }
    }
}

#[component]
fn AnswerSource(provider: Option<String>, model: String, stopped: bool) -> Element {
    let cloud = provider.as_deref() == Some("cloud");
    rsx! {
        div { class: "answer-foot",
            if !model.is_empty() {
                span { class: "answer-route",
                    RouteMark { route: if cloud { "cloud" } else { "local" } }
                    b { if cloud { "Cloud" } else { "Local" } }
                    span { class: "answer-model", "{model}" }
                }
            }
            if stopped { span { class: "answer-stopped", "Stopped early" } }
        }
    }
}
