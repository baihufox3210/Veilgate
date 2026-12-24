use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::api;
use crate::widgets::{ErrorBox, Probe, Status};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Rule {
    #[serde(default)]
    name: String,
    #[serde(default = "keyword")]
    kind: String,
    #[serde(default)]
    pattern: String,
    #[serde(default)]
    case_sensitive: bool,
    #[serde(default)]
    keep_local: bool,
}

fn keyword() -> String {
    "keyword".into()
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            name: String::new(),
            kind: keyword(),
            pattern: String::new(),
            case_sensitive: false,
            keep_local: false,
        }
    }
}

#[derive(Deserialize)]
struct Privacy {
    #[serde(default)]
    rules: Vec<Rule>,
}

#[derive(Clone, PartialEq, Deserialize)]
struct Preview {
    redacted: String,
    #[serde(default)]
    matches: Vec<serde_json::Value>,
    #[serde(default)]
    keeps_local: Vec<String>,
}

#[component]
pub fn PrivacyPage() -> Element {
    let mut rules = use_signal(Vec::<Rule>::new);
    let mut loaded = use_signal(|| false);
    let mut error = use_signal(String::new);
    let mut saving = use_signal(|| false);
    let mut save_state = use_signal(|| None::<Status>);
    let mut sample = use_signal(String::new);
    let mut preview = use_signal(|| None::<Preview>);
    let mut preview_error = use_signal(String::new);

    use_hook(move || {
        spawn(async move {
            match api::load::<Privacy>("/v1/veilgate/privacy").await {
                Ok(p) => {
                    rules.set(p.rules);
                    loaded.set(true);
                }
                Err(e) => error.set(e),
            }
        });
    });

    if !error().is_empty() {
        return rsx! { div { class: "settings-section first", ErrorBox { message: error() } } };
    }
    if !loaded() {
        return rsx! { div { class: "settings-section first", p { "Loading…" } } };
    }
    let settings = move || json!({"rules": rules().into_iter().map(|r| Rule { name: r.name.trim().to_string(), ..r }).collect::<Vec<_>>()});

    let save = move |_| {
        saving.set(true);
        save_state.set(None);
        spawn(async move {
            match api::call_json::<Privacy>("PUT", "/v1/veilgate/privacy", Some(settings())).await {
                Ok(p) => {
                    rules.set(p.rules);
                    save_state.set(Status::ok("Saved"));
                }
                Err(e) => save_state.set(Status::err(e)),
            }
            saving.set(false);
        });
    };
    let try_it = move |_| {
        preview_error.set(String::new());
        preview.set(None);
        spawn(async move {
            match api::call_json::<Preview>(
                "POST",
                "/v1/veilgate/privacy/test",
                Some(json!({"text": sample(), "settings": settings()})),
            )
            .await
            {
                Ok(p) => preview.set(Some(p)),
                Err(e) => preview_error.set(e),
            }
        });
    };

    rsx! {
        div { class: "settings-section first",
            h3 { "Custom terms" }
            p { "Your own words to mask, such as project or client names." }
            div { class: "rule-list",
                for (index, rule) in rules().into_iter().enumerate() {
                    div { key: "{index}", class: "rule-card",
                        div { class: "rule-head",
                            input { value: "{rule.name}", placeholder: "Name, e.g. Project", "aria-label": "Rule name", maxlength: "40", oninput: move |e| rules.write()[index].name = e.value() }
                            select { value: "{rule.kind}", "aria-label": "Rule type", onchange: move |e| rules.write()[index].kind = e.value(),
                                option { value: "keyword", selected: rule.kind == "keyword", "Keywords" }
                                option { value: "regex", selected: rule.kind == "regex", "Regular expression" }
                            }
                            button { r#type: "button", class: "text-action", onclick: move |_| { rules.write().remove(index); }, "Remove" }
                        }
                        if rule.kind == "keyword" {
                            textarea { value: "{rule.pattern}", rows: "{rule.pattern.split('\\n').count().clamp(2, 6)}", placeholder: "One term per line, e.g.\nFalcon\nBlue Sky", "aria-label": "Keywords", spellcheck: "false", oninput: move |e| rules.write()[index].pattern = e.value() }
                        } else {
                            input { class: "mono", value: "{rule.pattern}", placeholder: "e.g. OPS-\\d{{4}}", "aria-label": "Regular expression", spellcheck: "false", oninput: move |e| rules.write()[index].pattern = e.value() }
                        }
                        div { class: "rule-options",
                            label { input { r#type: "checkbox", checked: rule.case_sensitive, onchange: move |e| rules.write()[index].case_sensitive = e.checked() } " Match case" }
                            label { input { r#type: "checkbox", checked: rule.keep_local, onchange: move |e| rules.write()[index].keep_local = e.checked() } " Never send to the cloud" }
                        }
                    }
                }
            }
            button { r#type: "button", class: "button add-rule", onclick: move |_| rules.write().push(Rule::default()), "+ Add a term" }
        }
        div { class: "settings-section",
            h3 { "Try it" }
            textarea { class: "try-text", value: "{sample}", rows: "3", placeholder: "e.g. Email the Falcon plan to alex@example.com", maxlength: "5000", oninput: move |e| sample.set(e.value()) }
            div { class: "probe-row",
                button { r#type: "button", class: "button", onclick: try_it, disabled: sample().trim().is_empty(), "Preview" }
                if !preview_error().is_empty() { span { class: "probe error", "{preview_error}" } }
            }
            if let Some(p) = preview() {
                div { class: "preview-box",
                    code { "{p.redacted}" }
                    small { {format!("{}{}", if p.matches.is_empty() { "Nothing would be replaced".to_string() } else { format!("{} item(s) replaced", p.matches.len()) }, if p.keeps_local.is_empty() { "" } else { " · this request would stay on the local model" })} }
                }
            }
        }
        div { class: "models-save",
            Probe { status: save_state() }
            button { r#type: "button", class: "button primary", onclick: save, disabled: saving(), if saving() { "Saving…" } else { "Save privacy rules" } }
        }
    }
}
