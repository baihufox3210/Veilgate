use std::collections::HashMap;

use dioxus::prelude::*;
use serde::Deserialize;
use serde_json::{json, Map, Value};

use crate::api;
use crate::common::Icon;
use crate::icons;
use crate::rows::{AddRow, Drawer, Field, Foot, Group, Row, RowText, TextBox, Toggle};
use crate::util::confirm;
use crate::widgets::{ErrorBox, Status};

const PARAM_TYPES: [&str; 4] = ["string", "number", "integer", "boolean"];

#[derive(Clone, PartialEq, Deserialize, Default)]
struct Item {
    id: String,
    #[serde(default)]
    kind: String,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    shared: bool,
    #[serde(default)]
    editable: bool,
    #[serde(default)]
    url: String,
    #[serde(default)]
    method: String,
    #[serde(default)]
    parameters: Value,
    #[serde(default)]
    headers: Vec<String>,
    #[serde(default)]
    tools: Value,
    #[serde(default)]
    system_prompt: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    max_steps: u32,
}

#[derive(Clone, PartialEq, Deserialize, Default)]
struct Builtin {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    parameters: Value,
}

#[derive(Clone, PartialEq, Deserialize, Default)]
struct Catalog {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    writable: bool,
    #[serde(default)]
    builtin: Vec<Builtin>,
    #[serde(default)]
    tools: Vec<Item>,
    #[serde(default)]
    mcp: Vec<Item>,
    #[serde(default)]
    agents: Vec<Item>,
}

#[derive(Clone, PartialEq, Default)]
struct Param {
    name: String,
    ty: String,
    description: String,
    required: bool,
}

#[derive(Clone, PartialEq, Default)]
struct HeaderDraft {
    name: String,
    value: String,
    stored: bool,
}

#[derive(Clone, PartialEq, Default)]
struct Draft {
    kind: String,
    id: Option<String>,
    name: String,
    description: String,
    system_prompt: String,
    tools: Vec<String>,
    model: String,
    max_steps: u32,
    url: String,
    method: String,
    params: Vec<Param>,
    json: Option<String>,
    headers: Vec<HeaderDraft>,
    shared: bool,
}

fn schema_of(rows: &[Param]) -> Value {
    let mut properties = Map::new();
    for row in rows.iter().filter(|r| !r.name.trim().is_empty()) {
        let mut spec = json!({"type": row.ty});
        if !row.description.trim().is_empty() {
            spec["description"] = json!(row.description.trim());
        }
        properties.insert(row.name.trim().to_string(), spec);
    }
    let required: Vec<&str> = rows
        .iter()
        .filter(|r| !r.name.trim().is_empty() && r.required)
        .map(|r| r.name.trim())
        .collect();
    json!({"type": "object", "properties": properties, "required": required})
}

fn rows_of(schema: &Value) -> Option<Vec<Param>> {
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut rows = Vec::new();
    for (name, spec) in schema
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let extra = spec
            .as_object()?
            .keys()
            .any(|k| !matches!(k.as_str(), "type" | "description" | "title"));
        let ty = spec.get("type").and_then(Value::as_str).unwrap_or("");
        if extra || !PARAM_TYPES.contains(&ty) {
            return None;
        }
        rows.push(Param {
            name: name.clone(),
            ty: ty.to_string(),
            description: spec
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            required: required.contains(&name.as_str()),
        });
    }
    Some(rows)
}

fn path_of(kind: &str) -> &'static str {
    match kind {
        "agent" => "agents",
        "http" => "tools",
        _ => "mcp-servers",
    }
}

fn blank(kind: &str) -> Draft {
    let mut draft = Draft {
        kind: kind.into(),
        max_steps: 6,
        method: "GET".into(),
        ..Default::default()
    };
    if kind == "http" {
        draft.params = vec![Param {
            name: "query".into(),
            ty: "string".into(),
            description: String::new(),
            required: true,
        }];
    }
    draft
}

