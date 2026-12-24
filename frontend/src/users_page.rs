use dioxus::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::api::{self, User};
use crate::common::Avatar;
use crate::rows::{Drawer, Field, Foot, Group, Row, Toggle};
use crate::util::{confirm, copy_text, format_with};
use crate::widgets::{usd, ErrorBox, NumberStepper, Status};

const GOOGLE_ISSUER: &str = "https://accounts.google.com";

#[derive(Clone, PartialEq, Deserialize)]
struct Account {
    #[serde(flatten)]
    user: User,
    #[serde(default)]
    last_login_at: Option<f64>,
    #[serde(default)]
    disabled: bool,
    #[serde(default)]
    monthly_budget_usd: Option<f64>,
    #[serde(default)]
    month_requests: u64,
    #[serde(default)]
    month_cost_usd: f64,
    #[serde(default)]
    month_cloud: u64,
}

#[derive(Deserialize)]
struct Accounts {
    data: Vec<Account>,
}

#[derive(Deserialize)]
struct Settings {
    allow_registration: bool,
}

#[derive(Deserialize)]
struct Password {
    password: String,
}

#[component]
pub fn UsersPage(current_user_id: Option<String>) -> Element {
    let mut accounts = use_signal(|| None::<Vec<Account>>);
    let mut error = use_signal(String::new);
    let mut budgets = use_signal(std::collections::HashMap::<String, String>::new);
    let mut reset_for = use_signal(|| None::<(String, String, bool)>);
    let mut working = use_signal(String::new);
    let mut open_user = use_signal(|| None::<String>);

    let load = Callback::new(move |()| {
        spawn(async move {
            match api::load::<Accounts>("/v1/veilgate/users").await {
                Ok(list) => {
                    budgets.set(
                        list.data
                            .iter()
                            .map(|a| {
                                (
                                    a.user.id.clone(),
                                    a.monthly_budget_usd
                                        .map(|b| b.to_string())
                                        .unwrap_or_default(),
                                )
                            })
                            .collect(),
                    );
                    accounts.set(Some(list.data));
                }
                Err(e) => error.set(e),
            }
        });
    });
    use_hook(move || load.call(()));

    let act = Callback::new(
        move |(id, method, path, body, after): (
            String,
            &'static str,
            String,
            Option<serde_json::Value>,
            Option<Callback<String>>,
        )| {
            working.set(id);
            error.set(String::new());
            spawn(async move {
                match api::call(method, &path, body).await {
                    Ok(reply) => match after {
                        Some(next) => next.call(reply.text),
                        None => load.call(()),
                    },
                    Err(e) => error.set(e),
                }
                working.set(String::new());
            });
        },
    );

    let list = accounts().unwrap_or_default();
    let cost: f64 = list.iter().map(|a| a.month_cost_usd).sum();
    rsx! {
        ErrorBox { message: error() }
        if let Some((name, password, copied)) = reset_for() {
            div { class: "secret", role: "status",
                b { "The new password for {name} is shown only once" }
                code { "{password}" }
                span { class: "secret-actions",
                    button { class: "button", r#type: "button", onclick: { let name = name.clone(); let password = password.clone(); move |_| { let (name, password) = (name.clone(), password.clone()); spawn(async move { let ok = copy_text(&password).await; reset_for.set(Some((name, password, ok))); }); } }, if copied { "Copied" } else { "Copy" } }
                    button { class: "button", r#type: "button", onclick: move |_| reset_for.set(None), "Done" }
                }
            }
        }
        if !list.is_empty() {
            Group { title: "People", value: format!("{}, {} this month", if list.len() == 1 { "1 account".to_string() } else { format!("{} accounts", list.len()) }, usd(cost)),
                for account in list {
                    {
                        let id = account.user.id.clone();
                        let name = account.user.username.clone();
                        let is_self = current_user_id.as_deref() == Some(id.as_str());
                        let budget = budgets().get(&id).cloned().unwrap_or_default();
                        let saved_budget = account.monthly_budget_usd.map(|b| b.to_string()).unwrap_or_default();
                        let busy = working() == id;
                        let admin = account.user.is_admin;
                        let disabled = account.disabled;
                        let mut about = vec![if admin { "Administrator".to_string() } else { "Member".to_string() }];
                        if disabled { about.push("disabled".into()); }
                        if account.user.sso { about.push("single sign-on".into()); }
                        if let Some(limit) = account.monthly_budget_usd { about.push(format!("{} a month", usd(limit))); }
                        about.extend(account.last_login_at.map(|at| format!("last signed in {}", format_with(at, "medium", None))));
                        let patch_id = id.clone();
                        let patch = move |body: serde_json::Value| act.call((patch_id.clone(), "PATCH", format!("/v1/veilgate/users/{patch_id}"), Some(body), None));
                        let toggle_id = id.clone();
                        rsx! {
                            Drawer { key: "{id}", title: name.clone(), badge: if is_self { "You" } else { "" }, hint: about.join(", "),
                                value: usd(account.month_cost_usd), more: format!("{} req, {} cloud", account.month_requests, account.month_cloud), dim: disabled,
                                lead: rsx! { Avatar { user: account.user.clone() } },
                                open: open_user().as_ref() == Some(&id),
                                on_toggle: move |()| { let next = (open_user.peek().as_ref() != Some(&toggle_id)).then(|| toggle_id.clone()); open_user.set(next); },
                                Field { label: "Monthly cloud budget", hint: "Past it, only the local model answers",
                                    span { class: "field-row",
                                        NumberStepper { value: budget.clone(), on_change: { let id = id.clone(); move |v: String| { budgets.write().insert(id.clone(), v); } }, min: 0.0, decimals: 2, placeholder: "No limit", label: format!("Monthly budget for {name}"), unit: "USD" }
                                        if budget != saved_budget {
                                            button { class: "button primary", r#type: "button", disabled: busy, onclick: { let patch = patch.clone(); let budget = budget.clone(); move |_| patch(json!({"monthly_budget_usd": budget.parse::<f64>().ok()})) }, "Save" }
                                        }
                                    }
                                }
                                if !is_self {
                                    div { class: "row-actions",
                                        button { r#type: "button", class: "button", disabled: busy, onclick: { let patch = patch.clone(); move |_| patch(json!({"is_admin": !admin})) }, if admin { "Remove admin" } else { "Make admin" } }
                                        button { r#type: "button", class: "button", disabled: busy, onclick: { let patch = patch.clone(); move |_| patch(json!({"disabled": !disabled})) }, if disabled { "Enable" } else { "Disable" } }
                                        button { r#type: "button", class: "button", disabled: busy, onclick: {
                                            let (id, name) = (id.clone(), name.clone());
                                            move |_| {
                                                if !confirm(&format!("Reset {name}'s password? They will be signed out everywhere.")) { return; }
                                                let name = name.clone();
                                                let show = Callback::new(move |text: String| {
                                                    if let Ok(p) = serde_json::from_str::<Password>(&text) { reset_for.set(Some((name.clone(), p.password, false))); }
                                                });
                                                act.call((id.clone(), "POST", format!("/v1/veilgate/users/{id}/reset-password"), None, Some(show)));
                                            }
                                        }, "Reset password" }
                                        button { r#type: "button", class: "button", disabled: busy, onclick: {
                                            let (id, name) = (id.clone(), name.clone());
                                            move |_| {
                                                if !confirm(&format!("Delete {name}? Their sessions, usage records and feedback are removed. This cannot be undone.")) { return; }
                                                act.call((id.clone(), "DELETE", format!("/v1/veilgate/users/{id}"), None, None));
                                            }
                                        }, "Delete" }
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

#[derive(Clone, PartialEq, Deserialize, Default)]
struct Sso {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    issuer: String,
    #[serde(default)]
    client_id: String,
    #[serde(default)]
    client_secret_set: bool,
    #[serde(default)]
    button_label: String,
    #[serde(default)]
    auto_create: bool,
    #[serde(default)]
    allowed_domains: Vec<String>,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    callback_url: String,
}

#[derive(Clone, PartialEq, Default)]
struct SsoForm {
    enabled: bool,
    issuer: String,
    client_id: String,
    button_label: String,
    auto_create: bool,
    redirect_uri: String,
    client_secret: String,
    clear_secret: bool,
    domains: String,
}

fn to_form(sso: &Sso) -> SsoForm {
    SsoForm {
        enabled: sso.enabled,
        issuer: sso.issuer.clone(),
        client_id: sso.client_id.clone(),
        button_label: sso.button_label.clone(),
        auto_create: sso.auto_create,
        redirect_uri: sso.redirect_uri.clone(),
        client_secret: String::new(),
        clear_secret: false,
        domains: sso.allowed_domains.join(", "),
    }
}

/// Who can get in, and how.
#[component]
pub fn SignInPage() -> Element {
    let mut allow_sign_up = use_signal(|| None::<bool>);
    let mut error = use_signal(String::new);
    let mut working = use_signal(|| false);

    use_hook(move || {
        spawn(async move {
            match api::load::<Settings>("/v1/veilgate/settings").await {
                Ok(s) => allow_sign_up.set(Some(s.allow_registration)),
                Err(e) => error.set(e),
            }
        });
    });
    let toggle = move |allow: bool| {
        allow_sign_up.set(Some(allow));
        working.set(true);
        error.set(String::new());
        spawn(async move {
            let body = json!({"allow_registration": allow});
            if let Err(e) = api::call("PUT", "/v1/veilgate/settings", Some(body)).await {
                error.set(e);
                allow_sign_up.set(Some(!allow));
            }
            working.set(false);
        });
    };

    rsx! {
        ErrorBox { message: error() }
        if let Some(allow) = allow_sign_up() {
            Group {
                Toggle { label: "Anyone can create an account", checked: allow, disabled: working(), on_change: toggle }
            }
        }
        SsoSection {}
    }
}

#[component]
fn SsoSection() -> Element {
    let mut saved = use_signal(|| None::<Sso>);
    let mut form = use_signal(SsoForm::default);
    let mut error = use_signal(String::new);
    let mut status = use_signal(|| None::<Status>);
    let mut working = use_signal(|| false);
    let mut copied = use_signal(|| false);

    use_hook(move || {
        spawn(async move {
            match api::load::<Sso>("/v1/veilgate/sso").await {
                Ok(sso) => {
                    form.set(to_form(&sso));
                    saved.set(Some(sso));
                }
                Err(e) => error.set(e),
            }
        });
    });

    if !error().is_empty() {
        return rsx! { ErrorBox { message: error() } };
    }
    let Some(current) = saved() else {
        return rsx! {};
    };
    let f = form();
    let google = f.issuer.trim().trim_end_matches('/') == GOOGLE_ISSUER;

    let body = move || {
        let f = form.peek().clone();
        let mut body = json!({
            "enabled": f.enabled, "issuer": f.issuer.trim(), "client_id": f.client_id.trim(),
            "button_label": if f.button_label.trim().is_empty() { "Sign in with SSO" } else { f.button_label.trim() },
            "auto_create": f.auto_create, "redirect_uri": f.redirect_uri.trim(),
            "allowed_domains": f.domains.split(|c: char| c.is_whitespace() || c == ',').filter(|d| !d.is_empty()).collect::<Vec<_>>(),
            "clear_client_secret": f.clear_secret,
        });
        if !f.client_secret.is_empty() {
            body["client_secret"] = json!(f.client_secret);
        }
        body
    };
    let save = move |_| {
        working.set(true);
        status.set(None);
        spawn(async move {
            match api::call_json::<Sso>("PUT", "/v1/veilgate/sso", Some(body())).await {
                Ok(sso) => {
                    status.set(Status::ok("Saved"));
                    form.set(to_form(&sso));
                    saved.set(Some(sso));
                }
                Err(e) => status.set(Status::err(e)),
            }
            working.set(false);
        });
    };
    let test = move |_| {
        working.set(true);
        status.set(None);
        spawn(async move {
            match api::call_json::<serde_json::Value>("POST", "/v1/veilgate/sso/test", Some(body()))
                .await
            {
                Ok(r) => status.set(Some(Status {
                    ok: r["ok"].as_bool().unwrap_or(false),
                    message: r["message"].as_str().unwrap_or("").to_string(),
                })),
                Err(e) => status.set(Status::err(e)),
            }
            working.set(false);
        });
    };
    let mut choose = move |want_google: bool| {
        if want_google == google {
            return;
        }
        let mut f = form.write();
        if want_google {
            f.issuer = GOOGLE_ISSUER.into();
            f.button_label = "Sign in with Google".into();
        } else {
            f.issuer = String::new();
            f.button_label = "Sign in with SSO".into();
        }
        status.set(None);
    };
    let secret_placeholder = if f.clear_secret {
        "Will be removed"
    } else if current.client_secret_set {
        "Saved. Type to replace"
    } else {
        "Not needed for public clients"
    };
    let callback = current.callback_url.clone();
    let changed = f != to_form(&current);

    rsx! {
        if google && current.client_id.is_empty() {
            ol { class: "how-to",
                li { "Open " a { href: "https://console.cloud.google.com/apis/credentials", target: "_blank", rel: "noreferrer", "Credentials in Google Cloud Console" } " and create an OAuth client ID for a web application." }
                li { "Add the callback URL below to its authorized redirect URIs. Google only takes " code { "https://" } " addresses and " code { "localhost" } "." }
                li { "Copy the client ID and secret here, turn single sign-on on, and save." }
            }
        }
        Group { title: "Single sign-on (OAuth)", class: "sso",
            Toggle { label: "Single sign-on", checked: f.enabled, on_change: move |on| { form.write().enabled = on; status.set(None); } }
            Row { label: "Provider",
                div { class: "segmented", role: "radiogroup", "aria-label": "Provider",
                    button { r#type: "button", role: "radio", "aria-checked": "{google}", class: if google { "selected" }, onclick: move |_| choose(true), "Google" }
                    button { r#type: "button", role: "radio", "aria-checked": "{!google}", class: if !google { "selected" }, onclick: move |_| choose(false), "Other OpenID" }
                }
            }
            div { class: "row field",
                span { class: "row-text", b { "Callback URL" } small { "Register it with the provider" } }
                span { class: "field-input field-row",
                    code { "{current.callback_url}" }
                    button { r#type: "button", class: "button", onclick: move |_| { let url = callback.clone(); spawn(async move { copied.set(copy_text(&url).await); }); }, if copied() { "Copied" } else { "Copy" } }
                }
            }
            if !google {
                Field { label: "Issuer URL", input { value: "{f.issuer}", placeholder: "https://login.microsoftonline.com/<tenant-id>/v2.0", spellcheck: "false", oninput: move |e| { form.write().issuer = e.value(); status.set(None); } } }
            }
            Field { label: "Client ID", input { value: "{f.client_id}", spellcheck: "false", oninput: move |e| { form.write().client_id = e.value(); status.set(None); } } }
            Field { label: "Client secret",
                span { class: "field-row",
                    input { r#type: "password", value: "{f.client_secret}", placeholder: "{secret_placeholder}", autocomplete: "off", oninput: move |e| { let mut w = form.write(); w.client_secret = e.value(); w.clear_secret = false; } }
                    if current.client_secret_set && !f.clear_secret && f.client_secret.is_empty() {
                        button { r#type: "button", class: "button", onclick: move |_| form.write().clear_secret = true, "Remove" }
                    }
                }
            }
            Field { label: "Button label", input { value: "{f.button_label}", maxlength: "40", placeholder: if google { "Sign in with Google" } else { "Sign in with SSO" }, oninput: move |e| { form.write().button_label = e.value(); status.set(None); } } }
            Field { label: "Allowed e-mail domains", hint: "Separated by commas",
                input { value: "{f.domains}", placeholder: "Any", spellcheck: "false", oninput: move |e| { form.write().domains = e.value(); status.set(None); } }
            }
            Field { label: "Callback URL override", hint: "Behind a proxy that changes the address",
                input { value: "{f.redirect_uri}", placeholder: "Not needed", spellcheck: "false", oninput: move |e| { form.write().redirect_uri = e.value(); status.set(None); } }
            }
            Toggle { label: "Create an account at the first sign-in", checked: f.auto_create, on_change: move |on| { form.write().auto_create = on; status.set(None); } }
            Foot { status: status(),
                button { r#type: "button", class: "button", onclick: test, disabled: working() || f.issuer.trim().is_empty(), "Check provider" }
                if changed {
                    button { r#type: "button", class: "button primary", onclick: save, disabled: working(), if working() { "Saving…" } else { "Save" } }
                }
            }
        }
    }
}
