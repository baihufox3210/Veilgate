//! API keys for apps, and the audit log.

use dioxus::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::api;
use crate::rows::{Drawer, Field, Foot, Group, Row, Toggle};
use crate::util::{confirm, copy_text, download, format_with};
use crate::widgets::{usd, ErrorBox, NumberStepper, RedactionSettings};

fn short_date(seconds: f64) -> String {
    format_with(seconds, "medium", None)
}

#[derive(Clone, PartialEq, Deserialize)]
struct ApiKey {
    id: String,
    name: String,
    prefix: String,
    #[serde(default)]
    revoked_at: Option<f64>,
    #[serde(default)]
    last_used_at: Option<f64>,
    #[serde(default)]
    allow_cloud: bool,
    #[serde(default)]
    monthly_budget_usd: Option<f64>,
    #[serde(default)]
    rate_limit_per_minute: Option<u64>,
    #[serde(default)]
    month_cost_usd: f64,
    #[serde(default)]
    month_requests: u64,
    #[serde(default)]
    redact_off: Vec<String>,
}

#[derive(Deserialize)]
struct KeyList {
    data: Vec<ApiKey>,
}

#[derive(Deserialize)]
struct Created {
    name: String,
    key: String,
}

#[derive(Deserialize)]
struct Kinds {
    types: Vec<String>,
}

