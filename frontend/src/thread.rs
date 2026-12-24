//! The messages of the open conversation.

use dioxus::prelude::*;

use crate::api::User;
use crate::chat::Chat;
use crate::common::{Icon, RouteMark};
use crate::icons;
use crate::markdown::Markdown;
use crate::selection::Selection;
use crate::types::{ChatResult, ConversationMemory, ConversationTurn, SharedInfo, ToolCall};
use crate::util::{copy_text, scroll_to_bottom, sleep};

const THREAD_ID: &str = "conversation-thread";
/// How close to the end counts as reading along with a new answer.
const FOLLOW_PX: f64 = 80.0;

fn markdown_blocks(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut blocks = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut fence = String::new();
    let mut math = false;
    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        let opener = if indent <= 3 {
            let first = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
            first
                .map(|c| trimmed.chars().take_while(|x| *x == c).collect::<String>())
                .filter(|s| s.len() >= 3)
        } else {
            None
        };
        if !fence.is_empty() {
            if let Some(o) = &opener {
                if o.starts_with(fence.chars().next().unwrap_or('`')) && o.len() >= fence.len() {
                    fence.clear();
                }
            }
        } else if let Some(o) = opener {
            fence = o;
        } else if line.trim() == "$$" {
            math = !math;
        } else if !math && line.trim().is_empty() && !current.is_empty() {
            if let Some(next) = lines.get(index + 1) {
                if !next.starts_with(char::is_whitespace) {
                    blocks.push(current.join("\n"));
                    current.clear();
                    continue;
                }
            }
        }
        current.push(line);
    }
    blocks.push(current.join("\n"));
    blocks
}

/// Why it stayed here, when that was not the person's own choice.
fn policy_note(rule: &str) -> Option<&'static str> {
    Some(match rule {
        "privacy.never_cloud" => "Kept local by the privacy policy",
        "privacy.unredactable" => "Kept local, it could not be masked safely",
        "key.local_only" => "This key may only use the local model",
        "key.budget" => "The key's budget is used up, so it stayed local",
        "user.budget" => "Your budget is used up, so it stayed local",
        "guard.injection" => "Kept local, it may be a prompt injection",
        _ => return None,
    })
}

fn side_name(provider: &str) -> &'static str {
    if provider == "cloud" {
        "Cloud"
    } else {
        "Local"
    }
}

#[component]
fn CopyButton(text: String) -> Element {
    let mut copied = use_signal(|| false);
    rsx! {
        button {
            r#type: "button",
            class: "icon-button",
            "aria-label": if copied() { "Copied" } else { "Copy" },
            title: "Copy",
            onclick: move |_| {
                let text = text.clone();
                spawn(async move {
                    if copy_text(&text).await {
                        copied.set(true);
                        sleep(1500).await;
                        copied.set(false);
                    }
                });
            },
            if copied() { Icon { d: icons::CHECK } } else { Icon { d: icons::COPY } }
        }
    }
}

#[component]
fn ThinkingBlock(text: String, #[props(default)] live: bool) -> Element {
    rsx! {
        details { class: "aside-block", class: if live { "live" },
            summary { if live { "Thinking…" } else { "Thought process" } }
            div { class: "thinking-text", "{text}" }
        }
    }
}

fn pretty(text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .map(|v| v.to_string())
        .unwrap_or_else(|_| text.to_string())
}

#[component]
fn ToolCalls(calls: Vec<ToolCall>, #[props(default)] live: bool) -> Element {
    let mut names: Vec<&str> = Vec::new();
    for call in &calls {
        if !names.contains(&call.name.as_str()) {
            names.push(&call.name);
        }
    }
    let names = names.join(", ");
    let title = match (live, calls.len()) {
        (true, _) => format!("Using {names}…"),
        (false, 1) => format!("Used {names}"),
        (false, count) => format!("Used {count} tools: {names}"),
    };
    rsx! {
        details { class: "aside-block", class: if live { "live" }, open: live,
            summary { "{title}" }
            for call in calls.iter() {
                div { key: "{call.id}", class: "tool-call", class: if call.ok == Some(false) { "failed" },
                    b { "{call.name}" }
                    " "
                    code { {pretty(&call.arguments)} }
                    if let Some(content) = &call.content {
                        pre { if content.is_empty() { "(empty)" } else { "{content}" } }
                    } else {
                        small { "Running…" }
                    }
                }
            }
        }
    }
}

