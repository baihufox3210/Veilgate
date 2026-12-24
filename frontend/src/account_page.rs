//! The signed-in person: picture, ways to sign in, and leaving.

use dioxus::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::api::{self, AuthStatus, User};
use crate::common::{Avatar, Icon};
use crate::icons;
use crate::rows::{Drawer, Field, Foot, Group, Row};
use crate::util::{click_element, confirm, format_with, object_url, revoke_object_url};
use crate::widgets::{ErrorBox, Probe, Status};

#[derive(Clone, PartialEq, Deserialize)]
struct Me {
    created_at: f64,
    #[serde(default)]
    monthly_budget_usd: Option<f64>,
}

#[component]
fn SsoRow(user: User, on_user_change: EventHandler<User>) -> Element {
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

    let name = if google { "Google" } else { "Single sign-on" };
    let hint = if !user.sso {
        String::new()
    } else if !user.has_password {
        "Set a password before you unlink it.".to_string()
    } else {
        user.email.clone().unwrap_or_default()
    };
    rsx! {
        Row { label: name, hint,
            Probe { status: state() }
            if user.sso {
                button { r#type: "button", class: "button", onclick: unlink, disabled: working() || !user.has_password, "Unlink" }
            } else if sso().is_some() {
                button { r#type: "button", class: "button", onclick: link, disabled: working(), if working() { "Opening…" } else { "Link" } }
            }
        }
    }
}

#[component]
fn PasswordRow(has_password: bool, on_password_set: EventHandler<()>) -> Element {
    let mut open = use_signal(|| false);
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
        Drawer { title: "Password", value: if has_password { "Set" } else { "Not set" }, open: open(), on_toggle: move |()| open.toggle(),
            form { onsubmit: submit,
                if has_password {
                    Field { label: "Current password",
                        input { r#type: "password", value: "{current}", oninput: move |e| current.set(e.value()), autocomplete: "current-password", required: true }
                    }
                }
                Field { label: "New password", hint: "8 characters or more",
                    input { r#type: "password", value: "{next}", oninput: move |e| next.set(e.value()), autocomplete: "new-password", required: true }
                }
                Field { label: "New password again",
                    input { r#type: "password", value: "{confirm_password}", oninput: move |e| confirm_password.set(e.value()), autocomplete: "new-password", required: true }
                }
                Foot { status: state(),
                    button { class: "button primary", r#type: "submit", disabled: working(), if working() { "Saving…" } else if has_password { "Change password" } else { "Set password" } }
                }
            }
        }
    }
}

#[component]
pub fn AccountPage(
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
    let mut me = use_signal(|| None::<Me>);
    use_hook(move || {
        spawn(async move { me.set(api::load("/v1/veilgate/auth/me").await.ok()) });
    });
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
    let has_avatar = user.avatar.as_ref().is_some_and(|a| !a.is_empty());
    let delete_note = format!(
        "Your chats and usage records go with it. This cannot be undone.{}",
        if user.is_admin {
            " Without another administrator, the oldest account becomes one."
        } else {
            ""
        }
    );
    let confirm_label = if has_password {
        "Your password".to_string()
    } else {
        format!("Type {} to confirm", user.username)
    };

    rsx! {
        Group {
            div { class: "row profile",
                button { r#type: "button", class: "avatar-picker", onclick: move |_| click_element("avatar-file"), disabled: saving(), "aria-label": "Change profile picture", title: "Change profile picture",
                    Avatar { user: user.clone(), class: "large" }
                    span { class: "avatar-edit", "aria-hidden": "true", Icon { d: icons::EDIT } }
                }
                span { class: "row-text", b { "{user.username}" } small { "{role}" } }
                if has_avatar { button { r#type: "button", class: "button", onclick: move |_| save_avatar.call(None), disabled: saving(), "Remove picture" } }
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
            if let Some(email) = user.email.clone() { Row { label: "E-mail", span { "{email}" } } }
            if let Some(me) = me() {
                Row { label: "Member since", span { {format_with(me.created_at, "medium", None)} } }
                Row { label: "Monthly cloud budget", span { {me.monthly_budget_usd.map_or("No limit".to_string(), |b| format!("${b:.2}"))} } }
            }
        }
        if cropping().is_none() { ErrorBox { message: avatar_error() } }
        Group { title: "Signing in",
            SsoRow { user: user.clone(), on_user_change }
            PasswordRow { has_password: user.has_password, on_password_set: { let user = user.clone(); move |()| on_user_change.call(User { has_password: true, ..user.clone() }) } }
            Row { label: "This browser",
                button { class: "button", r#type: "button", onclick: move |_| on_sign_out.call(()), "Sign out" }
            }
        }
        Group {
            Drawer { title: "Delete account", hint: delete_note, open: deleting(), on_toggle: move |()| { deleting.toggle(); delete_password.set(String::new()); },
                form { onsubmit: delete_account,
                    Field { label: confirm_label,
                        input { r#type: if has_password { "password" } else { "text" }, value: "{delete_password}", autocomplete: "off", spellcheck: "false", autofocus: true, oninput: move |e| delete_password.set(e.value()) }
                    }
                    ErrorBox { message: delete_error }
                    Foot {
                        button { class: "button danger", r#type: "submit", disabled: saving() || deleting_account || delete_password().is_empty(), if deleting_account { "Deleting…" } else { "Delete permanently" } }
                    }
                }
            }
        }
    }
}
