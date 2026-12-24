//! The settings. On a wide screen the pages are listed beside the one that is
//! open. On a phone the list comes first and says how each page stands, so
//! most questions are answered without opening one.

use dioxus::prelude::*;
use serde_json::{json, Value};

use crate::account_page::AccountPage;
use crate::api::{self, User};
use crate::common::{Avatar, Icon};
use crate::cropper::AvatarCropper;
use crate::device::use_phone;
use crate::icons;
use crate::keys_page::ApiKeysPage;
use crate::models_page::ModelsPage;
use crate::pages::Pages;
use crate::pricing_page::PricingPage;
use crate::privacy_page::PrivacyPage;
use crate::rows::{Group, Row};
use crate::theme::{self, Theme};
use crate::tools_page::ToolsPage;
use crate::types::SettingsPage;
use crate::users_page::{SignInPage, UsersPage};
use crate::util::revoke_object_url;
use crate::widgets::{usd, PromptEditor, RedactionSettings};

const AVATAR_SIZE: u32 = 160;

fn page_icon(page: SettingsPage) -> &'static str {
    match page {
        SettingsPage::Index | SettingsPage::General => icons::GEAR,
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

/// One text out of every object in a list.
fn each(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item[key].as_str())
        .filter(|text| !text.is_empty())
        .map(String::from)
        .collect()
}

fn or_none(names: Vec<String>, none: &str) -> String {
    if names.is_empty() {
        none.to_string()
    } else {
        names.join(", ")
    }
}

fn models_line(config: &Value) -> String {
    let name = |model: &Value| {
        ["alias", "model"]
            .iter()
            .filter_map(|key| model[*key].as_str())
            .find(|text| !text.is_empty())
            .map(String::from)
    };
    let cloud = config["cloud_enabled"].as_bool().unwrap_or(false);
    let extras = config["extra"].as_array().into_iter().flatten();
    let names = [
        name(&config["local"]),
        name(&config["cloud"]).filter(|_| cloud),
    ];
    or_none(
        names
            .into_iter()
            .chain(extras.map(name))
            .flatten()
            .collect(),
        "Not set up",
    )
}

fn sign_in_line(open: bool, sso: &Value) -> String {
    let ways = match (sso["enabled"].as_bool(), sso["provider"].as_str()) {
        (Some(true), Some("google")) => "Password and Google",
        (Some(true), _) => "Password and single sign-on",
        _ => "Password",
    };
    let door = if open {
        "anyone can sign up"
    } else {
        "closed to new people"
    };
    format!("{ways}, {door}")
}

/// How a page stands, in one line.
async fn standing(page: SettingsPage, signed_in: bool) -> Result<String, String> {
    let get = |path: &'static str| api::load::<Value>(path);
    Ok(match page {
        SettingsPage::General => {
            let theme = format!("{} theme", theme::load().label());
            if !signed_in {
                return Ok(theme);
            }
            let body = get("/v1/veilgate/privacy/redaction").await?;
            let count = |key: &str| body[key].as_array().map_or(0, Vec::len);
            let (all, off) = (count("types"), count("off"));
            if off == 0 {
                format!("{theme}, all personal data masked")
            } else {
                format!("{theme}, {} of {all} kinds of data masked", all - off)
            }
        }
        SettingsPage::Tools => {
            let body = get("/v1/veilgate/tools").await?;
            if body["enabled"] == json!(false) {
                return Ok("Turned off".into());
            }
            let names = ["agents", "tools", "mcp", "builtin"]
                .iter()
                .flat_map(|kind| each(&body[*kind], "name"))
                .collect();
            or_none(names, "None")
        }
        SettingsPage::Users => {
            let body = get("/v1/veilgate/users").await?;
            let people = body["data"].as_array().cloned().unwrap_or_default();
            let cost = people
                .iter()
                .filter_map(|p| p["month_cost_usd"].as_f64())
                .sum();
            let word = if people.len() == 1 {
                "person"
            } else {
                "people"
            };
            format!("{} {word}, {} this month", people.len(), usd(cost))
        }
        SettingsPage::SignIn => {
            let settings = get("/v1/veilgate/settings").await?;
            let sso = get("/v1/veilgate/sso").await?;
            sign_in_line(
                settings["allow_registration"].as_bool().unwrap_or(false),
                &sso,
            )
        }
        SettingsPage::Prompt => {
            let body = get("/v1/veilgate/system-prompt").await?;
            let text = body["text"].as_str().unwrap_or("").trim().to_string();
            or_none(
                Some(text).filter(|t| !t.is_empty()).into_iter().collect(),
                "None",
            )
        }
        SettingsPage::Models => models_line(&get("/v1/veilgate/models").await?["config"]),
        SettingsPage::Privacy => {
            let body = get("/v1/veilgate/privacy").await?;
            let count = body["rules"].as_array().map_or(0, Vec::len);
            match count {
                0 => "No terms of your own".into(),
                _ => or_none(each(&body["rules"], "name"), "Your own terms"),
            }
        }
        SettingsPage::Keys => {
            let body = get("/v1/veilgate/keys").await?;
            let active = body["data"].as_array().into_iter().flatten();
            let active: Vec<Value> = active
                .filter(|k| k["revoked_at"].is_null())
                .cloned()
                .collect();
            or_none(each(&json!(active), "name"), "None yet")
        }
        SettingsPage::Index | SettingsPage::Account => String::new(),
    })
}