/// The answer while it is being written.
#[component]
fn LiveAnswer(chat: Chat, follow: Signal<bool>) -> Element {
    let text = (chat.live.text)();
    let thinking = (chat.live.thinking)();
    let tools = (chat.live.tools)();
    use_effect(move || {
        let _ = (
            chat.live.text.read(),
            chat.live.thinking.read(),
            chat.live.tools.read(),
        );
        if *follow.peek() {
            scroll_to_bottom(THREAD_ID);
        }
    });
    rsx! {
        if !tools.is_empty() { ToolCalls { calls: tools, live: true } }
        if !thinking.is_empty() { ThinkingBlock { text: thinking, live: true } }
        if text.is_empty() {
            p { class: "waiting", role: "status",
                if (chat.memory_busy)() { "Saving older messages to memory…" } else { {waiting_text(chat)} }
            }
        } else {
            div { class: "streaming",
                for (index, block) in markdown_blocks(&text).into_iter().enumerate() {
                    Markdown { key: "{index}", text: block }
                }
            }
        }
    }
}

fn waiting_text(chat: Chat) -> &'static str {
    use crate::types::{Phase, Provider};
    match (chat.phase)() {
        Phase::Sending | Phase::Analyzing => "Checking for personal data on this machine…",
        _ => match (chat.route)().provider {
            Some(Provider::Cloud) => "The cloud model is answering…",
            Some(Provider::Local) => "The local model is answering…",
            None => "Choosing a model…",
        },
    }
}

