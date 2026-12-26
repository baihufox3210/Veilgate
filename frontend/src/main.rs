mod account_page;
mod api;
mod app;
mod auth;
mod chat;
mod choice;
mod common;
mod composer;
mod cropper;
mod deletion;
mod device;
mod export;
mod icons;
mod keys_page;
mod markdown;
mod memory;
mod models_page;
mod motion;
mod overview;
mod pages;
mod pricing_page;
mod privacy_page;
mod request_log;
mod root;
mod route_panel;
mod rows;
mod selection;
mod settings;
mod share;
mod shared;
mod sidebar;
mod store;
mod theme;
mod thread;
mod tools_page;
mod types;
mod users_page;
mod util;
mod widgets;

use dioxus::prelude::*;
use wasm_bindgen::{closure::Closure, JsCast};

fn copy_code_blocks() {
    let handler = Closure::<dyn FnMut(web_sys::MouseEvent)>::new(|event: web_sys::MouseEvent| {
        let Some(target) = event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        else {
            return;
        };
        if !target.class_list().contains("copy-code") {
            return;
        }
        let Some(code) = target
            .closest(".code-block")
            .ok()
            .flatten()
            .and_then(|b| b.query_selector("pre").ok().flatten())
        else {
            return;
        };
        let text = code.text_content().unwrap_or_default();
        wasm_bindgen_futures::spawn_local(async move {
            if util::copy_text(&text).await {
                target.set_text_content(Some("Copied"));
                util::sleep(1500).await;
                target.set_text_content(Some("Copy"));
            }
        });
    });
    let _ = util::document()
        .add_event_listener_with_callback("click", handler.as_ref().unchecked_ref());
    handler.forget();
}

#[component]
fn Shell() -> Element {
    use_hook(copy_code_blocks);
    rsx! {
        root::Root {}
    }
}

fn main() {
    theme::apply(theme::load());
    dioxus::launch(Shell);
}
