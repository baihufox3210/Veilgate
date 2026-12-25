//! One conversation's state and the request that is running in it.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use dioxus::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, ReadableStreamDefaultReader};

use crate::api::{self, User};
use crate::choice::Choice;
use crate::memory::{request_messages, size, turn_messages, turns_to_remember, FOLD_CHUNK};
use crate::request_log::{
    apply_event, fail_entry, finish_entry, new_entry, text_of, LogEntry, MAX_LOG_ENTRIES,
};
use crate::selection::Selection;
use crate::store::Store;
use crate::types::{
    ChatResult, Conversation, ConversationMemory, ConversationTurn, FailedModel, Phase, PiiState,
    Preview, PrivacyView, Provider, RouteInfo, Routing, ToolCall,
};
use crate::util::{local_get, now_ms, random_hex, sleep};

pub const CHOICE_KEY: &str = "veilgate-provider-selection";
pub const THINKING_KEY: &str = "veilgate-thinking";
pub const AGENT_KEY: &str = "veilgate-agent";
const STREAM_FRAME_MS: u32 = 50;
const REQUEST_IDLE_MS: f64 = 120_000.0;
const REQUEST_WATCHDOG_MS: u32 = 1_000;
const TITLE_CHARS: usize = 36;

/// The answer being written. Only the live answer reads these, so the rest of
/// the page is not drawn again for every piece of text.
#[derive(Clone, Copy, PartialEq)]
pub struct Live {
    pub text: Signal<String>,
    pub thinking: Signal<String>,
    pub tools: Signal<Vec<ToolCall>>,
}

