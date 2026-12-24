use dioxus::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::api;
use crate::common::Icon;
use crate::icons;
use crate::rows::{AddRow, Drawer, Foot, Group};
use crate::util::download;
use crate::widgets::{ErrorBox, Status};

#[derive(Clone, PartialEq, Deserialize)]
struct Entry {
    id: String,
    provider: String,
    input: f64,
    output: f64,
    status: String,
    #[serde(default)]
    verified: bool,
    #[serde(default)]
    note: Option<String>,
}

impl Entry {
    /// Whose price it is, and the note about it or else that it is not current.
    fn about(&self) -> String {
        let source = if self.verified {
            "official"
        } else {
            "reported"
        };
        let more = match &self.note {
            Some(note) => format!(". {note}"),
            None if self.status == "current" => String::new(),
            None => format!(", {}", self.status),
        };
        format!("{}, {source}{more}", self.provider)
    }
}

#[derive(Clone, PartialEq, Deserialize)]
struct CustomPrice {
    id: String,
    input: f64,
    output: f64,
    #[serde(default)]
    note: Option<String>,
}

#[derive(Clone, PartialEq, Deserialize)]
struct Used {
    model: String,
    #[serde(default)]
    price_source: Option<String>,
    #[serde(default)]
    price_match: Option<String>,
    #[serde(default)]
    requests: u64,
}

#[derive(Clone, PartialEq, Deserialize)]
struct Pricing {
    updated: String,
    note: String,
    unit: String,
    catalog: Vec<Entry>,
    custom: Vec<CustomPrice>,
    used: Vec<Used>,
}

impl Pricing {
    fn price_of(&self, name: &str) -> Option<(f64, f64)> {
        let own = self.custom.iter().map(|c| (&c.id, c.input, c.output));
        let listed = self.catalog.iter().map(|e| (&e.id, e.input, e.output));
        own.chain(listed)
            .find(|(id, _, _)| *id == name)
            .map(|(_, input, output)| (input, output))
    }
}

#[derive(Clone, PartialEq, Deserialize)]
struct Match {
    name: String,
    source: String,
    #[serde(default)]
    matched: Option<String>,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    confidence: f64,
    #[serde(default)]
    input: f64,
    #[serde(default)]
    output: f64,
    #[serde(default)]
    status: Option<String>,
}

#[derive(Clone, PartialEq, Default)]
struct Row {
    id: String,
    input: String,
    output: String,
    note: String,
}

fn money(value: f64) -> String {
    if value >= 1.0 {
        format!("${value:.2}")
    } else {
        format!("${:.*}", if value < 0.1 { 3 } else { 2 }, value)
    }
}

fn source_label(key: &str) -> String {
    match key {
        "configured" => "Price set on the model",
        "custom" => "Your price",
        "custom-fuzzy" => "Your price (similar name)",
        "catalog" => "Built-in list",
        "catalog-fuzzy" => "Built-in list (similar name)",
        "unknown" => "No price",
        "local" => "Local",
        other => other,
    }
    .to_string()
}

fn rows_of(entries: &[CustomPrice]) -> Vec<Row> {
    entries
        .iter()
        .map(|e| Row {
            id: e.id.clone(),
            input: e.input.to_string(),
            output: e.output.to_string(),
            note: e.note.clone().unwrap_or_default(),
        })
        .collect()
}

fn payload(rows: &[Row]) -> Vec<serde_json::Value> {
    rows.iter()
        .filter(|r| !r.id.trim().is_empty())
        .map(|r| json!({"id": r.id.trim(), "input": r.input.parse::<f64>().unwrap_or(0.0), "output": r.output.parse::<f64>().unwrap_or(0.0), "note": r.note.trim()}))
        .collect()
}