fn edit_draft(item: &Item) -> Draft {
    let mut draft = Draft {
        kind: item.kind.clone(),
        id: Some(item.id.clone()),
        name: item.name.clone(),
        description: item.description.clone(),
        shared: item.shared,
        max_steps: 6,
        method: "GET".into(),
        headers: item
            .headers
            .iter()
            .map(|name| HeaderDraft {
                name: name.clone(),
                value: String::new(),
                stored: true,
            })
            .collect(),
        ..Default::default()
    };
    match item.kind.as_str() {
        "agent" => {
            draft.system_prompt = item.system_prompt.clone();
            draft.tools = item
                .tools
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            draft.model = item.model.clone().unwrap_or_default();
            draft.max_steps = item.max_steps;
        }
        "http" => {
            draft.url = item.url.clone();
            draft.method = item.method.clone();
            match rows_of(&item.parameters) {
                Some(rows) => draft.params = rows,
                None => {
                    draft.json =
                        Some(serde_json::to_string_pretty(&item.parameters).unwrap_or_default())
                }
            }
        }
        _ => draft.url = item.url.clone(),
    }
    draft
}

fn body_of(draft: &Draft) -> Result<Value, String> {
    let mut headers = Map::new();
    for h in draft.headers.iter().filter(|h| !h.name.trim().is_empty()) {
        headers.insert(
            h.name.trim().to_string(),
            if h.value.is_empty() {
                Value::Null
            } else {
                json!(h.value)
            },
        );
    }
    let mut body = json!({"name": draft.name.trim(), "description": draft.description.trim(), "shared": draft.shared});
    match draft.kind.as_str() {
        "agent" => {
            body["system_prompt"] = json!(draft.system_prompt);
            body["tools"] = json!(draft.tools);
            body["model"] = if draft.model.trim().is_empty() {
                Value::Null
            } else {
                json!(draft.model.trim())
            };
            body["max_steps"] = json!(draft.max_steps);
        }
        "http" => {
            body["url"] = json!(draft.url.trim());
            body["method"] = json!(draft.method);
            body["parameters"] = match &draft.json {
                Some(text) => serde_json::from_str(if text.is_empty() { "{}" } else { text })
                    .map_err(|_| "The parameters are not valid JSON".to_string())?,
                None => schema_of(&draft.params),
            };
            body["headers"] = Value::Object(headers);
        }
        _ => {
            body["url"] = json!(draft.url.trim());
            body["headers"] = Value::Object(headers);
        }
    }
    Ok(body)
}

fn examples() -> Vec<(&'static str, Draft)> {
    let make =
        |name: &str, description: &str, url: &str, param: &str, param_description: &str| Draft {
            name: name.into(),
            description: description.into(),
            url: url.into(),
            method: "GET".into(),
            params: vec![Param {
                name: param.into(),
                ty: "string".into(),
                description: param_description.into(),
                required: true,
            }],
            ..Default::default()
        };
    vec![
        ("Weather of a city (wttr.in)", make("weather", "Current weather of a city, for example Taipei", "https://wttr.in/{city}?format=3", "city", "City name, e.g. Taipei")),
        ("Wikipedia summary", make("wikipedia", "Short summary of a Wikipedia article by its title", "https://en.wikipedia.org/api/rest_v1/page/summary/{title}", "title", "Article title, e.g. Taiwan")),
        ("Country facts (restcountries.com)", make("country", "Facts about a country by its name", "https://restcountries.com/v3.1/name/{name}?fields=name,capital,population,region,languages", "name", "Country name, e.g. Japan")),
    ]
}

