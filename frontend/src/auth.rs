use dioxus::prelude::*;
use serde_json::json;

use crate::api::{self, AuthStatus, Session};
use crate::common::Front;

const GOOGLE_LOGO: &str = r##"<path fill="#EA4335" d="M24 9.5c3.54 0 6.71 1.22 9.21 3.6l6.85-6.85C35.9 2.38 30.47 0 24 0 14.62 0 6.51 5.38 2.56 13.22l7.98 6.19C12.43 13.72 17.74 9.5 24 9.5z"/><path fill="#4285F4" d="M46.98 24.55c0-1.57-.15-3.09-.38-4.55H24v9.02h12.94c-.58 2.96-2.26 5.48-4.78 7.18l7.73 6c4.51-4.18 7.09-10.36 7.09-17.65z"/><path fill="#FBBC05" d="M10.53 28.59c-.48-1.45-.76-2.99-.76-4.59s.27-3.14.76-4.59l-7.98-6.19C.92 16.46 0 20.12 0 24c0 3.88.92 7.54 2.56 10.78l7.97-6.19z"/><path fill="#34A853" d="M24 48c6.48 0 11.93-2.13 15.89-5.81l-7.73-6c-2.15 1.45-4.92 2.3-8.16 2.3-6.26 0-11.57-4.22-13.47-9.91l-7.98 6.19C6.51 42.62 14.62 48 24 48z"/>"##;

fn valid_username(name: &str) -> bool {
    (3..=32).contains(&name.chars().count())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

#[component]
pub fn AuthScreen(
    status: AuthStatus,
    on_signed_in: EventHandler<Session>,
    #[props(default)] initial_error: String,
) -> Element {
    let first_account = !status.has_users;
    let mut registering = use_signal(move || first_account);
    let mut username = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut confirm = use_signal(String::new);
    let mut error = use_signal(move || initial_error.clone());
    let mut working = use_signal(|| false);

    let mut switch_mode = move |register: bool| {
        registering.set(register);
        error.set(String::new());
        password.set(String::new());
        confirm.set(String::new());
    };

    let submit = move |event: Event<FormData>| {
        event.prevent_default();
        if working() {
            return;
        }
        let register = registering();
        if register {
            if !valid_username(&username()) {
                error
                    .set("Usernames use 3–32 letters, digits, dots, dashes or underscores.".into());
                return;
            }
            if password().chars().count() < 8 {
                error.set("Use a password of at least 8 characters.".into());
                return;
            }
            if password() != confirm() {
                error.set("The passwords do not match.".into());
                return;
            }
        }
        working.set(true);
        error.set(String::new());
        spawn(async move {
            let body = json!({"username": username().trim(), "password": password()});
            let path = format!(
                "/v1/veilgate/auth/{}",
                if register { "register" } else { "login" }
            );
            match api::send("POST", &path, Some(body.to_string()), None).await {
                Ok(reply) if reply.ok() => match reply.json::<Session>() {
                    Ok(session) => on_signed_in.call(session),
                    Err(e) => error.set(e),
                },
                Ok(reply) => error.set(reply.error()),
                Err(e) => error.set(e),
            }
            working.set(false);
        });
    };

    let registering_now = registering();
    let title = if first_account {
        "Create the administrator account"
    } else if registering_now {
        "Create an account"
    } else {
        "Sign in"
    };
    let intro = if first_account {
        "It manages the models, the API keys and the other accounts."
    } else {
        ""
    };

    rsx! {
        Front {
                h1 { "{title}" }
                if !intro.is_empty() { p { "{intro}" } }
                if let Some(sso) = status.sso.clone() {
                    button { r#type: "button", class: "button sso-button", onclick: move |_| api::start_sso(None),
                        if sso.provider.as_deref() == Some("google") {
                            svg { class: "sso-logo", view_box: "0 0 48 48", "aria-hidden": "true", dangerous_inner_html: GOOGLE_LOGO }
                        }
                        "{sso.label}"
                    }
                    div { class: "auth-divider", span { "or use a username" } }
                }
                form { class: "auth-form", onsubmit: submit,
                    label { "Username"
                        input { value: "{username}", oninput: move |e| username.set(e.value()), autocomplete: "username", autocapitalize: "none", spellcheck: "false", maxlength: "32", required: true, autofocus: true }
                    }
                    label { "Password"
                        input { r#type: "password", value: "{password}", placeholder: if registering_now { "At least 8 characters" }, oninput: move |e| password.set(e.value()), autocomplete: if registering_now { "new-password" } else { "current-password" }, maxlength: "128", required: true }
                    }
                    if registering_now {
                        label { "Confirm password"
                            input { r#type: "password", value: "{confirm}", oninput: move |e| confirm.set(e.value()), autocomplete: "new-password", maxlength: "128", required: true }
                        }
                    }
                    if !error().is_empty() {
                        div { class: "error-box", role: "alert", span { "{error}" } }
                    }
                    button { class: "button primary auth-submit", r#type: "submit", disabled: working(),
                        if working() { "Working…" } else if registering_now { "Create account" } else { "Sign in" }
                    }
                }
                if !status.registration_open {
                    small { class: "auth-hint", "To get an account, ask an administrator." }
                } else if !first_account {
                    button { r#type: "button", class: "text-action auth-switch", onclick: move |_| switch_mode(!registering_now),
                        if registering_now { "Sign in instead" } else { "Create an account" }
                    }
                }
        }
    }
}
