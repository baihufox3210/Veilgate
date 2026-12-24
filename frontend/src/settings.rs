use dioxus::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{self, AuthStatus, User};
use crate::common::{Avatar, Icon};
use crate::cropper::AvatarCropper;
use crate::device::use_phone;
use crate::icons;
use crate::models_page::ModelsPage;
use crate::pricing_page::PricingPage;
use crate::privacy_page::PrivacyPage;
use crate::theme::{self, Theme};
use crate::tools_page::ToolsPage;
use crate::types::SettingsPage;
use crate::users_page::{SignInPage, UsersPage};
use crate::util::{
    click_element, confirm, copy_text, download, format_with, object_url, revoke_object_url,
};
use crate::widgets::{ErrorBox, NumberStepper, Probe, PromptEditor, RedactionSettings, Status};

const AVATAR_SIZE: u32 = 160;

fn usd(value: f64) -> String {
    if value < 1.0 {
        format!("${value:.4}")
    } else {
        format!("${value:.2}")
    }
}

fn short_date(seconds: Option<f64>) -> String {
    seconds.map_or("—".to_string(), |s| {
        format_with(s, "short", Some("short"))
    })
}

#[component]
fn AppearanceSection() -> Element {
    let mut current = use_signal(theme::load);
    rsx! {
        div { class: "settings-section",
            div { class: "section-head",
                h3 { "Appearance" }
                div { class: "segmented", role: "radiogroup", "aria-label": "Theme",
                    for value in [Theme::System, Theme::Light, Theme::Dark] {
                        button { r#type: "button", key: "{value.label()}", role: "radio", "aria-checked": "{current() == value}", class: if current() == value { "selected" },
                            onclick: move |_| { theme::apply(value); current.set(value); }, "{value.label()}" }
                    }
                }
            }
        }
    }
}

