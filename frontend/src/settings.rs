//! The settings. On a wide screen the pages are listed beside the one that is
//! open. On a phone the list comes first.

use std::{cell::Cell, rc::Rc};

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
use crate::motion::leave;
use crate::pages::Pages;
use crate::pricing_page::PricingPage;
use crate::privacy_page::PrivacyPage;
use crate::rows::{Group, Row};
use crate::theme::{self, Theme};
use crate::tools_page::ToolsPage;
use crate::types::SettingsPage;
use crate::users_page::{SignInPage, UsersPage};
use crate::util::{document, revoke_object_url};
use crate::widgets::{PromptEditor, RedactionSettings};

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

/// The list of pages on a phone.
#[component]
fn Index(
    user: Option<User>,
    groups: Vec<(&'static str, Vec<SettingsPage>)>,
    on_open: EventHandler<SettingsPage>,
) -> Element {
    rsx! {
        if let Some(user) = user {
            Group {
                button { r#type: "button", class: "row link", onclick: move |_| on_open.call(SettingsPage::Account),
                    Avatar { user: user.clone() }
                    span { class: "row-text", b { "{user.username}" } }
                    Icon { d: icons::CHEVRON }
                }
            }
        }
        for (title, pages) in groups {
            Group { key: "{title}", title: if title == "Admin" { title } else { "" },
                for page in pages.into_iter().filter(|p| *p != SettingsPage::Account) {
                    button { r#type: "button", key: "{page.label()}", class: "row link", onclick: move |_| on_open.call(page),
                        Icon { d: page_icon(page) }
                        span { class: "row-text", b { "{page.label()}" } }
                        Icon { d: icons::CHEVRON }
                    }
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
    // One page goes as the next one comes, and the list of pages comes back
    // from the other side.
    let before = use_hook(|| Rc::new(Cell::new(None::<SettingsPage>)));
    let left = before
        .replace(Some(current))
        .filter(|page| *page != current);
    let mut back = use_hook(|| CopyValue::new(false));
    if left.is_some() {
        back.set(at_index);
        if let Ok(Some(page)) = document().query_selector(".settings .settings-page") {
            leave(&page, if at_index { "to-right" } else { "" });
        }
    }
    let back = back();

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
            // Its key only counts in a list, and a new page has to start anew.
            for current in [current] {
                div { class: "settings-page", class: if back { "back" }, key: "{current.label()}",
                    if !phone { h1 { "{current.label()}" } }
                    match (current, user.clone()) {
                        (SettingsPage::Index, account) => rsx! { Index { user: account, groups: groups.clone(), on_open: move |item| pages.go(item) } },
                        (SettingsPage::General, account) => rsx! {
                            Group { ThemeRow {} }
                            if account.is_some() {
                                PromptEditor { title: "Custom instructions", path: "/v1/veilgate/auth/me/instructions", max_length: 4000, placeholder: "I am a nurse in Taipei. Keep answers short." }
                                RedactionSettings { title: "Personal data to mask", path: "/v1/veilgate/privacy/redaction" }
                            }
                        },
                        (SettingsPage::Account, Some(account)) => rsx! { AccountPage { user: account, cropping, saving, avatar_error, on_user_change, on_sign_out, on_delete_account, deleting_account, delete_error: delete_error.clone() } },
                        (SettingsPage::Tools, _) => rsx! { ToolsPage { can_share: can_manage } },
                        (SettingsPage::Users, _) => rsx! { UsersPage { current_user_id: user.as_ref().map(|u| u.id.clone()) } },
                        (SettingsPage::SignIn, _) => rsx! { SignInPage {} },
                        (SettingsPage::Prompt, _) => rsx! {
                            PromptEditor { label: "System prompt", path: "/v1/veilgate/system-prompt", max_length: 8000, rows: 8, placeholder: "You are the assistant of Acme Clinic. Never give a diagnosis." }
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