#[component]
fn PageRow(page: SettingsPage, signed_in: bool, on_open: EventHandler<SettingsPage>) -> Element {
    let mut line = use_signal(String::new);
    use_hook(move || {
        spawn(async move { line.set(standing(page, signed_in).await.unwrap_or_default()) });
    });
    rsx! {
        button { r#type: "button", class: "row link", onclick: move |_| on_open.call(page),
            Icon { d: page_icon(page) }
            span { class: "row-text", b { "{page.label()}" } small { "{line}" } }
            Icon { d: icons::CHEVRON }
        }
    }
}

/// The list of pages on a phone.
#[component]
fn Index(
    user: Option<User>,
    groups: Vec<(&'static str, Vec<SettingsPage>)>,
    on_open: EventHandler<SettingsPage>,
) -> Element {
    let signed_in = user.is_some();
    rsx! {
        if let Some(user) = user {
            Group {
                button { r#type: "button", class: "row link", onclick: move |_| on_open.call(SettingsPage::Account),
                    Avatar { user: user.clone() }
                    span { class: "row-text", b { "{user.username}" } small { if user.is_admin { "Administrator" } else { "Member" } } }
                    Icon { d: icons::CHEVRON }
                }
            }
        }
        for (title, pages) in groups {
            Group { key: "{title}", title: if title == "Admin" { title } else { "" },
                for page in pages.into_iter().filter(|p| *p != SettingsPage::Account) {
                    PageRow { key: "{page.label()}", page, signed_in, on_open }
                }
            }
        }
    }
}

#[component]
fn ThemeRow() -> Element {
    let mut current = use_signal(theme::load);
    rsx! {
        Row { label: "Theme",
            div { class: "segmented", role: "radiogroup", "aria-label": "Theme",
                for value in [Theme::System, Theme::Light, Theme::Dark] {
                    button { r#type: "button", key: "{value.label()}", role: "radio", "aria-checked": "{current() == value}", class: if current() == value { "selected" },
                        onclick: move |_| { theme::apply(value); current.set(value); }, "{value.label()}" }
                }
            }
        }
    }
}

#[component]
pub fn Settings(
    user: Option<User>,
    page: SettingsPage,
    pages: Pages,
    on_user_change: EventHandler<User>,
    on_sign_out: EventHandler<()>,
    on_delete_account: EventHandler<Value>,
    deleting_account: bool,
    delete_error: String,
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
    let known = groups.iter().any(|(_, list)| list.contains(&page));
    let current = match page {
        SettingsPage::Index if phone => SettingsPage::Index,
        _ if known => page,
        _ => SettingsPage::General,
    };
    let at_index = current == SettingsPage::Index;

    rsx! {
        if !phone {
            aside { class: "sidebar settings-side",
                button { r#type: "button", class: "settings-back", onclick: move |_| pages.close(), Icon { d: icons::BACK } "Back to chats" }
                nav { class: "settings-nav", "aria-label": "Settings pages",
                    for (group, list) in groups.clone() {
                        section { key: "{group}", "aria-label": "{group}",
                            h2 { "{group}" }
                            for item in list {
                                button { r#type: "button", key: "{item.label()}", class: if current == item { "active" }, "aria-current": if current == item { "page" }, onclick: move |_| pages.go(item), Icon { d: page_icon(item) } "{item.label()}" }
                            }
                        }
                    }
                }
            }
        }
        main { class: "main settings",
            if phone {
                header { class: "topbar",
                    if at_index {
                        span { class: "icon-button", "aria-hidden": "true" }
                    } else {
                        button { r#type: "button", class: "icon-button", onclick: move |_| pages.up(), "aria-label": "All settings", Icon { d: icons::BACK } }
                    }
                    h1 { class: "topbar-title", "{current.label()}" }
                    button { r#type: "button", class: "icon-button", onclick: move |_| pages.close(), "aria-label": "Close settings", Icon { d: icons::CLOSE } }
                }
            }
            div { class: "settings-page", key: "{current.label()}",
                if !phone { h1 { "{current.label()}" } }
                match (current, user.clone()) {
                    (SettingsPage::Index, account) => rsx! { Index { user: account, groups, on_open: move |item| pages.go(item) } },
                    (SettingsPage::General, account) => rsx! {
                        Group { ThemeRow {} }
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
                        PromptEditor { title: "For every chat", path: "/v1/veilgate/system-prompt", max_length: 8000, rows: 8, placeholder: "For example: You are the assistant of Acme Clinic. Answer in Traditional Chinese and never give a diagnosis." }
                    },
                    (SettingsPage::Models, _) => rsx! {
                        ModelsPage { on_saved: move |()| on_models_saved.call(()) }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_are_named_by_what_people_see() {
        let mut config = json!({
            "local": {"model": "qwen2.5:7b", "alias": "House model"},
            "cloud": {"model": "gemini-2.5-flash", "alias": ""},
            "cloud_enabled": false,
            "extra": [{"model": "coder", "alias": ""}],
        });
        assert_eq!(models_line(&config), "House model, coder");
        config["cloud_enabled"] = json!(true);
        assert_eq!(models_line(&config), "House model, gemini-2.5-flash, coder");
        assert_eq!(models_line(&json!({})), "Not set up");
    }

    #[test]
    fn sign_in_says_how_and_who() {
        let off = json!({"enabled": false, "provider": "google"});
        assert_eq!(sign_in_line(true, &off), "Password, anyone can sign up");
        let google = json!({"enabled": true, "provider": "google"});
        assert_eq!(
            sign_in_line(false, &google),
            "Password and Google, closed to new people"
        );
    }
}