#[component]
pub fn PricingPage() -> Element {
    let mut data = use_signal(|| None::<Pricing>);
    let mut custom = use_signal(Vec::<Row>::new);
    let mut error = use_signal(String::new);
    let mut saved = use_signal(|| None::<Status>);
    let mut saving = use_signal(|| false);
    let mut filter = use_signal(String::new);
    let mut vendor = use_signal(String::new);
    let mut check_name = use_signal(String::new);
    let mut matched = use_signal(|| None::<Match>);
    let mut open = use_signal(|| false);

    let load = Callback::new(move |()| {
        spawn(async move {
            match api::load::<Pricing>("/v1/veilgate/pricing").await {
                Ok(body) => {
                    custom.set(rows_of(&body.custom));
                    data.set(Some(body));
                    error.set(String::new());
                }
                Err(e) => error.set(e),
            }
        });
    });
    use_hook(move || load.call(()));

    let check = Callback::new(move |name: String| {
        if name.trim().is_empty() {
            return;
        }
        check_name.set(name.clone());
        spawn(async move {
            matched.set(
                api::load::<Match>(&format!(
                    "/v1/veilgate/pricing/match?name={}",
                    api::encode(name.trim())
                ))
                .await
                .ok(),
            );
        });
    });

    if !error().is_empty() {
        return rsx! { ErrorBox { message: error() } };
    }
    let Some(current) = data() else {
        return rsx! {};
    };

    let mut vendors: Vec<String> = Vec::new();
    for entry in &current.catalog {
        if !vendors.contains(&entry.provider) {
            vendors.push(entry.provider.clone());
        }
    }
    let needle = filter().to_lowercase();
    let shown: Vec<&Entry> = current
        .catalog
        .iter()
        .filter(|e| {
            (vendor().is_empty() || e.provider == vendor())
                && (needle.is_empty() || e.id.to_lowercase().contains(&needle))
        })
        .collect();
    let rows = custom();
    let changed = rows_of(&current.custom)
        != rows
            .iter()
            .filter(|r| !r.id.trim().is_empty())
            .cloned()
            .collect::<Vec<_>>();

    let save = move |_| {
        saving.set(true);
        saved.set(None);
        spawn(async move {
            match api::call(
                "PUT",
                "/v1/veilgate/pricing",
                Some(json!({"custom": payload(&custom())})),
            )
            .await
            {
                Ok(_) => {
                    saved.set(Status::ok("Saved"));
                    load.call(());
                }
                Err(e) => saved.set(Status::err(e)),
            }
            saving.set(false);
        });
    };
    let download_json = {
        let current = current.clone();
        move |_| {
            let merged = json!({"updated": current.updated, "unit": current.unit, "custom": payload(&custom()), "models": current.catalog.iter().map(|e| json!({"id": e.id, "provider": e.provider, "input": e.input, "output": e.output, "status": e.status, "verified": e.verified})).collect::<Vec<_>>()});
            download(
                "veilgate-model-prices.json",
                &serde_json::to_string_pretty(&merged).unwrap_or_default(),
                "application/json",
            );
        }
    };

    rsx! {
        Group { title: "Prices", value: "USD for 1M tokens, input / output",
            for item in current.used.iter() {
                {
                    let known = item.price_source.as_deref().unwrap_or("unknown") != "unknown";
                    let listed = rows.iter().any(|r| r.id == item.model);
                    let price = item.price_match.as_ref().and_then(|name| current.price_of(name));
                    let mut about = vec![source_label(item.price_source.as_deref().unwrap_or("unknown"))];
                    about.extend(item.price_match.as_ref().filter(|m| **m != item.model).map(|m| format!("matched {m}")));
                    about.push(format!("{} req in 30 days", item.requests));
                    rsx! {
                        div { key: "{item.model}-{item.price_source.clone().unwrap_or_default()}", class: "row",
                            span { class: "row-text", b { "{item.model}" } small { {about.join(", ")} } }
                            div { class: "row-end",
                                if let Some((input, output)) = price { span { "{money(input)} / {money(output)}" } }
                                if !known && !listed {
                                    button { r#type: "button", class: "button", onclick: { let model = item.model.clone(); move |_| custom.write().push(Row { id: model.clone(), ..Default::default() }) }, "Add a price" }
                                }
                            }
                        }
                    }
                }
            }
            for (index, row) in rows.iter().enumerate() {
                div { key: "own-{index}", class: "block price-edit",
                    input { value: "{row.id}", placeholder: "Model name", "aria-label": "Model name", maxlength: "120", oninput: move |e| custom.write()[index].id = e.value() }
                    input { value: "{row.input}", inputmode: "decimal", placeholder: "Input", "aria-label": "Input price", oninput: move |e| custom.write()[index].input = e.value() }
                    input { value: "{row.output}", inputmode: "decimal", placeholder: "Output", "aria-label": "Output price", oninput: move |e| custom.write()[index].output = e.value() }
                    input { value: "{row.note}", placeholder: "Note", "aria-label": "Note", maxlength: "200", oninput: move |e| custom.write()[index].note = e.value() }
                    button { r#type: "button", class: "icon-button", "aria-label": "Remove {row.id}", title: "Remove", onclick: move |_| { custom.write().remove(index); }, Icon { d: icons::TRASH } }
                }
            }
            AddRow { label: "Add a price of your own", on_add: move |()| custom.write().push(Row::default()) }
            if changed || saved().is_some() {
                Foot { status: saved().filter(|s| !(changed && s.ok)),
                    if changed {
                        button { r#type: "button", class: "button primary", onclick: save, disabled: saving(), if saving() { "Saving…" } else { "Save prices" } }
                    }
                }
            }
        }
        Group { title: "Look up a price",
            div { class: "block field-row",
                input { value: "{check_name}", placeholder: "Any model name", "aria-label": "Model name to check",
                    oninput: move |e| check_name.set(e.value()), onkeydown: move |e| if e.key() == Key::Enter { check.call(check_name()) } }
                button { r#type: "button", class: "button", onclick: move |_| check.call(check_name()), disabled: check_name().trim().is_empty(), "Check" }
            }
            if let Some(m) = matched() {
                div { class: "row", role: "status",
                    if m.source == "unknown" {
                        span { class: "row-text", b { "{m.name}" } small { "No price found" } }
                    } else {
                        span { class: "row-text",
                            b { {m.matched.clone().unwrap_or_default()} }
                            small { {format!("{}, {} match, {}% sure{}",
                                source_label(&if m.method.as_deref() == Some("fuzzy") { format!("{}-fuzzy", m.source) } else { m.source.clone() }),
                                m.method.clone().unwrap_or_default(), (m.confidence * 100.0).round(),
                                m.status.as_ref().filter(|s| *s != "current").map(|s| format!(", {s}")).unwrap_or_default())} }
                        }
                        div { class: "row-end", span { "{money(m.input)} / {money(m.output)}" } }
                    }
                }
            }
            Drawer { title: "Built-in list", hint: format!("Updated {}", current.updated), more: format!("{} models", current.catalog.len()), open: open(), on_toggle: move |()| open.toggle(),
                div { class: "block field-row",
                    input { value: "{filter}", placeholder: "Search models", "aria-label": "Search models", oninput: move |e| filter.set(e.value()) }
                    select { value: "{vendor}", "aria-label": "Vendor", onchange: move |e| vendor.set(e.value()),
                        option { value: "", "All vendors" }
                        for name in vendors.iter() { option { key: "{name}", value: "{name}", "{name}" } }
                    }
                }
                for entry in shown {
                    div { key: "{entry.id}", class: "row", class: if entry.status != "current" { "dim" },
                        span { class: "row-text",
                            b { "{entry.id}" }
                            small { {entry.about()} }
                        }
                        div { class: "row-end", span { "{money(entry.input)} / {money(entry.output)}" } }
                    }
                }
                div { class: "row-actions",
                    button { r#type: "button", class: "button", onclick: download_json, "Download JSON" }
                }
            }
        }
    }
}