#[component]
fn SsoAccountSection(user: User, on_user_change: EventHandler<User>) -> Element {
    let mut sso = use_signal(|| None::<crate::api::SsoInfo>);
    let mut state = use_signal(|| None::<Status>);
    let mut working = use_signal(|| false);

    use_hook(move || {
        spawn(async move {
            if let Ok(reply) = api::get_anonymous("/v1/veilgate/auth/status").await {
                if let Ok(status) = reply.json::<AuthStatus>() {
                    sso.set(status.sso);
                }
            }
        });
    });

    if sso().is_none() && !user.sso {
        return rsx! {};
    }
    let google = sso()
        .as_ref()
        .is_some_and(|s| s.provider.as_deref() == Some("google"));
    let provider = if google { "Google" } else { "single sign-on" };

    let link = move |_| {
        working.set(true);
        state.set(None);
        spawn(async move {
            if let Some(error) = api::start_sso_link().await {
                state.set(Status::err(error));
                working.set(false);
            }
        });
    };
    let unlink = move |_| {
        if !confirm(&format!(
            "Unlink {provider}? You will sign in with your username and password."
        )) {
            return;
        }
        working.set(true);
        state.set(None);
        spawn(async move {
            match api::call_json::<User>("DELETE", "/v1/veilgate/auth/me/sso", None).await {
                Ok(next) => {
                    on_user_change.call(next);
                    state.set(Status::ok("Unlinked."));
                }
                Err(e) => state.set(Status::err(e)),
            }
            working.set(false);
        });
    };

    rsx! {
        div { class: "settings-section",
            h3 { "Single sign-on" }
            if user.sso {
                p { {format!("Linked{}. You can sign in with {provider}{}.", user.email.as_ref().map(|e| format!(" to {e}")).unwrap_or_default(), if user.has_password { " or your password" } else { "" })} }
            } else {
                p { "If you ever signed in with {provider} directly, an administrator must delete that account first." }
            }
            div { class: "probe-row",
                if user.sso {
                    button { r#type: "button", class: "button", onclick: unlink, disabled: working() || !user.has_password, title: if user.has_password { "" } else { "Set a password first" }, "Unlink" }
                } else if sso().is_some() {
                    button { r#type: "button", class: "button sso-link-button", onclick: link, disabled: working(), if working() { "Opening…" } else if google { "Link Google account" } else { "Link {provider}" } }
                }
                if user.sso && !user.has_password { span { class: "probe", "Set a password below before unlinking." } }
                Probe { status: state() }
            }
        }
    }
}

#[component]
fn PasswordSection(has_password: bool, on_password_set: EventHandler<()>) -> Element {
    let mut current = use_signal(String::new);
    let mut next = use_signal(String::new);
    let mut confirm_password = use_signal(String::new);
    let mut state = use_signal(|| None::<Status>);
    let mut working = use_signal(|| false);

    let submit = move |e: Event<FormData>| {
        e.prevent_default();
        if next().chars().count() < 8 {
            state.set(Status::err("Use a new password of at least 8 characters."));
            return;
        }
        if next() != confirm_password() {
            state.set(Status::err("The new passwords do not match."));
            return;
        }
        working.set(true);
        state.set(None);
        spawn(async move {
            match api::call(
                "PUT",
                "/v1/veilgate/auth/me/password",
                Some(json!({"current_password": current(), "new_password": next()})),
            )
            .await
            {
                Ok(_) => {
                    current.set(String::new());
                    next.set(String::new());
                    confirm_password.set(String::new());
                    state.set(Status::ok(if has_password {
                        "Changed. Other browsers were signed out."
                    } else {
                        "Password set"
                    }));
                    if !has_password {
                        on_password_set.call(());
                    }
                }
                Err(e) => state.set(Status::err(e)),
            }
            working.set(false);
        });
    };

    rsx! {
        form { class: "settings-section password-form", onsubmit: submit,
            h3 { "Password" }
            if !has_password { p { "Lets you sign in with your username too." } }
            if has_password {
                input { r#type: "password", value: "{current}", oninput: move |e| current.set(e.value()), placeholder: "Current password", "aria-label": "Current password", autocomplete: "current-password", required: true }
            }
            input { r#type: "password", value: "{next}", oninput: move |e| next.set(e.value()), placeholder: "New password (8+ characters)", "aria-label": "New password", autocomplete: "new-password", required: true }
            input { r#type: "password", value: "{confirm_password}", oninput: move |e| confirm_password.set(e.value()), placeholder: "Confirm new password", "aria-label": "Confirm new password", autocomplete: "new-password", required: true }
            div { class: "probe-row",
                button { class: "button", r#type: "submit", disabled: working(), if working() { "Saving…" } else if has_password { "Change password" } else { "Set password" } }
                Probe { status: state() }
            }
        }
    }
}

#[component]
fn AccountPage(
    user: User,
    cropping: Signal<Option<String>>,
    saving: Signal<bool>,
    avatar_error: Signal<String>,
    on_user_change: EventHandler<User>,
    on_sign_out: EventHandler<()>,
    on_delete_account: EventHandler<Value>,
    deleting_account: bool,
    delete_error: String,
) -> Element {
    let mut deleting = use_signal(|| false);
    let mut delete_password = use_signal(String::new);
    let mut saving = saving;
    let mut avatar_error = avatar_error;
    let mut cropping = cropping;

    let save_avatar = Callback::new(move |image: Option<String>| {
        saving.set(true);
        avatar_error.set(String::new());
        spawn(async move {
            match api::call_json::<User>(
                "PUT",
                "/v1/veilgate/auth/me/avatar",
                Some(json!({"image": image})),
            )
            .await
            {
                Ok(next) => {
                    on_user_change.call(next);
                    if let Some(url) = cropping.peek().clone() {
                        revoke_object_url(&url);
                    }
                    cropping.set(None);
                }
                Err(e) => avatar_error.set(e),
            }
            saving.set(false);
        });
    });
    let has_password = user.has_password;
    let delete_account = move |e: Event<FormData>| {
        e.prevent_default();
        let confirmation = delete_password();
        if confirmation.is_empty() || saving() || deleting_account {
            return;
        }
        on_delete_account.call(if has_password {
            json!({"password": confirmation})
        } else {
            json!({"username": confirmation})
        });
    };

    let role = if user.is_admin {
        "Administrator"
    } else {
        "Member"
    };
    let sso_note = if user.sso {
        format!(
            ", signs in with single sign-on{}",
            user.email
                .as_ref()
                .map(|e| format!(" ({e})"))
                .unwrap_or_default()
        )
    } else {
        String::new()
    };
    let has_avatar = user.avatar.as_ref().is_some_and(|a| !a.is_empty());
    let delete_note = format!(
        "Your chats and usage records go with it. This cannot be undone.{}",
        if user.is_admin {
            " Without another administrator, the oldest account becomes one."
        } else {
            ""
        }
    );
    let confirm_placeholder = if has_password {
        "Enter your password to confirm".to_string()
    } else {
        format!("Type {} to confirm", user.username)
    };

    rsx! {
        div { class: "settings-section first",
            h3 { "Profile" }
            div { class: "profile-row",
                button { r#type: "button", class: "avatar-picker", onclick: move |_| click_element("avatar-file"), disabled: saving(), "aria-label": "Change profile picture", title: "Change profile picture",
                    Avatar { user: user.clone(), class: "large" }
                    span { class: "avatar-edit", "aria-hidden": "true", svg { view_box: "0 0 24 24", dangerous_inner_html: "<path d=\"M4 8.5h3l1.6-2.5h6.8L17 8.5h3V18H4z\"/><circle cx=\"12\" cy=\"13\" r=\"3.2\"/>" } }
                }
                span { class: "account-copy",
                    b { "{user.username}" }
                    small { "{role}{sso_note}" }
                    span { class: "profile-actions",
                        button { r#type: "button", class: "button", onclick: move |_| click_element("avatar-file"), disabled: saving(), if saving() { "Saving…" } else if has_avatar { "Change picture" } else { "Upload picture" } }
                        if has_avatar { button { r#type: "button", class: "text-action", onclick: move |_| save_avatar.call(None), disabled: saving(), "Remove" } }
                    }
                }
                input {
                    id: "avatar-file",
                    r#type: "file",
                    accept: "image/png,image/jpeg,image/webp,image/gif",
                    hidden: true,
                    onchange: move |e| {
                        let Some(file) = e.files().into_iter().next() else { return };
                        avatar_error.set(String::new());
                        spawn(async move {
                            let mime = file.content_type().unwrap_or_else(|| "image/png".into());
                            if let Ok(bytes) = file.read_bytes().await {
                                if let Some(url) = object_url(&bytes, &mime) {
                                    cropping.set(Some(url));
                                }
                            }
                        });
                    },
                }
            }
            if cropping().is_none() { ErrorBox { message: avatar_error() } }
        }
        SsoAccountSection { user: user.clone(), on_user_change }
        PasswordSection { has_password: user.has_password, on_password_set: { let user = user.clone(); move |_| on_user_change.call(User { has_password: true, ..user.clone() }) } }
        div { class: "settings-section",
            div { class: "settings-line",
                h3 { "This browser" }
                button { class: "button", r#type: "button", onclick: move |_| on_sign_out.call(()), "Sign out" }
            }
        }
        div { class: "settings-section danger-zone",
            h3 { "Delete account" }
            p { "{delete_note}" }
            if deleting() {
                form { class: "settings-row", onsubmit: delete_account,
                    input { r#type: if has_password { "password" } else { "text" }, value: "{delete_password}", placeholder: "{confirm_placeholder}", autocomplete: "off", spellcheck: "false", autofocus: true,
                        "aria-label": if has_password { "Password" } else { "Username" }, oninput: move |e| { delete_password.set(e.value()); } }
                    button { class: "button danger", r#type: "submit", disabled: saving() || deleting_account || delete_password().is_empty(), if deleting_account { "Deleting…" } else { "Delete permanently" } }
                    button { class: "button", r#type: "button", onclick: move |_| { deleting.set(false); delete_password.set(String::new()); }, "Cancel" }
                }
            } else {
                button { class: "button danger-start", r#type: "button", onclick: move |_| deleting.set(true), "Delete my account…" }
            }
            ErrorBox { message: delete_error }
        }
    }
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
fn ApiKeysPage() -> Element {
    let mut keys = use_signal(|| None::<Vec<ApiKey>>);
    let mut keys_error = use_signal(String::new);
    let mut name = use_signal(String::new);
    let mut allow_cloud = use_signal(|| true);
    let mut budget = use_signal(String::new);
    let mut rate_limit = use_signal(String::new);
    let mut created = use_signal(|| None::<(String, String)>);
    let mut copied = use_signal(|| false);
    let mut working = use_signal(|| false);
    let mut redaction_key = use_signal(|| None::<String>);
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

    rsx! {
        div { class: "settings-section first",
            h3 { "Create a key" }
            if let Some((key_name, key)) = created() {
                div { class: "created-key", role: "status",
                    b { "The key for \"{key_name}\" is shown only once:" }
                    code { "{key}" }
                    button { class: "button", r#type: "button", onclick: move |_| { let key = key.clone(); spawn(async move { copied.set(copy_text(&key).await); }); }, if copied() { "Copied" } else { "Copy" } }
                }
            }
            ErrorBox { message: keys_error() }
            if keys().is_some() {
                form { class: "key-form", onsubmit: create,
                    input { value: "{name}", placeholder: "Name, e.g. Marketing team", "aria-label": "Key name", maxlength: "80", required: true, oninput: move |e| name.set(e.value()) }
                    NumberStepper { value: budget(), on_change: move |v| budget.set(v), min: 0.0, decimals: 2, placeholder: "Budget USD/mo", label: "Monthly cloud budget" }
                    NumberStepper { value: rate_limit(), on_change: move |v| rate_limit.set(v), min: 1.0, decimals: 0, whole: true, placeholder: "Max req/min", label: "Requests per minute limit" }
                    label { class: "key-check", input { r#type: "checkbox", checked: allow_cloud(), onchange: move |e| allow_cloud.set(e.checked()) } " Allow cloud models" }
                    button { class: "button primary", r#type: "submit", disabled: working() || name().trim().is_empty(), "Create key" }
                }
                small { class: "settings-hint", "An empty budget or rate means no limit." }
            }
        }
        if let Some(list) = keys() {
            div { class: "settings-section",
                h3 { "Keys" }
                if list.is_empty() {
                    p { class: "key-empty", "No API keys yet." }
                } else {
                    ul { class: "key-list",
                        for key in list {
                            {
                                let revoked = key.revoked_at.is_some();
                                let last = if revoked { format!("Revoked {}", short_date(key.revoked_at)) } else { format!("Last used {}", short_date(key.last_used_at)) };
                                let redaction_label = if key.redact_off.is_empty() { "Redaction".to_string() } else { format!("Redaction ({} off)", key.redact_off.len()) };
                                let key_id = key.id.clone();
                                rsx! {
                                    li { key: "{key.id}", class: if revoked { "revoked" } else { "" },
                                        div { class: "key-main", b { "{key.name}" } small { code { "{key.prefix}…" } {format!(" · {}{}{}", if key.allow_cloud { "Cloud allowed" } else { "Local only" }, key.monthly_budget_usd.map(|b| format!(" · budget {}", usd(b))).unwrap_or_default(), key.rate_limit_per_minute.map(|r| format!(" · {r}/min")).unwrap_or_default())} } }
                                        div { class: "key-usage", b { "{key.month_requests} req · {usd(key.month_cost_usd)}" } small { "{last}" } }
                                        if !revoked {
                                            button { class: "text-action", onclick: { let id = key_id.clone(); move |_| redaction_key.set(if redaction_key() == Some(id.clone()) { None } else { Some(id.clone()) }) }, "{redaction_label}" }
                                            button { class: "text-action", onclick: { let key = key.clone(); move |_| revoke(key.clone()) }, "Revoke" }
                                        }
                                        if redaction_key() == Some(key_id.clone()) {
                                            div { class: "key-redaction",
                                                RedactionSettings {
                                                    title: "Personal data to redact for this key",
                                                    path: format!("/v1/veilgate/keys/{}/redaction", api::encode(&key_id)),
                                                    initial_off: key.redact_off.clone(),
                                                    types: redaction_types(),
                                                    on_saved: move |off: Vec<String>| {
                                                        if let Some(list) = keys.write().as_mut() {
                                                            if let Some(item) = list.iter_mut().find(|k| k.id == key_id) { item.redact_off = off; }
                                                        }
                                                    },
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                a { class: "audit-link", href: "#", onclick: move |e| { e.prevent_default(); export_audit(()); }, "Export audit log (CSV)" }
            }
        }
    }
}

fn page_icon(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::General => icons::GEAR,
        SettingsPage::Account => icons::USER,
        SettingsPage::Users => icons::PEOPLE,
        SettingsPage::SignIn => icons::SIGN_IN,
        SettingsPage::Prompt => icons::EDIT,
        SettingsPage::Tools => icons::TOOL,
        SettingsPage::Models => icons::MODEL,
        SettingsPage::Privacy => icons::SHIELD,
        SettingsPage::Keys => icons::KEY,
    }
}

/// The settings, laid out like the rest of the app: where to go on the left,
/// the page itself beside it.
#[component]
pub fn Settings(
    user: Option<User>,
    page: SettingsPage,
    on_page_change: EventHandler<SettingsPage>,
    on_user_change: EventHandler<User>,
    on_sign_out: EventHandler<()>,
    on_delete_account: EventHandler<Value>,
    deleting_account: bool,
    delete_error: String,
    on_close: EventHandler<()>,
    on_models_saved: EventHandler<()>,
) -> Element {
    let cropping = use_signal(|| None::<String>);
    let saving = use_signal(|| false);
    let avatar_error = use_signal(String::new);
    let can_manage = user.as_ref().is_none_or(|u| u.is_admin);

    let phone = use_phone();
    let mut own = vec![SettingsPage::General];
    if user.is_some() {
        own.push(SettingsPage::Account);
    }
    own.push(SettingsPage::Tools);
    let mut groups = vec![("Settings", own)];
    if can_manage {
        let mut admin = Vec::new();
        if user.is_some() {
            admin.extend([SettingsPage::Users, SettingsPage::SignIn]);
        }
        admin.extend([
            SettingsPage::Prompt,
            SettingsPage::Models,
            SettingsPage::Privacy,
            SettingsPage::Keys,
        ]);
        groups.push(("Admin", admin));
    }
    let every: Vec<SettingsPage> = groups.iter().flat_map(|(_, pages)| pages.clone()).collect();
    let current = if every.contains(&page) {
        page
    } else {
        SettingsPage::General
    };

    rsx! {
        if !phone {
            aside { class: "sidebar settings-side",
                button { r#type: "button", class: "settings-back", onclick: move |_| on_close.call(()), Icon { d: icons::BACK } "Back to chats" }
                nav { class: "settings-nav", "aria-label": "Settings pages",
                    for (group, pages) in groups.clone() {
                        section { key: "{group}", "aria-label": "{group}",
                            h2 { "{group}" }
                            for item in pages {
                                button { r#type: "button", key: "{item.label()}", class: if current == item { "active" }, "aria-current": if current == item { "page" }, onclick: move |_| on_page_change.call(item), Icon { d: page_icon(item) } "{item.label()}" }
                            }
                        }
                    }
                }
            }
        }
        main { class: "main settings",
            if phone {
                header { class: "topbar",
                    h1 { class: "topbar-title", "Settings" }
                    button { r#type: "button", class: "icon-button", onclick: move |_| on_close.call(()), "aria-label": "Close settings", Icon { d: icons::CLOSE } }
                }
                select { class: "settings-select", "aria-label": "Settings page",
                    onchange: move |event| if let Some(item) = every.iter().find(|p| p.label() == event.value()) { on_page_change.call(*item); },
                    for (group, pages) in groups {
                        optgroup { key: "{group}", label: "{group}",
                            for item in pages { option { key: "{item.label()}", value: item.label(), selected: current == item, "{item.label()}" } }
                        }
                    }
                }
            }
            div { class: "settings-page", key: "{current.label()}",
                        if !phone { h1 { "{current.label()}" } }
                        match (current, user.clone()) {
                            (SettingsPage::General, account) => rsx! {
                                AppearanceSection {}
                                if account.is_some() {
                                    PromptEditor { title: "Custom instructions", path: "/v1/veilgate/auth/me/instructions", max_length: 4000, placeholder: "For example: I am a nurse in Taipei. Answer in Traditional Chinese and keep it short." }
                                    RedactionSettings { title: "Personal data to mask", path: "/v1/veilgate/privacy/redaction" }
                                }
                            },
                            (SettingsPage::Account, Some(account)) => rsx! { AccountPage { user: account, cropping, saving, avatar_error, on_user_change, on_sign_out, on_delete_account, deleting_account, delete_error: delete_error.clone() } },
                            (SettingsPage::Tools, _) => rsx! { ToolsPage { can_share: can_manage } },
                            (SettingsPage::Users, _) => rsx! { UsersPage { current_user_id: user.as_ref().map(|u| u.id.clone()) } },
                            (SettingsPage::SignIn, _) => rsx! { SignInPage {} },
                            (SettingsPage::Prompt, _) => rsx! {
                                PromptEditor { first: true, title: "For every chat", path: "/v1/veilgate/system-prompt", max_length: 8000, placeholder: "For example: You are the assistant of Acme Clinic. Answer in Traditional Chinese and never give a diagnosis." }
                            },
                            (SettingsPage::Models, _) if phone => rsx! { p { class: "settings-note", "Models are set up on a wider screen. Open this page on a computer, or make the window wider." } },
                            (SettingsPage::Models, _) => rsx! {
                                ModelsPage { on_saved: move |_| on_models_saved.call(()) }
                                PricingPage {}
                            },
                            (SettingsPage::Privacy, _) => rsx! { PrivacyPage {} },
                            (SettingsPage::Keys, _) => rsx! { ApiKeysPage {} },
                            _ => rsx! {},
                        }
                    }
        }
        if let Some(url) = cropping() {
            AvatarCropper {
                source: url.clone(),
                output_size: AVATAR_SIZE,
                saving: saving(),
                save_error: avatar_error(),
                on_cancel: {
                    let mut cropping = cropping;
                    let mut avatar_error = avatar_error;
                    move |_| { revoke_object_url(&url); cropping.set(None); avatar_error.set(String::new()); }
                },
                on_save: {
                    let mut saving = saving;
                    let mut avatar_error = avatar_error;
                    let mut cropping = cropping;
                    move |image: String| {
                        saving.set(true);
                        avatar_error.set(String::new());
                        spawn(async move {
                            match api::call_json::<User>("PUT", "/v1/veilgate/auth/me/avatar", Some(json!({"image": image}))).await {
                                Ok(next) => {
                                    on_user_change.call(next);
                                    if let Some(u) = cropping.peek().clone() { revoke_object_url(&u); }
                                    cropping.set(None);
                                }
                                Err(e) => avatar_error.set(e),
                            }
                            saving.set(false);
                        });
                    }
                },
            }
        }
    }
}