impl Live {
    fn clear(mut self) {
        self.text.set(String::new());
        self.thinking.set(String::new());
        self.tools.set(Vec::new());
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Chat {
    pub active_id: Signal<Option<String>>,
    pub prompt: Signal<String>,
    pub phase: Signal<Phase>,
    pub route: Signal<RouteInfo>,
    pub live: Live,
    /// What each answer of this session was sent as, by exchange.
    pub previews: Signal<HashMap<String, Preview>>,
    /// The exchange the route panel shows; the latest one when empty.
    pub inspected: Signal<Option<String>>,
    /// The exchanges picked for deletion, while picking.
    pub picked: Signal<Option<Selection>>,
    pub error: Signal<String>,
    pub choice: Signal<Choice>,
    pub thinking: Signal<String>,
    pub agent: Signal<String>,
    pub agents: Signal<Vec<(String, String)>>,
    pub request_log: Signal<Vec<LogEntry>>,
    pub draft_prompt: Signal<String>,
    pub memory_busy: Signal<bool>,
    pub stats_version: Signal<u32>,
}

pub fn use_chat() -> Chat {
    Chat {
        active_id: use_signal(|| None),
        prompt: use_signal(String::new),
        phase: use_signal(|| Phase::Idle),
        route: use_signal(RouteInfo::default),
        live: Live {
            text: use_signal(String::new),
            thinking: use_signal(String::new),
            tools: use_signal(Vec::new),
        },
        previews: use_signal(HashMap::new),
        inspected: use_signal(|| None),
        picked: use_signal(|| None),
        error: use_signal(String::new),
        choice: use_signal(|| Choice::read(&local_get(CHOICE_KEY).unwrap_or_default())),
        thinking: use_signal(|| {
            local_get(THINKING_KEY)
                .filter(|v| matches!(v.as_str(), "off" | "low" | "medium" | "high"))
                .unwrap_or_else(|| "default".into())
        }),
        agent: use_signal(|| local_get(AGENT_KEY).unwrap_or_default()),
        agents: use_signal(Vec::new),
        request_log: use_signal(Vec::new),
        draft_prompt: use_signal(String::new),
        memory_busy: use_signal(|| false),
        stats_version: use_signal(|| 0),
    }
}

pub type AbortSlot = Rc<RefCell<Option<AbortController>>>;

fn provider_from(value: &Value, key: &str) -> Provider {
    Provider::from_name(value.get(key).and_then(Value::as_str).unwrap_or(""))
}

impl Chat {
    pub fn open(mut self, conversation: Option<&Conversation>) {
        self.active_id.set(conversation.map(|c| c.id.clone()));
        self.prompt.set(String::new());
        self.error.set(String::new());
        self.inspected.set(None);
        self.picked.set(None);
        self.show_latest(conversation);
    }

    pub fn show_latest(mut self, conversation: Option<&Conversation>) {
        let latest = conversation.and_then(Conversation::latest_result);
        self.phase.set(if latest.is_some() {
            Phase::Complete
        } else {
            Phase::Idle
        });
        self.route
            .set(latest.map(RouteInfo::from_result).unwrap_or_default());
    }

    fn log_update(mut self, id: &str, change: impl FnOnce(LogEntry) -> LogEntry) {
        let mut log = self.request_log.write();
        if let Some(slot) = log.iter_mut().find(|e| e.id == id) {
            *slot = change(slot.clone());
        }
    }
}

fn title_of(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(TITLE_CHARS).collect()
}

fn save_conversation(store: &Store, next: Conversation) {
    let mut list = store.conversations;
    let mut items = list.write();
    items.retain(|c| c.id != next.id);
    items.insert(
        0,
        Conversation {
            updated_at: now_ms(),
            ..next
        },
    );
}

fn update_turn(store: &Store, conversation_id: &str, turn_id: &str, result: Option<ChatResult>) {
    let mut list = store.conversations;
    let mut items = list.write();
    if let Some(conversation) = items.iter_mut().find(|c| c.id == conversation_id) {
        conversation.updated_at = now_ms();
        if let (Some(result), Some(turn)) = (
            result,
            conversation.turns.iter_mut().find(|t| t.id == turn_id),
        ) {
            turn.result = Some(result);
        }
    }
}

struct StreamState {
    streamed: String,
    thought: String,
    tools: Vec<ToolCall>,
    model: String,
    provider: Provider,
    timer_pending: bool,
    finished: bool,
    last_progress: f64,
    timed_out: bool,
    result: Option<ChatResult>,
    error: String,
}

fn handle_event(ui: Chat, state: &Rc<RefCell<StreamState>>, event: &Value) {
    let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
    let mut ui = ui;
    let mut s = state.borrow_mut();
    match kind {
        "analysis_started" => ui.phase.set(Phase::Analyzing),
        "analysis_completed" => {
            ui.phase.set(Phase::Analyzed);
            let source = event
                .get("source")
                .and_then(Value::as_str)
                .filter(|s| matches!(*s, "llm" | "rules" | "cache"))
                .map(String::from);
            let mut route = ui.route.write();
            route.analysis_source = source;
            route.pii = Some(PiiState {
                found: event
                    .get("contains_personal_data")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                types: event
                    .get("personal_data_types")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().map(text_of).collect())
                    .unwrap_or_default(),
                redacted: 0,
            });
        }
        "routed" => {
            s.provider = provider_from(event, "provider");
            ui.phase.set(Phase::Routing);
            let redacted = event
                .get("redacted_values")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32;
            let mut route = ui.route.write();
            route.provider = Some(s.provider);
            route.model = event.get("model").map(text_of).unwrap_or_default();
            route.reason = event.get("reason").map(text_of).unwrap_or_default();
            if let Some(p) = route.pii.as_mut() {
                p.redacted = redacted;
            }
        }
        "guard" if event.get("kind").and_then(Value::as_str) == Some("injection") => {
            ui.route.write().injection_signals = event
                .get("signals")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(text_of).collect())
                .unwrap_or_default();
        }
        "fallback" => {
            s.provider = provider_from(event, "to");
            let mut route = ui.route.write();
            route.failed.push(FailedModel {
                provider: event.get("from").map(text_of).unwrap_or_default(),
                model: event.get("from_model").map(text_of).unwrap_or_default(),
            });
            route.provider = Some(s.provider);
            route.model = event.get("to_model").map(text_of).unwrap_or_default();
        }
        "generation_started" => {
            s.provider = provider_from(event, "provider");
            s.model = event.get("model").map(text_of).unwrap_or_default();
            ui.phase.set(Phase::Generating);
            let mut route = ui.route.write();
            route.provider = Some(s.provider);
            route.model = s.model.clone();
        }
        "reset" => {
            s.streamed.clear();
            s.thought.clear();
            ui.live.text.set(String::new());
            ui.live.thinking.set(String::new());
        }
        "tool_call" => {
            s.tools.push(ToolCall {
                id: event.get("id").map(text_of).unwrap_or_default(),
                name: event.get("name").map(text_of).unwrap_or_default(),
                arguments: event.get("arguments").map(text_of).unwrap_or_default(),
                ..Default::default()
            });
            ui.live.tools.set(s.tools.clone());
        }
        "tool_result" => {
            let id = event.get("id").map(text_of).unwrap_or_default();
            if let Some(call) = s.tools.iter_mut().find(|c| c.id == id) {
                call.ok = Some(event.get("ok").and_then(Value::as_bool).unwrap_or(false));
                call.content = Some(event.get("content").map(text_of).unwrap_or_default());
                ui.live.tools.set(s.tools.clone());
            }
        }
        "delta" | "thinking_delta" => {
            let content = event.get("content").and_then(Value::as_str).unwrap_or("");
            if kind == "delta" {
                s.streamed.push_str(content);
            } else {
                s.thought.push_str(content);
            }
            if !s.timer_pending {
                s.timer_pending = true;
                let state = state.clone();
                spawn(async move {
                    sleep(STREAM_FRAME_MS).await;
                    let (text, thought) = {
                        let mut s = state.borrow_mut();
                        s.timer_pending = false;
                        if s.finished {
                            return;
                        }
                        (s.streamed.clone(), s.thought.clone())
                    };
                    if *ui.live.text.peek() != text {
                        ui.live.text.set(text);
                    }
                    if *ui.live.thinking.peek() != thought {
                        ui.live.thinking.set(thought);
                    }
                });
            }
        }
        "result" => {
            s.result = event
                .get("data")
                .and_then(|d| serde_json::from_value(d.clone()).ok())
        }
        "error" => {
            s.error = event
                .get("detail")
                .and_then(Value::as_str)
                .unwrap_or("The model request failed.")
                .to_string()
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_stream(
    ui: Chat,
    store: &Store,
    controller: &AbortController,
    state: &Rc<RefCell<StreamState>>,
    mut conversation: Conversation,
    kept: &[ConversationTurn],
    turn: &ConversationTurn,
    log_id: &str,
    config: &Value,
) -> Result<ChatResult, String> {
    let signal = controller.signal();
    let with_turn = |c: &Conversation| Conversation {
        turns: kept.iter().cloned().chain([turn.clone()]).collect(),
        ..c.clone()
    };

    if let Some((from, to)) = turns_to_remember(&conversation, turn) {
        let mut busy = ui.memory_busy;
        busy.set(true);
        let mut start = from;
        while start < to {
            let mut end = start + 1;
            let mut chars = size(&conversation.turns[start]);
            while end < to && chars + size(&conversation.turns[end]) <= FOLD_CHUNK {
                chars += size(&conversation.turns[end]);
                end += 1;
            }
            let body = json!({"previous": conversation.memory.as_ref().map(|m| m.text.clone()).unwrap_or_default(), "messages": turn_messages(&conversation.turns[start..end])});
            let response = api::fetch_raw(
                "POST",
                "/v1/veilgate/memory",
                Some(body.to_string()),
                api::token(),
                Some(&signal),
            )
            .await?;
            let reply = api::reply_of(&response).await;
            state.borrow_mut().last_progress = now_ms();
            if !reply.ok() {
                return Err(format!(
                    "Could not update the conversation memory: {}",
                    reply.error()
                ));
            }
            let memory: Value = reply.json()?;
            conversation.memory = Some(ConversationMemory {
                text: memory.get("memory").map(text_of).unwrap_or_default(),
                covered_turns: end,
                updated_at: now_ms(),
            });
            save_conversation(store, with_turn(&conversation));
            start = end;
        }
        busy.set(false);
    }

    let mut turns = kept.to_vec();
    turns.push(turn.clone());
    let choice = (ui.choice)();
    let mut body = json!({
        "messages": request_messages(&conversation, &turns),
        "provider_selection": choice.selection(),
        "model": choice.model(),
        "temperature": 0.2,
        "include_upstream_preview": true,
        "conversation_prompt": conversation.prompt.clone().unwrap_or_default(),
    });
    let thinking = (ui.thinking)();
    if thinking != "default" {
        body["thinking"] = json!(thinking);
    }
    let agent = (ui.agent)();
    if !agent.is_empty() && (ui.agents)().iter().any(|(id, _)| *id == agent) {
        body["agent"] = json!(agent);
    }
    // An edited message asks something else, so only a repeated one says that
    // the answer was not good enough.
    if let Some(id) = config.get("replaces").filter(|id| id.is_string()) {
        body["replaces"] = id.clone();
    }
    let tools = config.get("tools").cloned().unwrap_or(Value::Null);
    if tools.as_array().is_some_and(|t| !t.is_empty()) {
        body["tools"] = tools;
    }

    let response = api::fetch_raw(
        "POST",
        "/v1/veilgate/chat/stream",
        Some(body.to_string()),
        api::token(),
        Some(&signal),
    )
    .await?;
    if !response.ok() {
        let reply = api::reply_of(&response).await;
        return Err(if reply.status == 401 {
            "Your session has ended. Sign in again.".to_string()
        } else {
            reply.error()
        });
    }
    let stream = response
        .body()
        .ok_or("The server did not return a progress stream.")?;
    let reader: ReadableStreamDefaultReader = stream.get_reader().unchecked_into();
    let mut buffer: Vec<u8> = Vec::new();
    let dispatch = |line: &[u8]| {
        let Ok(event) = serde_json::from_slice::<Value>(line) else {
            return false;
        };
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        if matches!(
            kind,
            "analysis_started"
                | "analysis_completed"
                | "guard"
                | "routed"
                | "tool_call"
                | "tool_result"
                | "fallback"
                | "generation_started"
        ) {
            ui.log_update(log_id, |entry| apply_event(entry, &event));
        }
        handle_event(ui, state, &event);
        matches!(kind, "result" | "error")
    };
    let mut last_yield = now_ms();
    'stream: loop {
        let chunk = JsFuture::from(reader.read())
            .await
            .map_err(|_| "Cannot reach the gateway.".to_string())?;
        let done = js_sys::Reflect::get(&chunk, &"done".into())
            .ok()
            .and_then(|d| d.as_bool())
            .unwrap_or(true);
        if let Ok(value) = js_sys::Reflect::get(&chunk, &"value".into()) {
            if !value.is_undefined() {
                state.borrow_mut().last_progress = now_ms();
                buffer.extend(js_sys::Uint8Array::new(&value).to_vec());
            }
        }
        let mut consumed = 0;
        for line in buffer.split_inclusive(|byte| *byte == b'\n') {
            if !done && line.last() != Some(&b'\n') {
                break;
            }
            if dispatch(line) {
                // The gateway has sent a terminal event. A proxy may keep the
                // connection open, so completion cannot depend on EOF.
                let _ = reader.cancel();
                break 'stream;
            }
            consumed += line.len();
            if now_ms() - last_yield >= 8.0 {
                sleep(0).await;
                last_yield = now_ms();
            }
        }
        buffer.drain(..consumed);
        if done {
            break;
        }
        if now_ms() - last_yield >= 8.0 {
            sleep(0).await;
            last_yield = now_ms();
        }
    }
    let (error, result) = {
        let mut s = state.borrow_mut();
        (std::mem::take(&mut s.error), s.result.take())
    };
    if !error.is_empty() {
        return Err(error);
    }
    result.ok_or_else(|| "The gateway closed the connection without a model response.".to_string())
}

pub async fn send_turn(
    mut ui: Chat,
    store: Store,
    abort: AbortSlot,
    user: Option<User>,
    tools: Vec<String>,
    text: String,
    replace_from: Option<usize>,
) {
    let user_text = text.trim().to_string();
    if user_text.is_empty() || (ui.phase)().busy() {
        return;
    }
    let controller = match AbortController::new() {
        Ok(controller) => controller,
        Err(_) => {
            ui.error
                .set("This browser could not start the request.".into());
            ui.phase.set(Phase::Failed);
            return;
        }
    };
    *abort.borrow_mut() = Some(controller.clone());
    let active = (ui.active_id)();
    let existing = store
        .conversations
        .peek()
        .iter()
        .find(|c| Some(&c.id) == active.as_ref())
        .cloned();
    let conversation_id = existing
        .as_ref()
        .map_or_else(|| random_hex(16), |c| c.id.clone());
    let turn_id = random_hex(16);
    let draft = (ui.draft_prompt)();
    let base = existing.clone().unwrap_or_else(|| Conversation {
        id: conversation_id.clone(),
        title: title_of(&user_text),
        updated_at: now_ms(),
        prompt: (!draft.is_empty()).then(|| draft.clone()),
        ..Default::default()
    });
    if existing.is_none() {
        ui.draft_prompt.set(String::new());
    }
    let kept: Vec<ConversationTurn> = match replace_from {
        None => base.turns.clone(),
        Some(i) => base.turns[..i.min(base.turns.len())].to_vec(),
    };
    let replaces = replace_from
        .and_then(|i| base.turns.get(i))
        .filter(|turn| turn.user == user_text)
        .and_then(|turn| turn.result.as_ref()?.id.clone());
    let memory = base
        .memory
        .clone()
        .filter(|m| m.covered_turns <= kept.len());
    let conversation = Conversation {
        turns: kept.clone(),
        memory,
        ..base.clone()
    };
    let turn = ConversationTurn {
        id: turn_id.clone(),
        user: user_text.clone(),
        author: base
            .shared
            .as_ref()
            .and(user.as_ref())
            .map(|u| u.username.clone()),
        ..Default::default()
    };

    save_conversation(
        &store,
        Conversation {
            turns: kept.iter().cloned().chain([turn.clone()]).collect(),
            ..conversation.clone()
        },
    );
    ui.active_id.set(Some(conversation_id.clone()));
    if replace_from.is_none() {
        ui.prompt.set(String::new());
    }
    ui.live.clear();
    ui.phase.set(Phase::Sending);
    ui.route.set(RouteInfo::default());
    ui.inspected.set(None);
    ui.picked.set(None);
    ui.error.set(String::new());

    let log_id = random_hex(16);
    {
        let mut log = ui.request_log.write();
        log.insert(
            0,
            new_entry(log_id.clone(), &user_text, &ui.choice.peek().write()),
        );
        log.truncate(MAX_LOG_ENTRIES);
    }
    let state = Rc::new(RefCell::new(StreamState {
        streamed: String::new(),
        thought: String::new(),
        tools: Vec::new(),
        model: String::new(),
        provider: Provider::Local,
        timer_pending: false,
        finished: false,
        last_progress: now_ms(),
        timed_out: false,
        result: None,
        error: String::new(),
    }));

    let watchdog_state = state.clone();
    let watchdog_controller = controller.clone();
    let watchdog = spawn(async move {
        loop {
            sleep(REQUEST_WATCHDOG_MS).await;
            let mut state = watchdog_state.borrow_mut();
            if now_ms() - state.last_progress >= REQUEST_IDLE_MS {
                state.timed_out = true;
                drop(state);
                watchdog_controller.abort();
                break;
            }
        }
    });

    let config = json!({"tools": tools, "replaces": replaces});
    let outcome = run_stream(
        ui,
        &store,
        &controller,
        &state,
        conversation,
        &kept,
        &turn,
        &log_id,
        &config,
    )
    .await;
    watchdog.cancel();
    let timed_out = {
        let mut state = state.borrow_mut();
        state.finished = true;
        state.timed_out
    };
    let outcome = if timed_out {
        Err("The gateway stopped responding. Please try again.".into())
    } else {
        outcome
    };
    let aborted = controller.signal().aborted() && !timed_out;
    *abort.borrow_mut() = None;
    ui.memory_busy.set(false);
    ui.live.clear();
    ui.stats_version.set((ui.stats_version)() + 1);

    match outcome {
        Ok(result) => {
            ui.log_update(&log_id, |entry| finish_entry(entry, &result));
            let tools = std::mem::take(&mut state.borrow_mut().tools);
            let mut saved = result.clone();
            saved.routing.redactions = None;
            saved.upstream_preview = None;
            saved.upstream_preview_omitted = None;
            if !tools.is_empty() {
                saved.tools = Some(tools);
            }
            update_turn(&store, &conversation_id, &turn_id, Some(saved));
            let view = result
                .upstream_preview
                .clone()
                .map(|upstream_text| PrivacyView {
                    upstream_text,
                    provider: result
                        .routing
                        .provider_name
                        .clone()
                        .unwrap_or_else(|| result.provider.clone()),
                    prompt: user_text.clone(),
                    reply: result.content.clone(),
                    masked: result.routing.redactions.clone().unwrap_or_default(),
                });
            let omitted = result.upstream_preview_omitted.clone();
            ui.previews
                .write()
                .insert(turn_id.clone(), Preview { view, omitted });
            ui.route.set(RouteInfo::from_result(&result));
            ui.phase.set(Phase::Complete);
        }
        Err(message) => {
            let message = if aborted {
                "stopped by the user".to_string()
            } else {
                message
            };
            ui.log_update(&log_id, |entry| fail_entry(entry, &message, aborted));
            let (streamed, model, provider) = {
                let s = state.borrow();
                (s.streamed.clone(), s.model.clone(), s.provider)
            };
            if !streamed.is_empty() {
                update_turn(
                    &store,
                    &conversation_id,
                    &turn_id,
                    Some(ChatResult {
                        content: streamed,
                        model,
                        provider: provider.name().into(),
                        stopped: Some(true),
                        routing: Routing::default(),
                        ..Default::default()
                    }),
                );
                if aborted {
                    ui.phase.set(Phase::Complete);
                } else {
                    ui.error
                        .set(format!("{message} The answer above is incomplete."));
                    ui.phase.set(Phase::Failed);
                }
                return;
            }
            {
                let mut list = store.conversations;
                for item in list.write().iter_mut().filter(|c| c.id == conversation_id) {
                    match replace_from {
                        None => item.turns.retain(|t| t.id != turn_id),
                        Some(_) => {
                            item.turns = base.turns.clone();
                            item.memory = base.memory.clone();
                        }
                    }
                }
            }
            // Give the text back if it is nowhere else, but never over a draft.
            let kept_elsewhere = replace_from
                .and_then(|i| base.turns.get(i))
                .is_some_and(|t| t.user == user_text);
            if !kept_elsewhere && ui.prompt.peek().is_empty() {
                ui.prompt.set(user_text);
            }
            if aborted {
                ui.phase.set(Phase::Idle);
            } else {
                ui.error.set(message);
                ui.phase.set(Phase::Failed);
            }
        }
    }
}
