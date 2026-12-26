use std::collections::HashMap;

use dioxus::prelude::*;
use serde_json::{json, Value};

use crate::api;
use crate::motion::use_glide;
use crate::request_log::text_of;
use crate::rows::{AddRow, Drawer, Field, Foot, Group, Row, Toggle};
use crate::types::Provider;
use crate::util::random_hex;
use crate::widgets::{ErrorBox, NumberStepper, Probe, Status};

const PURPOSES: [(&str, &str); 3] = [
    ("chat", "Chat"),
    ("analysis", "Analysis"),
    ("embedding", "Embedding"),
];
const LEVELS: [(&str, &str); 5] = [
    ("default", "Default"),
    ("off", "Off"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
];

#[derive(Clone, PartialEq)]
struct Draft {
    /// Tells the models apart on this page; the server only knows `id`.
    key: String,
    /// Empty until it is saved for the first time.
    id: String,
    side: Provider,
    enabled: bool,
    purpose: String,
    base_url: String,
    model: String,
    alias: String,
    /// What was typed. The key that is saved is never sent to the browser.
    api_key: Option<String>,
    has_key: bool,
    key_hint: String,
    input_cost: String,
    output_cost: String,
    think_level: String,
}

/// How a model does at one kind of task, from what became of its answers.
#[derive(Clone, PartialEq)]
struct Ability {
    task: String,
    standing: &'static str,
    detail: String,
}

impl Ability {
    fn read(value: &Value) -> Self {
        let task = str_of(value, "task");
        let count = |key: &str| value[key].as_u64().unwrap_or(0);
        let mut detail = vec![match count("answers") {
            1 => "1 answer".to_string(),
            n => format!("{n} answers"),
        }];
        for (key, label) in [
            ("good", "good"),
            ("bad", "bad"),
            ("redone", "redone"),
            ("truncated", "cut off"),
        ] {
            if count(key) > 0 {
                detail.push(format!("{} {label}", count(key)));
            }
        }
        Self {
            task: task[..1.min(task.len())].to_uppercase() + task.get(1..).unwrap_or_default(),
            standing: match value["standing"].as_str() {
                Some("good") => "Good",
                Some("weak") => "Weak",
                _ => "Untested",
            },
            detail: detail.join(", "),
        }
    }

    fn all(response: &Value) -> HashMap<String, Vec<Self>> {
        let models = response["abilities"].as_object().into_iter().flatten();
        models
            .map(|(id, tasks)| {
                let tasks = tasks.as_array().into_iter().flatten();
                (id.clone(), tasks.map(Self::read).collect())
            })
            .collect()
    }
}

#[derive(Clone, PartialEq, Default)]
struct Form {
    loaded: bool,
    source: String,
    /// The order is the one in which the models of a side are tried.
    models: Vec<Draft>,
    analysis_mode: String,
    learn: bool,
    show_thinking: bool,
    open: Vec<String>,
}

fn str_of(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

fn cost_text(value: &Value, key: &str) -> String {
    let cost = value[key].as_f64().filter(|v| *v != 0.0);
    cost.map(|v| v.to_string()).unwrap_or_default()
}

fn same_url(a: &str, b: &str) -> bool {
    let bare = |url: &str| url.trim().trim_end_matches('/').to_string();
    !bare(a).is_empty() && bare(a) == bare(b)
}

impl Draft {
    /// A model on the same server as `like`, whose key it shares.
    fn new(key: String, side: Provider, like: Option<&Draft>) -> Self {
        Self {
            key,
            id: String::new(),
            side,
            enabled: true,
            purpose: "chat".into(),
            base_url: like.map(|d| d.base_url.clone()).unwrap_or_default(),
            model: String::new(),
            alias: String::new(),
            api_key: None,
            has_key: like.is_some_and(|d| d.has_key),
            key_hint: like.map(|d| d.key_hint.clone()).unwrap_or_default(),
            input_cost: String::new(),
            output_cost: String::new(),
            think_level: "default".into(),
        }
    }

    fn read(saved: &Value) -> Self {
        Self {
            key: str_of(saved, "id"),
            id: str_of(saved, "id"),
            side: Provider::from_name(&str_of(saved, "locality")),
            enabled: saved["enabled"].as_bool().unwrap_or(true),
            purpose: str_of(saved, "purpose"),
            base_url: str_of(saved, "base_url"),
            model: str_of(saved, "model"),
            alias: str_of(saved, "alias"),
            api_key: None,
            has_key: saved["has_api_key"].as_bool().unwrap_or(false),
            key_hint: str_of(saved, "api_key_hint"),
            input_cost: cost_text(saved, "input_cost_per_million"),
            output_cost: cost_text(saved, "output_cost_per_million"),
            think_level: str_of(&saved["reasoning"], "level"),
        }
    }

    fn write(&self) -> Value {
        let mut out = json!({
            "id": self.id,
            "locality": self.side.name(),
            "enabled": self.enabled,
            "purpose": self.purpose,
            "base_url": self.base_url.trim(),
            "model": self.model.trim(),
            "alias": self.alias.trim(),
            "reasoning": {"level": self.think_level},
            "input_cost_per_million": self.input_cost.parse::<f64>().unwrap_or(0.0),
            "output_cost_per_million": self.output_cost.parse::<f64>().unwrap_or(0.0),
        });
        if let Some(key) = &self.api_key {
            out["api_key"] = json!(key);
        }
        out
    }

    fn probe(&self) -> Value {
        let mut out = json!({
            "id": self.id,
            "locality": self.side.name(),
            "purpose": self.purpose,
            "base_url": self.base_url,
            "model": self.model.trim(),
        });
        if let Some(key) = self.api_key.as_ref().filter(|k| !k.is_empty()) {
            out["api_key"] = json!(key);
        }
        out
    }

    /// What people see it called.
    fn name(&self) -> &str {
        [self.alias.trim(), self.model.trim()]
            .into_iter()
            .find(|name| !name.is_empty())
            .unwrap_or("New model")
    }

    fn chats(&self) -> bool {
        self.purpose == "chat"
    }
}

impl Form {
    fn read(response: &Value, open: Vec<String>) -> Self {
        let config = &response["config"];
        Self {
            loaded: true,
            source: str_of(response, "source"),
            models: config["models"]
                .as_array()
                .map(|list| list.iter().map(Draft::read).collect())
                .unwrap_or_default(),
            analysis_mode: str_of(config, "analysis_mode"),
            learn: config["learn"].as_bool().unwrap_or(false),
            show_thinking: config["show_thinking"].as_bool().unwrap_or(true),
            open,
        }
    }

    fn write(&self) -> Value {
        json!({
            "models": self.models.iter().map(Draft::write).collect::<Vec<_>>(),
            "analysis_mode": self.analysis_mode,
            "learn": self.learn,
            "show_thinking": self.show_thinking,
        })
    }

    /// Whether anything but which models are open differs.
    fn edited(&self, saved: &Form) -> bool {
        (&self.models, &self.analysis_mode, self.learn)
            != (&saved.models, &saved.analysis_mode, saved.learn)
    }

    /// What is on this page is saved under other keys, in the same order.
    fn open_after_saving(&self, response: &Value) -> Vec<String> {
        let saved = Form::read(response, Vec::new());
        self.models
            .iter()
            .zip(&saved.models)
            .filter(|(before, _)| self.open.contains(&before.key))
            .map(|(_, after)| after.key.clone())
            .collect()
    }

    /// What a model does now, in one word.
    fn role(&self, model: &Draft) -> &'static str {
        let label = PURPOSES.iter().find(|(value, _)| *value == model.purpose);
        let first = self
            .models
            .iter()
            .find(|m| m.enabled && m.purpose == model.purpose && m.side == model.side)
            .is_some_and(|m| m.key == model.key);
        match (model.purpose.as_str(), label) {
            _ if !model.enabled => "Off",
            // Vectors of two models cannot be mixed, so only the first is used.
            ("embedding", _) if !first => "Not used",
            ("chat", _) if first => "Default",
            ("chat", _) => "Backup",
            (_, label) => label.map_or("", |(_, label)| label),
        }
    }

    /// The place of the next model of the same side, up or down.
    fn neighbour(&self, at: usize, up: bool) -> Option<usize> {
        let same_side = |i: &usize| self.models[*i].side == self.models[at].side;
        if up {
            (0..at).rev().find(same_side)
        } else {
            (at + 1..self.models.len()).find(same_side)
        }
    }

    fn toggle(&mut self, key: &str) {
        if self.open.iter().any(|open| open == key) {
            self.open.retain(|open| open != key);
        } else {
            self.open.push(key.into());
        }
    }

    /// A model that comes to a server with a known key gets that key when it
    /// is saved.
    fn change(&mut self, at: usize, mut next: Draft) {
        if !same_url(&next.base_url, &self.models[at].base_url) {
            let known = self
                .models
                .iter()
                .find(|m| m.key != next.key && m.has_key && same_url(&m.base_url, &next.base_url));
            if let Some(known) = known {
                next.has_key = true;
                next.key_hint.clone_from(&known.key_hint);
            } else if next.id.is_empty() {
                next.has_key = false;
            }
        }
        self.models[at] = next;
    }

    fn add(&mut self, key: String, side: Provider) {
        let like = self.models.iter().rev().find(|m| m.side == side);
        let model = Draft::new(key, side, like);
        self.open.push(model.key.clone());
        self.models.push(model);
    }
}

#[derive(Clone, PartialEq, Default)]
struct ProbeState {
    working: bool,
    status: Option<Status>,
}

/// Ask the server of a model for its list, or the model for an answer.
async fn ask(kind: &str, draft: &Draft) -> (Status, Option<Vec<String>>) {
    let path = format!("/v1/veilgate/models/{kind}");
    let failed = |message: String| Status { ok: false, message };
    let done = |message: String| Status { ok: true, message };
    let reply = match api::call_json::<Value>("POST", &path, Some(draft.probe())).await {
        Ok(reply) => reply,
        Err(error) => return (failed(error), None),
    };
    let error = reply["error"].as_str();
    if kind == "list" {
        let names: Vec<String> = reply["models"]
            .as_array()
            .map(|list| list.iter().map(text_of).collect())
            .unwrap_or_default();
        let status = match error {
            Some(error) => failed(format!("Could not list models: {error}")),
            None => done(format!("{} models found", names.len())),
        };
        return (status, Some(names));
    }
    let status = if reply["ok"].as_bool() == Some(true) {
        done(format!("Connected ({} ms)", text_of(&reply["latency_ms"])))
    } else {
        failed(error.unwrap_or("Failed").to_string())
    };
    (status, None)
}

#[component]
fn Segmented(
    label: String,
    options: Vec<(&'static str, &'static str)>,
    value: String,
    on_change: EventHandler<&'static str>,
) -> Element {
    rsx! {
        Row { label: label.clone(),
            div { class: "segmented", role: "radiogroup", "aria-label": "{label}",
                for (option, name) in options {
                    button { r#type: "button", key: "{option}", role: "radio", "aria-checked": "{value == option}", class: if value == option { "selected" },
                        onclick: move |_| on_change.call(option), "{name}" }
                }
            }
        }
    }
}

#[component]
fn ModelFields(
    draft: Draft,
    on_change: EventHandler<Draft>,
    /// The models its server says it has.
    listed: Vec<String>,
    probe: ProbeState,
    on_probe: EventHandler<&'static str>,
    abilities: Vec<Ability>,
    children: Element,
) -> Element {
    let d = draft.clone();
    let is_cloud = d.side == Provider::Cloud;
    let list_id = format!("models-{}", d.key);
    let removed = d.api_key.as_deref() == Some("");
    let key_placeholder = match (removed, d.has_key, is_cloud) {
        (true, ..) => "Key will be removed".to_string(),
        (_, true, _) => format!("Saved ({}). Type to replace", d.key_hint),
        (_, _, true) => "Paste your API key".to_string(),
        _ => "Optional".to_string(),
    };
    let shown_as = if d.model.is_empty() {
        "House model"
    } else {
        &d.model
    };
    let can_list = !probe.working && !d.base_url.is_empty();
    let can_test = can_list && !d.model.is_empty();
    let set = Callback::new(move |change: Box<dyn Fn(&mut Draft)>| {
        let mut next = draft.clone();
        change(&mut next);
        on_change.call(next);
    });
    let text = move |field: fn(&mut Draft) -> &mut String| {
        move |event: Event<FormData>| {
            let value = event.value();
            set.call(Box::new(move |d| field(d).clone_from(&value)));
        }
    };
    let price = move |field: fn(&mut Draft) -> &mut String| {
        move |value: String| set.call(Box::new(move |d| field(d).clone_from(&value)))
    };
    rsx! {
        Toggle { label: "In use", checked: d.enabled, on_change: move |on| set.call(Box::new(move |d| d.enabled = on)) }
        if !is_cloud {
            Segmented { label: "Used for", options: PURPOSES.to_vec(), value: d.purpose.clone(), on_change: move |purpose: &'static str| set.call(Box::new(move |d| d.purpose = purpose.into())) }
        }
        Field { label: "Base URL",
            input { value: "{d.base_url}", oninput: text(|d| &mut d.base_url), placeholder: if is_cloud { "https://api.example.com/v1" } else { "http://localhost:11434/v1" }, spellcheck: "false" }
        }
        Field { label: "API key",
            span { class: "field-row",
                input { r#type: "password", value: "{d.api_key.clone().unwrap_or_default()}", oninput: text(|d| d.api_key.get_or_insert_default()), placeholder: "{key_placeholder}", autocomplete: "off" }
                if d.has_key && !removed {
                    button { r#type: "button", class: "button", onclick: move |_| set.call(Box::new(|d| d.api_key = Some(String::new()))), "Remove" }
                }
            }
        }
        Field { label: "Model",
            span { class: "field-row",
                input { value: "{d.model}", list: "{list_id}", oninput: text(|d| &mut d.model), placeholder: "Name on the server", spellcheck: "false" }
                button { r#type: "button", class: "button", onclick: move |_| on_probe.call("list"), disabled: !can_list, "Load list" }
            }
            datalist { id: "{list_id}", for model in listed.iter() { option { key: "{model}", value: "{model}" } } }
        }
        if d.chats() {
            Field { label: "Shown as",
                input { value: "{d.alias}", oninput: text(|d| &mut d.alias), placeholder: "{shown_as}" }
            }
        }
        if d.purpose != "embedding" {
            Field { label: "Thinking",
                select { value: "{d.think_level}", onchange: text(|d| &mut d.think_level),
                    for (value, label) in LEVELS {
                        option { key: "{value}", value, selected: d.think_level == value, "{label}" }
                    }
                }
            }
        }
        if is_cloud {
            Field { label: "Input price",
                NumberStepper { value: d.input_cost.clone(), on_change: price(|d| &mut d.input_cost), min: 0.0, decimals: 2, placeholder: "From the price list", label: "Input price", unit: "USD / 1M" }
            }
            Field { label: "Output price",
                NumberStepper { value: d.output_cost.clone(), on_change: price(|d| &mut d.output_cost), min: 0.0, decimals: 2, placeholder: "From the price list", label: "Output price", unit: "USD / 1M" }
            }
        }
        if d.chats() {
            for ability in abilities {
                Row { key: "{ability.task}", label: ability.task.clone(), badge: ability.standing,
                    span { "{ability.detail}" }
                }
            }
        }
        div { class: "actions",
            {children}
            button { r#type: "button", class: "button", onclick: move |_| on_probe.call("test"), disabled: !can_test, if probe.working { "Testing…" } else { "Test connection" } }
            Probe { status: probe.status.clone() }
        }
    }
}

#[component]
pub fn ModelsPage(on_saved: EventHandler<()>) -> Element {
    let mut form = use_signal(Form::default);
    let mut saved = use_signal(Form::default);
    let mut load_error = use_signal(String::new);
    let mut listed = use_signal(HashMap::<String, Vec<String>>::new);
    let mut abilities = use_signal(HashMap::<String, Vec<Ability>>::new);
    let mut probes = use_signal(HashMap::<String, ProbeState>::new);
    let mut saving = use_signal(|| false);
    let mut save_state = use_signal(|| None::<Status>);

    use_hook(move || {
        spawn(async move {
            match api::load::<Value>("/v1/veilgate/models").await {
                Ok(response) => {
                    form.set(Form::read(&response, Vec::new()));
                    abilities.set(Ability::all(&response));
                    saved.set(form.peek().clone());
                }
                Err(e) => load_error.set(e),
            }
        });
    });

    let keys: Vec<String> = form.read().models.iter().map(|m| m.key.clone()).collect();
    use_glide(".models>.panel>.drawer", keys);

    let probe = Callback::new(move |(key, kind): (String, &'static str)| {
        let draft = form.peek().models.iter().find(|m| m.key == key).cloned();
        let Some(draft) = draft else { return };
        let working = ProbeState {
            working: true,
            status: None,
        };
        probes.write().insert(key.clone(), working);
        spawn(async move {
            let (status, names) = ask(kind, &draft).await;
            if let Some(names) = names {
                listed.write().insert(key.clone(), names);
            }
            let done = ProbeState {
                working: false,
                status: Some(status),
            };
            probes.write().insert(key, done);
        });
    });
    let save = move |_| {
        let sent = form.peek().clone();
        saving.set(true);
        save_state.set(None);
        spawn(async move {
            match api::call_json::<Value>("PUT", "/v1/veilgate/models", Some(sent.write())).await {
                Ok(response) => {
                    let open = sent.open_after_saving(&response);
                    form.set(Form::read(&response, open));
                    abilities.set(Ability::all(&response));
                    saved.set(form.peek().clone());
                    probes.write().clear();
                    save_state.set(Status::ok("Saved"));
                    on_saved.call(());
                }
                Err(e) => save_state.set(Status::err(e)),
            }
            saving.set(false);
        });
    };
    let undo = move |_| {
        let open = form.peek().open.clone();
        form.set(Form {
            open,
            ..saved.peek().clone()
        });
        save_state.set(None);
    };

    if !load_error().is_empty() {
        return rsx! { ErrorBox { message: load_error() } };
    }
    let current = form();
    if !current.loaded {
        return rsx! {};
    }
    let read_only = current.source == "routing_file";
    let changed = current.edited(&saved());

    let models_of = |side: Provider| {
        let current = current.clone();
        let places: Vec<usize> = (0..current.models.len())
            .filter(|&at| current.models[at].side == side)
            .collect();
        places.into_iter().map(move |at| {
            let draft = current.models[at].clone();
            let key = draft.key.clone();
            let (up, down) = (current.neighbour(at, true), current.neighbour(at, false));
            let mut swap = move |other: Option<usize>| {
                if let Some(other) = other {
                    form.write().models.swap(at, other);
                }
            };
            rsx! {
                Drawer { key: "{key}", title: draft.name(), value: current.role(&draft), dim: !draft.enabled,
                    open: read_only || current.open.contains(&key),
                    on_toggle: { let key = key.clone(); move |()| form.write().toggle(&key) },
                    ModelFields {
                        draft: draft.clone(),
                        on_change: move |next: Draft| form.write().change(at, next),
                        listed: listed().get(&key).cloned().unwrap_or_default(),
                        abilities: abilities().get(&key).cloned().unwrap_or_default(),
                        probe: probes().get(&key).cloned().unwrap_or_default(),
                        on_probe: { let key = key.clone(); move |kind| probe.call((key.clone(), kind)) },
                        button { r#type: "button", class: "button", disabled: up.is_none(), onclick: move |_| swap(up), "Move up" }
                        button { r#type: "button", class: "button", disabled: down.is_none(), onclick: move |_| swap(down), "Move down" }
                        button { r#type: "button", class: "button", onclick: move |_| { form.write().models.remove(at); }, "Remove" }
                    }
                }
            }
        })
    };
    rsx! {
        fieldset { disabled: read_only,
            if read_only { p { class: "note", "Set in the ROUTING_CONFIG file." } }
            for side in [Provider::Local, Provider::Cloud] {
                Group { key: "{side.name()}", title: side.label(), class: "models",
                    {models_of(side)}
                    if !read_only { AddRow { label: "Add a model", on_add: move |()| form.write().add(random_hex(8), side) } }
                }
            }
            Group { title: "Routing",
                Toggle { label: "Learn from answers", checked: current.learn, on_change: move |on| form.write().learn = on }
                Segmented { label: "Analysis", options: vec![("hybrid", "Fast"), ("llm", "Thorough")], value: current.analysis_mode.clone(), on_change: move |mode: &'static str| form.write().analysis_mode = mode.into() }
            }
            if changed || save_state().is_some() {
                div { class: "save-bar",
                    Foot { status: save_state().filter(|s| !(changed && s.ok)),
                        if changed {
                            button { r#type: "button", class: "button", onclick: undo, "Undo" }
                            button { r#type: "button", class: "button primary", onclick: save, disabled: saving(), if saving() { "Saving…" } else { "Save models" } }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> Form {
        let model = |id: &str, side: &str| {
            json!({"id": id, "locality": side, "model": id, "enabled": true, "purpose": "chat",
                   "base_url": format!("http://{side}/v1"), "has_api_key": side == "cloud",
                   "api_key_hint": "…1234", "reasoning": {"level": "default"}})
        };
        Form::read(
            &json!({"source": "database", "config": {"analysis_mode": "hybrid", "models": [
                model("qwen", "local"), model("flash", "cloud"), model("llama", "local"), model("pro", "cloud"),
            ]}}),
            Vec::new(),
        )
    }

    fn roles(form: &Form) -> Vec<&'static str> {
        form.models.iter().map(|m| form.role(m)).collect()
    }

    #[test]
    fn a_model_is_called_what_people_see() {
        let mut draft = Draft::new("a".into(), Provider::Local, None);
        assert_eq!(draft.name(), "New model");
        draft.model = "qwen2.5:7b".into();
        assert_eq!(draft.name(), "qwen2.5:7b");
        draft.alias = "House model".into();
        assert_eq!(draft.name(), "House model");
    }

    #[test]
    fn an_ability_says_what_became_of_the_answers() {
        let abilities = Ability::all(&json!({"abilities": {"qwen": [
            {"task": "explain", "standing": "weak", "answers": 9, "good": 1, "bad": 4, "redone": 0, "truncated": 2},
            {"task": "translate", "standing": "untested", "answers": 1},
        ]}}));
        let shown: Vec<_> = abilities["qwen"]
            .iter()
            .map(|a| (a.task.as_str(), a.standing, a.detail.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Explain", "Weak", "9 answers, 1 good, 4 bad, 2 cut off"),
                ("Translate", "Untested", "1 answer"),
            ]
        );
    }

    #[test]
    fn opening_a_model_is_not_a_change() {
        let saved = form();
        let mut form = saved.clone();
        form.toggle("qwen");
        assert!(!form.edited(&saved));
        form.models[0].enabled = false;
        assert!(form.edited(&saved));
    }

    #[test]
    fn the_first_model_that_is_on_is_the_default_of_its_side() {
        let mut form = form();
        assert_eq!(roles(&form), ["Default", "Default", "Backup", "Backup"]);
        form.models[0].enabled = false;
        form.models[3].enabled = false;
        assert_eq!(roles(&form), ["Off", "Default", "Default", "Off"]);
        form.models[0].enabled = true;
        form.models[0].purpose = "embedding".into();
        assert_eq!(roles(&form)[0], "Embedding");
        assert_eq!(roles(&form)[2], "Default");
        form.models[2].purpose = "embedding".into();
        assert_eq!(roles(&form)[2], "Not used");
    }

    #[test]
    fn a_model_moves_among_those_of_its_side() {
        let form = form();
        assert_eq!(form.neighbour(0, true), None);
        assert_eq!(form.neighbour(0, false), Some(2));
        assert_eq!(form.neighbour(3, true), Some(1));
        assert_eq!(form.neighbour(3, false), None);
    }

    #[test]
    fn a_new_model_starts_on_the_server_of_the_last_one() {
        let mut form = form();
        form.add("a".into(), Provider::Cloud);
        let new = form.models.last().unwrap();
        assert_eq!(new.base_url, "http://cloud/v1");
        assert!(new.has_key && form.open == [new.key.clone()]);
        let sent = &form.write()["models"][4];
        assert_eq!(sent["id"], "");
        assert!(sent.get("api_key").is_none());

        // Another server does not take that key, unless it is known there.
        let mut moved = form.models[4].clone();
        moved.base_url = "http://elsewhere/v1".into();
        form.change(4, moved.clone());
        assert!(!form.models[4].has_key);
        moved.base_url = "http://cloud/v1/".into();
        form.change(4, moved);
        assert!(form.models[4].has_key);

        // It stays open under the id it is given.
        let mut response = json!({"config": {"models": form.write()["models"]}});
        response["config"]["models"][4]["id"] = json!("new-model");
        assert_eq!(form.open_after_saving(&response), ["new-model"]);
    }
}