#[component]
fn TryTool(
    name: String,
    parameters: Value,
    #[props(default)] draft: Option<Draft>,
    children: Element,
) -> Element {
    let properties: Vec<(String, Value)> = parameters
        .get("properties")
        .and_then(Value::as_object)
        .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let required: Vec<String> = parameters
        .get("required")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(String::from)
                .collect()
        })
        .unwrap_or_default();
    let mut values = use_signal(HashMap::<String, String>::new);
    let mut result = use_signal(|| None::<(bool, String)>);
    let mut busy = use_signal(|| false);

    let run_properties = properties.clone();
    let run_required = required.clone();
    let run = move |e: Event<FormData>| {
        e.prevent_default();
        let given = (|| -> Result<Map<String, Value>, String> {
            let mut given = Map::new();
            for (key, spec) in &run_properties {
                let ty = spec.get("type").and_then(Value::as_str).unwrap_or("");
                let value = values().get(key).cloned().unwrap_or_default();
                if ty == "boolean" {
                    if values().contains_key(key) {
                        given.insert(key.clone(), json!(value == "true"));
                    }
                    continue;
                }
                if value.is_empty() {
                    if run_required.contains(key) {
                        return Err(format!("{key} is required"));
                    }
                    continue;
                }
                let parsed = match ty {
                    "integer" | "number" => json!(value
                        .parse::<f64>()
                        .map_err(|_| format!("{key} must be a number"))?),
                    "object" | "array" => {
                        serde_json::from_str(&value).map_err(|_| format!("{key} must be JSON"))?
                    }
                    _ => json!(value),
                };
                given.insert(key.clone(), parsed);
            }
            Ok(given)
        })();
        let given = match given {
            Ok(g) => g,
            Err(message) => {
                result.set(Some((false, message)));
                return;
            }
        };
        busy.set(true);
        result.set(None);
        let name = name.clone();
        let draft = draft.clone();
        spawn(async move {
            let request = match &draft {
                Some(d) => body_of(d).map(|mut b| {
                    b["id"] = json!(d.id);
                    b["arguments"] = Value::Object(given.clone());
                    ("/v1/veilgate/tools/test", b)
                }),
                None => Ok((
                    "/v1/veilgate/tools/run",
                    json!({"name": name, "arguments": given}),
                )),
            };
            match request {
                Err(message) => result.set(Some((false, message))),
                Ok((path, body)) => match api::call_json::<Value>("POST", path, Some(body)).await {
                    Ok(r) => result.set(Some((
                        r["ok"].as_bool().unwrap_or(false),
                        format!(
                            "{}\n— {} ms",
                            r["result"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .unwrap_or("(empty)"),
                            r["ms"]
                        ),
                    ))),
                    Err(e) => result.set(Some((false, e))),
                },
            }
            busy.set(false);
        });
    };

    rsx! {
        form { class: "tool-try", onsubmit: run,
            for (key, spec) in properties.iter() {
                {
                    let ty = spec.get("type").and_then(Value::as_str).unwrap_or("").to_string();
                    let about = spec.get("description").and_then(Value::as_str).unwrap_or_default().to_string();
                    let key = key.clone();
                    if ty == "boolean" {
                        rsx! {
                            Toggle { key: "{key}", label: key.clone(), hint: about, checked: values().get(&key).is_some_and(|v| v == "true"),
                                on_change: { let key = key.clone(); move |on: bool| { values.write().insert(key.clone(), on.to_string()); } } }
                        }
                    } else {
                        let placeholder = if required.contains(&key) { "Required" } else { "Optional" };
                        rsx! {
                            Field { key: "{key}", label: key.clone(), hint: about,
                                input { value: "{values().get(&key).cloned().unwrap_or_default()}", placeholder, spellcheck: "false",
                                    inputmode: if ty == "integer" || ty == "number" { "decimal" } else { "text" },
                                    oninput: { let key = key.clone(); move |e| { values.write().insert(key.clone(), e.value()); } } }
                            }
                        }
                    }
                }
            }
            if let Some((ok, text)) = result() {
                pre { class: if ok { "tool-result" } else { "tool-result failed" }, "{text}" }
            }
            div { class: "row-actions",
                button { r#type: "submit", class: "button", disabled: busy(), if busy() { "Running…" } else { "Run" } }
                {children}
            }
        }
    }
}

#[component]
fn HeaderFields(headers: Vec<HeaderDraft>, on_change: EventHandler<Vec<HeaderDraft>>) -> Element {
    let list = headers.clone();
    rsx! {
        for (index, header) in headers.iter().enumerate() {
            div { key: "{index}", class: "block field-row",
                input { value: "{header.name}", placeholder: "Header, e.g. Authorization", "aria-label": "Header name", disabled: header.stored, spellcheck: "false",
                    oninput: { let list = list.clone(); move |e| { let mut next = list.clone(); next[index].name = e.value(); on_change.call(next); } } }
                input { r#type: "password", value: "{header.value}", placeholder: if header.stored { "Stored. Type to replace" } else { "Value, stored encrypted" }, "aria-label": "Header value", autocomplete: "off",
                    oninput: { let list = list.clone(); move |e| { let mut next = list.clone(); next[index].value = e.value(); on_change.call(next); } } }
                button { r#type: "button", class: "icon-button", "aria-label": "Remove header", title: "Remove", onclick: { let list = list.clone(); move |_| { let mut next = list.clone(); next.remove(index); on_change.call(next); } }, Icon { d: icons::TRASH } }
            }
        }
        AddRow { label: "Add a header", on_add: move |()| { let mut next = list.clone(); next.push(HeaderDraft::default()); on_change.call(next); } }
    }
}

/// A saved agent, tool or MCP server. It opens to try it or change it.
#[component]
fn ToolRow(
    item: Item,
    summary: String,
    open: Signal<Option<String>>,
    on_edit: EventHandler<Item>,
    on_delete: EventHandler<Item>,
    on_refresh: EventHandler<Item>,
) -> Element {
    let tools: Vec<Value> = item.tools.as_array().cloned().unwrap_or_default();
    let is_mcp = item.kind == "mcp";
    let id = item.id.clone();
    let hint = if item.description.is_empty() {
        summary
    } else {
        format!("{} ({summary})", item.description)
    };
    let actions = rsx! {
        if item.editable {
            button { r#type: "button", class: "button", onclick: { let item = item.clone(); move |_| on_edit.call(item.clone()) }, "Edit" }
            if is_mcp { button { r#type: "button", class: "button", onclick: { let item = item.clone(); move |_| on_refresh.call(item.clone()) }, "Refresh tools" } }
            button { r#type: "button", class: "button", onclick: { let item = item.clone(); move |_| on_delete.call(item.clone()) }, "Delete" }
        }
    };
    let mut trying = use_signal(|| None::<String>);
    rsx! {
        Drawer { title: item.name.clone(), badge: if item.shared { "Shared" } else { "" }, hint,
            open: open().as_ref() == Some(&id),
            on_toggle: move |()| { let next = (open.peek().as_ref() != Some(&id)).then(|| id.clone()); open.set(next); },
            if item.kind == "http" {
                TryTool { name: item.name.clone(), parameters: item.parameters.clone(), {actions} }
            } else {
                if is_mcp && tools.is_empty() { p { class: "row empty", "No tools found" } }
                for tool in tools.iter().filter(|_| is_mcp) {
                    {
                        let name = tool["name"].as_str().unwrap_or("").to_string();
                        let toggle_name = name.clone();
                        rsx! {
                            Drawer { key: "{name}", title: name.clone(), hint: tool["description"].as_str().unwrap_or(""),
                                open: trying().as_ref() == Some(&name),
                                on_toggle: move |()| { let next = (trying.peek().as_ref() != Some(&toggle_name)).then(|| toggle_name.clone()); trying.set(next); },
                                TryTool { name: name.clone(), parameters: tool["parameters"].clone() }
                            }
                        }
                    }
                }
                if item.kind == "agent" && !item.system_prompt.is_empty() {
                    div { class: "row field",
                        span { class: "row-text", b { "Instructions" } }
                        p { class: "whole", "{item.system_prompt}" }
                    }
                }
                if item.editable { div { class: "row-actions", {actions} } }
            }
        }
    }
}

#[component]
pub fn ToolsPage(can_share: bool) -> Element {
    let mut catalog = use_signal(|| None::<Catalog>);
    let mut error = use_signal(String::new);
    let mut draft = use_signal(|| None::<Draft>);
    let mut saving = use_signal(|| false);
    let mut save_error = use_signal(String::new);
    let mut open = use_signal(|| None::<String>);
    let mut test_open = use_signal(|| false);

    let load = Callback::new(move |()| {
        spawn(async move {
            match api::load::<Catalog>("/v1/veilgate/tools").await {
                Ok(c) => {
                    catalog.set(Some(c));
                    error.set(String::new());
                }
                Err(e) => error.set(e),
            }
        });
    });
    use_hook(move || load.call(()));

    if !error().is_empty() && catalog().is_none() {
        return rsx! { ErrorBox { message: error() } };
    }
    let Some(current) = catalog() else {
        return rsx! {};
    };
    if !current.enabled {
        return rsx! { p { class: "note", "Tools are turned off on this gateway (TOOLS_ENABLED)." } };
    }

    let save = move |_| {
        let Some(current) = draft() else { return };
        let body = match body_of(&current) {
            Ok(b) => b,
            Err(e) => {
                save_error.set(e);
                return;
            }
        };
        saving.set(true);
        save_error.set(String::new());
        spawn(async move {
            let path = format!(
                "/v1/veilgate/{}{}",
                path_of(&current.kind),
                current
                    .id
                    .as_ref()
                    .map(|i| format!("/{i}"))
                    .unwrap_or_default()
            );
            match api::call(
                if current.id.is_some() { "PUT" } else { "POST" },
                &path,
                Some(body),
            )
            .await
            {
                Ok(_) => {
                    draft.set(None);
                    load.call(());
                }
                Err(e) => save_error.set(e),
            }
            saving.set(false);
        });
    };
    let on_delete = move |item: Item| {
        if !confirm(&format!("Delete {}?", item.name)) {
            return;
        }
        spawn(async move {
            match api::call(
                "DELETE",
                &format!("/v1/veilgate/{}/{}", path_of(&item.kind), item.id),
                None,
            )
            .await
            {
                Ok(_) => load.call(()),
                Err(e) => error.set(e),
            }
        });
    };
    let on_refresh = move |item: Item| {
        spawn(async move {
            match api::call(
                "POST",
                &format!("/v1/veilgate/mcp-servers/{}/refresh", item.id),
                None,
            )
            .await
            {
                Ok(_) => load.call(()),
                Err(e) => error.set(e),
            }
        });
    };
    let on_edit = move |item: Item| {
        draft.set(Some(edit_draft(&item)));
        save_error.set(String::new());
    };

    let mut tool_choices: Vec<(String, String, String)> = Vec::new();
    for tool in &current.builtin {
        tool_choices.push((
            tool.name.clone(),
            tool.name.clone(),
            tool.description.clone(),
        ));
    }
    for tool in &current.tools {
        tool_choices.push((
            tool.name.clone(),
            tool.name.clone(),
            tool.description.clone(),
        ));
    }
    for server in &current.mcp {
        let tools: Vec<Value> = server.tools.as_array().cloned().unwrap_or_default();
        let hint: Vec<String> = tools
            .iter()
            .map(|t| t["name"].as_str().unwrap_or("").to_string())
            .collect();
        tool_choices.push((
            server.name.clone(),
            format!("{} (MCP, {} tools)", server.name, tools.len()),
            hint.join(", "),
        ));
    }

    let count = |n: usize| format!("{n} tool{}", if n == 1 { "" } else { "s" });
    let editor = draft().map(|d| {
        let kind = d.kind.clone();
        let heading = format!("{} {}", if d.id.is_some() { "Edit" } else { "New" }, match kind.as_str() { "agent" => "agent", "http" => "tool", _ => "MCP server" });
        let name_placeholder = match kind.as_str() { "agent" => "e.g. researcher", "http" => "e.g. order_status", _ => "e.g. docs" };
        let address_placeholder = if kind == "http" { "https://api.example.com/orders/{order_id}" } else { "https://example.com/mcp" };
        let schema_for_test = match &d.json {
            Some(text) => serde_json::from_str::<Value>(text).unwrap_or(Value::Null),
            None => schema_of(&d.params),
        };
        rsx! {
            Group { title: heading, class: "tool-editor",
                if kind == "http" && d.id.is_none() {
                    Field { label: "Start from",
                        select { value: "",
                            onchange: move |e| {
                                if let Some((_, ex)) = e.value().parse::<usize>().ok().and_then(|i| examples().into_iter().nth(i)) {
                                    let mut w = draft.write();
                                    if let Some(d) = w.as_mut() {
                                        d.name = ex.name; d.description = ex.description; d.url = ex.url; d.method = "GET".into(); d.params = ex.params; d.json = None;
                                    }
                                }
                            },
                            option { value: "", "An empty tool" }
                            for (index, (label, _)) in examples().into_iter().enumerate() { option { key: "{index}", value: "{index}", "{label}" } }
                        }
                    }
                }
                Field { label: "Name",
                    input { value: "{d.name}", placeholder: "{name_placeholder}", maxlength: "40", spellcheck: "false", oninput: move |e| if let Some(d) = draft.write().as_mut() { d.name = e.value() } }
                }
                Field { label: "Description", hint: if kind == "http" { "Tells the model when to use it" } else { "Optional" },
                    TextBox { value: d.description.clone(), label: "Description", max_length: Some(1000), on_input: move |text| if let Some(d) = draft.write().as_mut() { d.description = text } }
                }
                if kind == "agent" {
                    Field { label: "Instructions",
                        TextBox { value: d.system_prompt.clone(), label: "Instructions", rows: 4, max_length: Some(4000), placeholder: "Who the agent is and how it should work", on_input: move |text| if let Some(d) = draft.write().as_mut() { d.system_prompt = text } }
                    }
                    for (name, label, hint) in tool_choices.iter() {
                        Toggle { key: "{name}", label: label.clone(), hint: hint.clone(), checked: d.tools.contains(name),
                            on_change: { let name = name.clone(); move |on: bool| if let Some(d) = draft.write().as_mut() {
                                d.tools.retain(|n| *n != name);
                                if on { d.tools.push(name.clone()); }
                            } } }
                    }
                    Field { label: "Model",
                        input { value: "{d.model}", placeholder: "The gateway chooses", spellcheck: "false", oninput: move |e| if let Some(d) = draft.write().as_mut() { d.model = e.value() } }
                    }
                    Field { label: "Most tool steps", hint: "Up to 12",
                        input { r#type: "number", min: "1", max: "12", value: "{d.max_steps}", oninput: move |e| if let Some(d) = draft.write().as_mut() { d.max_steps = e.value().parse::<u32>().unwrap_or(1).clamp(1, 12) } }
                    }
                } else {
                    div { class: "row field",
                        RowText { label: "Address", hint: if kind == "http" { "Put a parameter in it as {{name}}" } else { "Over HTTP only, not local programs" } }
                        span { class: "field-input field-row",
                            if kind == "http" {
                                select { class: "method", value: "{d.method}", "aria-label": "HTTP method", onchange: move |e| if let Some(d) = draft.write().as_mut() { d.method = e.value() },
                                    for method in ["GET", "POST", "PUT", "PATCH", "DELETE"] { option { key: "{method}", selected: d.method == method, "{method}" } }
                                }
                            }
                            input { value: "{d.url}", placeholder: "{address_placeholder}", "aria-label": "Address", spellcheck: "false", oninput: move |e| if let Some(d) = draft.write().as_mut() { d.url = e.value() } }
                        }
                    }
                    HeaderFields { headers: d.headers.clone(), on_change: move |headers| if let Some(d) = draft.write().as_mut() { d.headers = headers } }
                }
                if kind == "http" {
                    if let Some(text) = d.json.clone() {
                        div { class: "block",
                            TextBox { value: text, label: "Parameters as JSON schema", rows: 8, mono: true, on_input: move |text| if let Some(d) = draft.write().as_mut() { d.json = Some(text) } }
                            button { r#type: "button", class: "button", onclick: move |_| {
                                let text = draft.peek().as_ref().and_then(|d| d.json.clone()).unwrap_or_default();
                                match serde_json::from_str::<Value>(if text.is_empty() { "{}" } else { &text }) {
                                    Ok(schema) => match rows_of(&schema) {
                                        Some(rows) => if let Some(d) = draft.write().as_mut() { d.params = rows; d.json = None; },
                                        None => save_error.set("This schema uses more than the simple list can show. Keep editing it as JSON.".into()),
                                    },
                                    Err(_) => save_error.set("The schema is not valid JSON".into()),
                                }
                            }, "Back to the simple list" }
                        }
                    } else {
                        for (index, row) in d.params.iter().enumerate() {
                            div { key: "param-{index}", class: "block param",
                                input { class: "mono", value: "{row.name}", placeholder: "Parameter", "aria-label": "Parameter name", spellcheck: "false", oninput: move |e| if let Some(d) = draft.write().as_mut() { d.params[index].name = e.value() } }
                                select { value: "{row.ty}", "aria-label": "Parameter type", onchange: move |e| if let Some(d) = draft.write().as_mut() { d.params[index].ty = e.value() },
                                    for ty in PARAM_TYPES { option { key: "{ty}", selected: row.ty == ty, "{ty}" } }
                                }
                                input { value: "{row.description}", placeholder: "What it is, for the model", "aria-label": "Parameter description", oninput: move |e| if let Some(d) = draft.write().as_mut() { d.params[index].description = e.value() } }
                                label { class: "check", input { r#type: "checkbox", checked: row.required, onchange: move |e| if let Some(d) = draft.write().as_mut() { d.params[index].required = e.checked() } } "Required" }
                                button { r#type: "button", class: "icon-button", "aria-label": "Remove parameter", title: "Remove", onclick: move |_| if let Some(d) = draft.write().as_mut() { d.params.remove(index); }, Icon { d: icons::TRASH } }
                            }
                        }
                        AddRow { label: "Add a parameter", on_add: move |()| if let Some(d) = draft.write().as_mut() { d.params.push(Param { ty: "string".into(), ..Default::default() }) } }
                        Row { label: "Parameters as JSON schema",
                            button { r#type: "button", class: "button", onclick: move |_| if let Some(d) = draft.write().as_mut() { d.json = Some(serde_json::to_string_pretty(&schema_of(&d.params)).unwrap_or_default()) }, "Edit as JSON" }
                        }
                    }
                    Drawer { title: "Try it before saving", open: test_open(), on_toggle: move |()| test_open.toggle(),
                        TryTool { name: if d.name.is_empty() { "test".to_string() } else { d.name.clone() }, parameters: schema_for_test, draft: Some(d.clone()) }
                    }
                }
                if can_share && current.writable {
                    Toggle { label: "Share with everyone", checked: d.shared, disabled: d.id.is_some(), on_change: move |on| if let Some(d) = draft.write().as_mut() { d.shared = on } }
                }
                Foot { status: if save_error().is_empty() { None } else { Status::err(save_error()) },
                    button { r#type: "button", class: "button", onclick: move |_| draft.set(None), "Cancel" }
                    button { r#type: "button", class: "button primary", onclick: save, disabled: saving() || d.name.trim().is_empty(), if saving() { "Saving…" } else { "Save" } }
                }
            }
        }
    });

    // The form takes the place of the list it adds to.
    let editing = draft().map(|d| d.kind).unwrap_or_default();
    let mut start = move |kind: &'static str| {
        draft.set(Some(blank(kind)));
        save_error.set(String::new());
    };
    let writable = current.writable;

    rsx! {
        if !writable { p { class: "note", "Sign in to add your own." } }
        ErrorBox { message: error() }
        if editing == "agent" { {editor.clone()} } else if writable || !current.agents.is_empty() {
            Group { title: "Agents", value: if current.agents.is_empty() { "Roles with their own instructions and tools" } else { "" },
                for agent in current.agents.iter() {
                    ToolRow { key: "{agent.id}", item: agent.clone(), open, on_edit, on_delete, on_refresh,
                        summary: format!("{}, up to {} steps{}", count(agent.tools.as_array().map_or(0, Vec::len)), agent.max_steps, agent.model.as_ref().map(|m| format!(", {m}")).unwrap_or_default()) }
                }
                if writable { AddRow { label: "New agent", on_add: move |()| start("agent") } }
            }
        }
        if editing == "http" { {editor.clone()} } else {
            Group { title: "Tools",
                for tool in current.builtin.iter() {
                    {
                        let name = tool.name.clone();
                        rsx! {
                            Drawer { key: "{tool.name}", title: tool.name.clone(), hint: tool.description.clone(),
                                open: open().as_ref() == Some(&tool.name),
                                on_toggle: move |()| { let next = (open.peek().as_ref() != Some(&name)).then(|| name.clone()); open.set(next); },
                                TryTool { name: tool.name.clone(), parameters: tool.parameters.clone() }
                            }
                        }
                    }
                }
                for tool in current.tools.iter() {
                    ToolRow { key: "{tool.id}", item: tool.clone(), open, on_edit, on_delete, on_refresh, summary: format!("{} {}", tool.method, tool.url) }
                }
                if writable { AddRow { label: "New tool", on_add: move |()| start("http") } }
            }
        }
        if editing == "mcp" { {editor} } else if writable || !current.mcp.is_empty() {
            Group { title: "MCP servers",
                for server in current.mcp.iter() {
                    ToolRow { key: "{server.id}", item: server.clone(), open, on_edit, on_delete, on_refresh,
                        summary: format!("{} at {}", count(server.tools.as_array().map_or(0, Vec::len)), server.url) }
                }
                if writable { AddRow { label: "Add an MCP server", on_add: move |()| start("mcp") } }
            }
        }
    }
}