#[component]
pub fn ApiKeysPage() -> Element {
    let mut keys = use_signal(|| None::<Vec<ApiKey>>);
    let mut keys_error = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut allow_cloud = use_signal(|| true);
    let mut budget = use_signal(String::new);
    let mut rate_limit = use_signal(String::new);
    let mut created = use_signal(|| None::<(String, String)>);
    let mut copied = use_signal(|| false);
    let mut working = use_signal(|| false);
    let mut open_key = use_signal(|| None::<String>);
    let mut redaction_types = use_signal(Vec::<String>::new);

    let load = Callback::new(move |()| {
        spawn(async move {
            match api::load::<KeyList>("/v1/veilgate/keys").await {
                Ok(list) => {
                    keys.set(Some(list.data));
                    keys_error.set(String::new());
                }
                Err(e) => {
                    keys.set(None);
                    keys_error.set(e);
                }
            }
        });
    });
    use_hook(move || {
        load.call(());
        spawn(async move {
            if let Ok(kinds) = api::load::<Kinds>("/v1/veilgate/redaction-types").await {
                redaction_types.set(kinds.types);
            }
        });
    });

    let create = move |e: Event<FormData>| {
        e.prevent_default();
        if name().trim().is_empty() || working() {
            return;
        }
        working.set(true);
        spawn(async move {
            let body = json!({
                "name": name().trim(), "allow_cloud": allow_cloud(),
                "monthly_budget_usd": budget().parse::<f64>().ok(),
                "rate_limit_per_minute": rate_limit().parse::<u64>().ok(),
            });
            match api::call_json::<Created>("POST", "/v1/veilgate/keys", Some(body)).await {
                Ok(c) => {
                    created.set(Some((c.name, c.key)));
                    copied.set(false);
                    name.set(String::new());
                    allow_cloud.set(true);
                    budget.set(String::new());
                    rate_limit.set(String::new());
                    load.call(());
                }
                Err(e) => keys_error.set(e),
            }
            working.set(false);
        });
    };
    let revoke = move |key: ApiKey| {
        if !confirm(&format!(
            "Revoke \"{}\"? Apps using this key will lose access immediately.",
            key.name
        )) {
            return;
        }
        spawn(async move {
            if let Err(e) = api::call(
                "DELETE",
                &format!("/v1/veilgate/keys/{}", api::encode(&key.id)),
                None,
            )
            .await
            {
                keys_error.set(e);
            }
            load.call(());
        });
    };
    let export_audit = move |_| {
        spawn(async move {
            match api::call("GET", "/v1/veilgate/audit?format=csv", None).await {
                Ok(reply) => download("veilgate-audit.csv", &reply.text, "text/csv"),
                Err(e) => keys_error.set(e),
            }
        });
    };

    let list = keys().unwrap_or_default();
    let active = list.iter().filter(|k| k.revoked_at.is_none()).count();
    rsx! {
        ErrorBox { message: keys_error() }
        if let Some((key_name, key)) = created() {
            div { class: "secret", role: "status",
                b { "The key for \"{key_name}\" is shown only once" }
                code { "{key}" }
                button { class: "button", r#type: "button", onclick: move |_| { let key = key.clone(); spawn(async move { copied.set(copy_text(&key).await); }); }, if copied() { "Copied" } else { "Copy" } }
            }
        }
        if keys().is_some() {
            Group { title: "Keys", value: if active > 0 { format!("{active} active") } else { String::new() },
                if list.is_empty() { p { class: "row empty", "No keys yet" } }
                for key in list {
                    {
                        let id = key.id.clone();
                        let revoked = key.revoked_at.is_some();
                        let mut limits = vec![if key.allow_cloud { "cloud allowed".to_string() } else { "local only".to_string() }];
                        limits.extend(key.monthly_budget_usd.map(|b| format!("{} a month", usd(b))));
                        limits.extend(key.rate_limit_per_minute.map(|r| format!("{r} a minute")));
                        if !key.redact_off.is_empty() { limits.push(format!("{} kinds not masked", key.redact_off.len())); }
                        let state = match (key.revoked_at, key.last_used_at) {
                            (Some(at), _) => format!("Revoked {}", short_date(at)),
                            (None, Some(at)) => format!("Last used {}", short_date(at)),
                            (None, None) => "Never used".to_string(),
                        };
                        let toggle_id = id.clone();
                        rsx! {
                            Drawer { key: "{id}", title: key.name.clone(), hint: format!("{}…, {}. {state}.", key.prefix, limits.join(", ")),
                                value: usd(key.month_cost_usd), more: format!("{} req", key.month_requests), dim: revoked,
                                open: !revoked && open_key().as_ref() == Some(&id),
                                on_toggle: move |()| if !revoked { let next = (open_key.peek().as_ref() != Some(&toggle_id)).then(|| toggle_id.clone()); open_key.set(next); },
                                RedactionSettings {
                                    title: "Personal data to mask",
                                    path: format!("/v1/veilgate/keys/{}/redaction", api::encode(&id)),
                                    initial_off: key.redact_off.clone(),
                                    types: redaction_types(),
                                    on_saved: move |off: Vec<String>| {
                                        if let Some(list) = keys.write().as_mut() {
                                            if let Some(item) = list.iter_mut().find(|k| k.id == id) { item.redact_off = off; }
                                        }
                                    },
                                }
                                div { class: "row-actions",
                                    button { r#type: "button", class: "button", onclick: { let key = key.clone(); move |_| revoke(key.clone()) }, "Revoke" }
                                }
                            }
                        }
                    }
                }
            }
            Group { title: "New key",
                form { onsubmit: create,
                    Field { label: "Name",
                        input { value: "{name}", placeholder: "e.g. Marketing team", maxlength: "80", required: true, oninput: move |e| name.set(e.value()) }
                    }
                    Field { label: "Monthly cloud budget",
                        NumberStepper { value: budget(), on_change: move |v| budget.set(v), min: 0.0, decimals: 2, placeholder: "No limit", label: "Monthly cloud budget in USD", unit: "USD" }
                    }
                    Field { label: "Requests a minute",
                        NumberStepper { value: rate_limit(), on_change: move |v| rate_limit.set(v), min: 1.0, decimals: 0, whole: true, placeholder: "No limit", label: "Requests a minute" }
                    }
                    Toggle { label: "Allow cloud models", checked: allow_cloud(), on_change: move |on| allow_cloud.set(on) }
                    Foot {
                        button { class: "button primary", r#type: "submit", disabled: working() || name().trim().is_empty(), "Create key" }
                    }
                }
            }
            Group {
                Row { label: "Audit log", hint: "Requests and account changes",
                    button { r#type: "button", class: "button", onclick: export_audit, "Download CSV" }
                }
            }
        }
    }
}