/// Where the answer came from and what was done to the message on the way.
#[component]
fn AnswerFoot(
    turn: ConversationTurn,
    result: ChatResult,
    is_last: bool,
    busy: bool,
    on_feedback: EventHandler<(String, i8)>,
    on_regenerate: EventHandler<String>,
    on_inspect: Option<EventHandler<String>>,
) -> Element {
    let id = turn.id.clone();
    let side = side_name(&result.provider);
    let route = if side == "Cloud" { "cloud" } else { "local" };
    let speed = result.usage.as_ref().and_then(|u| {
        let tokens = u.generation.as_ref()?.completion_tokens;
        let ms = result.performance.as_ref()?.generation_ms;
        (ms > 0.0).then(|| format!("{:.1} tokens/s", tokens as f64 / (ms / 1000.0)))
    });
    let speed = speed.unwrap_or_default();
    let masked = result.routing.redacted_values.unwrap_or(0);
    let mut notes: Vec<String> = Vec::new();
    if result.stopped == Some(true) {
        notes.push("Stopped early".into());
    }
    if masked > 0 {
        notes.push(format!(
            "{masked} personal detail{} masked",
            if masked == 1 { "" } else { "s" }
        ));
    }
    if let Some(found) = result
        .routing
        .output_findings
        .as_ref()
        .filter(|f| !f.is_empty())
    {
        notes.push(format!(
            "{} detail{} you did not write removed from the answer",
            found.len(),
            if found.len() == 1 { "" } else { "s" }
        ));
    }
    match result.routing.fallback_from.as_deref() {
        Some("cloud") => notes.push("The cloud did not respond".into()),
        Some(_) => notes.push("The local model did not respond".into()),
        None => {}
    }
    if let Some(note) = result.routing.rule.as_deref().and_then(policy_note) {
        notes.push(note.into());
    }
    rsx! {
        div { class: "answer-foot",
            if let Some(inspect) = on_inspect {
                button { r#type: "button", class: "answer-route", title: "Show how this message was routed",
                    onclick: { let id = id.clone(); move |_| inspect.call(id.clone()) },
                    RouteMark { route } b { "{side}" } span { class: "answer-model", title: "{speed}", "{result.model}" }
                }
            } else {
                span { class: "answer-route", RouteMark { route } b { "{side}" } span { class: "answer-model", title: "{speed}", "{result.model}" } }
            }
            span { class: "answer-actions",
                CopyButton { text: result.content.clone() }
                if is_last {
                    button { r#type: "button", class: "icon-button", disabled: busy, "aria-label": "Answer again", title: "Answer again", onclick: { let id = id.clone(); move |_| on_regenerate.call(id.clone()) }, Icon { d: icons::RETRY } }
                }
                if result.id.is_some() {
                    for (rating, label, class) in [(1i8, "Good answer", ""), (-1i8, "Bad answer", "down")] {
                        button { key: "{rating}", r#type: "button", class: "icon-button {class}", class: if turn.feedback == Some(rating) { "on" },
                            "aria-label": "{label}", title: "{label}", "aria-pressed": "{turn.feedback == Some(rating)}",
                            onclick: { let id = id.clone(); move |_| on_feedback.call((id.clone(), rating)) },
                            Icon { d: icons::THUMB }
                        }
                    }
                }
            }
        }
        if !notes.is_empty() {
            ul { class: "answer-notes",
                for note in notes { li { key: "{note}", "{note}" } }
            }
        }
    }
}

#[component]
fn EditMessage(
    text: String,
    busy: bool,
    on_send: EventHandler<String>,
    on_cancel: EventHandler<()>,
) -> Element {
    let mut draft = use_signal(move || text.clone());
    let empty = draft().trim().is_empty();
    let rows = (draft().split('\n').count() + 1).min(10);
    let send = move || {
        if !draft.peek().trim().is_empty() && !busy {
            on_send.call(draft());
        }
    };
    rsx! {
        form { class: "edit-form", onsubmit: move |event| { event.prevent_default(); send(); },
            textarea {
                value: "{draft}",
                rows: "{rows}",
                maxlength: "32000",
                "aria-label": "Edit message",
                onmounted: move |event| { spawn(async move { let _ = event.set_focus(true).await; }); },
                oninput: move |event| draft.set(event.value()),
                onkeydown: move |event| {
                    if event.key() == Key::Escape {
                        event.prevent_default();
                        on_cancel.call(());
                    }
                },
            }
            div { class: "edit-foot",
                small { "Replaces everything after it" }
                button { r#type: "button", class: "button", onclick: move |_| on_cancel.call(()), "Cancel" }
                button { r#type: "submit", class: "button primary", disabled: busy || empty, "Send" }
            }
        }
    }
}

#[component]
fn MemoryMarker(text: String) -> Element {
    let mut open = use_signal(|| false);
    rsx! {
        div { class: "memory-marker",
            p {
                "Older messages are kept as a summary. "
                button { r#type: "button", class: "text-action", "aria-expanded": "{open()}", onclick: move |_| open.set(!open()), if open() { "Hide summary" } else { "Show summary" } }
            }
            if open() { div { class: "memory-text", Markdown { text } } }
        }
    }
}

#[component]
pub fn Thread(
    chat: Chat,
    user: Option<User>,
    turns: Vec<ConversationTurn>,
    memory: Option<ConversationMemory>,
    shared: Option<SharedInfo>,
    busy: bool,
    on_feedback: EventHandler<(String, i8)>,
    on_delete_turn: EventHandler<String>,
    on_regenerate: EventHandler<String>,
    on_edit: EventHandler<(String, String)>,
    on_inspect: Option<EventHandler<String>>,
) -> Element {
    let mut chat = chat;
    let mut editing = use_signal(|| None::<String>);
    let mut follow = use_signal(|| true);

    let turn_count = turns.len();
    let newest = turns.last().map(|t| t.id.clone());
    let answered = turns.last().is_some_and(|t| t.result.is_some());
    use_effect(use_reactive!(|newest| {
        let _ = &newest;
        follow.set(true);
    }));
    use_effect(use_reactive!(|(newest, answered)| {
        let _ = (&newest, answered);
        if *follow.peek() {
            scroll_to_bottom(THREAD_ID);
        }
    }));

    let username = user.as_ref().map(|u| u.username.to_lowercase());
    // In a shared chat, messages of the other members carry their name.
    let author_of = |turn: &ConversationTurn| {
        turn.author
            .clone()
            .filter(|a| shared.is_some() && Some(a.to_lowercase()) != username)
    };
    let picked = (chat.picked)();
    let picking = picked.is_some();
    let order: Vec<String> = turns.iter().map(|t| t.id.clone()).collect();
    let pick = Callback::new(move |(id, range): (String, bool)| {
        let mut next = (chat.picked)().unwrap_or_default();
        next.click(&order, &id, range);
        chat.picked.set(Some(next));
    });
    let is_picked = |id: &str| picked.as_ref().is_some_and(|p: &Selection| p.contains(id));

    rsx! {
        div {
            id: THREAD_ID,
            class: "thread",
            class: if picking { "picking" },
            onscroll: move |event| {
                let data = event.data();
                let left = data.scroll_height() as f64 - data.scroll_top() - data.client_height() as f64;
                let reading_along = left <= FOLLOW_PX;
                if *follow.peek() != reading_along {
                    follow.set(reading_along);
                }
            },
            div { class: "thread-column", role: if picking { "group" }, "aria-label": if picking { "Pick messages" },
                for (index, turn) in turns.iter().enumerate() {
                    {
                        let id = turn.id.clone();
                        let is_last = index + 1 == turn_count;
                        let covered = memory.as_ref().map_or(0, |m| m.covered_turns);
                        let checked = is_picked(&id);
                        let author = author_of(turn);
                        let is_editing = editing().as_ref() == Some(&id) && !picking;
                        let start: String = turn.user.chars().take(80).collect();
                        rsx! {
                            section {
                                key: "{turn.id}",
                                class: "turn",
                                class: if index < covered { "remembered" },
                                class: if checked { "picked" },
                                role: if picking { "checkbox" },
                                "aria-checked": if picking { "{checked}" },
                                "aria-label": if picking { "{start}" },
                                tabindex: if picking { "0" },
                                onclick: { let id = id.clone(); move |event| if picking { pick.call((id.clone(), event.modifiers().shift())) } },
                                onkeydown: { let id = id.clone(); move |event| {
                                    if picking && (event.key() == Key::Enter || event.key() == Key::Character(" ".into())) {
                                        event.prevent_default();
                                        pick.call((id.clone(), event.modifiers().shift()));
                                    }
                                } },
                                if picking { span { class: "tick", "aria-hidden": "true", if checked { Icon { d: icons::CHECK } } } }
                                div { class: "turn-body", "inert": if picking { "true" },
                                    if index > 0 && index == covered {
                                        if let Some(memory) = &memory { MemoryMarker { text: memory.text.clone() } }
                                    }
                                    div { class: "question", class: if author.is_some() { "from-other" },
                                        if let Some(name) = &author { span { class: "question-author", "{name}" } }
                                        if is_editing {
                                            EditMessage {
                                                text: turn.user.clone(),
                                                busy,
                                                on_send: { let id = id.clone(); move |text| { editing.set(None); on_edit.call((id.clone(), text)); } },
                                                on_cancel: move |_| editing.set(None),
                                            }
                                        } else {
                                            h2 { class: "sr-only", {author.clone().unwrap_or_else(|| "You".into())} }
                                            p { class: "bubble", "{turn.user}" }
                                            div { class: "question-actions",
                                                CopyButton { text: turn.user.clone() }
                                                button { r#type: "button", class: "icon-button", disabled: busy, "aria-label": "Edit message", title: "Edit and send again",
                                                    onclick: { let id = id.clone(); move |_| editing.set(Some(id.clone())) }, Icon { d: icons::EDIT } }
                                                button { r#type: "button", class: "icon-button", disabled: busy, "aria-label": "Delete message and answer", title: "Delete this message and its answer",
                                                    onclick: { let id = id.clone(); move |_| on_delete_turn.call(id.clone()) }, Icon { d: icons::TRASH } }
                                            }
                                        }
                                    }
                                    div { class: "answer",
                                        div { class: "answer-body",
                                            h2 { class: "sr-only", "Kiri" }
                                            if let Some(result) = turn.result.clone() {
                                                if let Some(tools) = result.tools.clone().filter(|t| !t.is_empty()) { ToolCalls { calls: tools } }
                                                if let Some(reasoning) = result.reasoning.clone().filter(|r| !r.is_empty()) { ThinkingBlock { text: reasoning } }
                                                Markdown { text: result.content.clone() }
                                                AnswerFoot { turn: turn.clone(), result, is_last, busy, on_feedback, on_regenerate, on_inspect }
                                            } else if busy && is_last {
                                                LiveAnswer { chat, follow }
                                            } else {
                                                p { class: "waiting",
                                                    "No answer was saved for this message. "
                                                    if is_last {
                                                        button { r#type: "button", class: "text-action", disabled: busy, onclick: { let id = id.clone(); move |_| on_regenerate.call(id.clone()) }, "Try again" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if !follow() {
            button { r#type: "button", class: "icon-button to-latest", "aria-label": "Go to the latest message", title: "Go to the latest message",
                onclick: move |_| { follow.set(true); scroll_to_bottom(THREAD_ID); },
                Icon { d: icons::CHEVRON }
            }
        }
    }
}

/// The page before the first message of a conversation.
#[component]
pub fn EmptyChat(
    ready: bool,
    can_set_up: bool,
    is_admin: bool,
    on_open_models: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "greeting",
            if ready {
                img { src: "/kiri-avatar.webp", alt: "", width: "56", height: "56" }
                h2 { "What are you working on?" }
            } else if can_set_up {
                h2 { "Set up a model to start chatting" }
                p { "Any model server you run will do, such as Ollama, LM Studio or vLLM." }
                button { r#type: "button", class: "button primary", onclick: move |_| on_open_models.call(()), "Set up models" }
            } else {
                h2 { "No model is set up yet" }
                p {
                    if is_admin { "Open Veilgate on a computer to set one up. You can chat here after that." }
                    else { "Ask an administrator to set one up. You can chat here after that." }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_keep_the_whole_text() {
        for text in [
            "one\n\ntwo\n\nthree",
            "before\n\n```rust\nlet a = 1;\n\nlet b = 2;\n```\n\nafter",
            "```\nnever closed\n\nstill code",
        ] {
            assert_eq!(markdown_blocks(text).join("\n\n"), text);
        }
    }

    #[test]
    fn a_fence_stays_in_one_block() {
        let blocks = markdown_blocks("before\n\n```rust\nlet a = 1;\n\nlet b = 2;\n```\n\nafter");
        assert!(blocks
            .iter()
            .any(|b| b.contains("let a = 1;") && b.contains("let b = 2;")));
    }
}
