use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::api;
use crate::common::Icon;
use crate::icons;
use crate::rows::{AddRow, Foot, Group, TextBox, Toggle};
use crate::widgets::{ErrorBox, Status};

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
    let mut saved = use_signal(|| None::<Vec<Rule>>);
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
                    saved.set(Some(p.rules.clone()));
                    rules.set(p.rules);
                }
                Err(e) => error.set(e),
            }
        });
    });

    if !error().is_empty() {
        return rsx! { ErrorBox { message: error() } };
    }
    let Some(before) = saved() else {
        return rsx! {};
    };
    let settings = move || json!({"rules": rules().into_iter().map(|r| Rule { name: r.name.trim().to_string(), ..r }).collect::<Vec<_>>()});

    let save = move |_| {
        saving.set(true);
        save_state.set(None);
        spawn(async move {
            match api::call_json::<Privacy>("PUT", "/v1/veilgate/privacy", Some(settings())).await {
                Ok(p) => {
                    saved.set(Some(p.rules.clone()));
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

    let list = rules();
    let changed = list != before;
    let mut edit = move |index: usize, change: &dyn Fn(&mut Rule)| {
        change(&mut rules.write()[index]);
        save_state.set(None);
    };
    rsx! {
        Group { title: "Your own terms", value: if list.is_empty() { "Project or client names to mask" } else { "" },
            for (index, rule) in list.into_iter().enumerate() {
                div { key: "{index}", class: "block",
                    div { class: "field-row",
                        input { value: "{rule.name}", placeholder: "Name, e.g. Project", "aria-label": "Rule name", maxlength: "40", oninput: move |e| edit(index, &|r| r.name = e.value()) }
                        select { value: "{rule.kind}", "aria-label": "Rule type", onchange: move |e| edit(index, &|r| r.kind = e.value()),
                            option { value: "keyword", selected: rule.kind == "keyword", "Words" }
                            option { value: "regex", selected: rule.kind == "regex", "Pattern" }
                        }
                        button { r#type: "button", class: "icon-button", "aria-label": "Remove {rule.name}", title: "Remove", onclick: move |_| { rules.write().remove(index); save_state.set(None); }, Icon { d: icons::TRASH } }
                    }
                    if rule.kind == "keyword" {
                        TextBox { value: rule.pattern.clone(), label: "Words", rows: 2, placeholder: "One term per line, e.g.\nFalcon\nBlue Sky", on_input: move |text: String| edit(index, &|r| r.pattern = text.clone()) }
                    } else {
                        input { class: "mono", value: "{rule.pattern}", placeholder: "e.g. OPS-\\d{{4}}", "aria-label": "Regular expression", spellcheck: "false", oninput: move |e| edit(index, &|r| r.pattern = e.value()) }
                    }
                    Toggle { label: "Match case", checked: rule.case_sensitive, on_change: move |on| edit(index, &|r| r.case_sensitive = on) }
                    Toggle { label: "Never send to the cloud", hint: "Messages with this stay on the local model", checked: rule.keep_local, on_change: move |on| edit(index, &|r| r.keep_local = on) }
                }
            }
            AddRow { label: "Add a term", on_add: move |()| { rules.write().push(Rule::default()); save_state.set(None); } }
            if changed || save_state().is_some() {
                Foot { status: save_state(),
                    if changed {
                        button { r#type: "button", class: "button primary", onclick: save, disabled: saving(), if saving() { "Saving…" } else { "Save" } }
                    }
                }
            }
        }
        Group { title: "Try it",
            TextBox { value: sample(), label: "Text to try", rows: 3, max_length: Some(5000), placeholder: "e.g. Email the Falcon plan to alex@example.com", on_input: move |text| sample.set(text) }
            if let Some(p) = preview() {
                div { class: "row field",
                    span { class: "row-text",
                        b { if p.keeps_local.is_empty() { "What the cloud gets" } else { "Stays on the local model" } }
                        small { if p.matches.is_empty() { "Nothing to mask" } else { "{p.matches.len()} masked" } }
                    }
                    code { "{p.redacted}" }
                }
            }
            Foot { status: if preview_error().is_empty() { None } else { Status::err(preview_error()) },
                button { r#type: "button", class: "button", onclick: try_it, disabled: sample().trim().is_empty(), "Preview" }
            }
        }
    }
}
