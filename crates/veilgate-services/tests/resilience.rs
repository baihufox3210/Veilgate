mod common;

use std::sync::{Arc, Mutex};

use common::*;
use futures_util::StreamExt;
use veilgate_config::settings::OutputPiiAction;
use veilgate_core::error::GatewayError;
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_providers::ProviderError;
use veilgate_routing::Selection;
use veilgate_services::gateway::{ChatRequest, GatewayEvent, GatewayService};

fn connection_error() -> ProviderError {
    ProviderError::Connection("Connection error.".into())
}

fn status_error(code: u16) -> ProviderError {
    ProviderError::Status {
        status: code,
        message: "failed".into(),
        body: None,
    }
}

fn selected_request(selection: Selection, content: &str) -> ChatRequest {
    let mut request = ChatRequest::new(vec![ChatMessage::text("user", content)]);
    request.provider_selection = selection;
    request
}

async fn collect(
    service: &Arc<GatewayService>,
    request: ChatRequest,
) -> Vec<Result<GatewayEvent, GatewayError>> {
    service.events(request, true, None, None).collect().await
}

#[test]
fn cloud_outage_falls_back_to_local() {
    run(async {
        let local = FakeProvider::with(serde_json::json!({
            "model": "local-m",
            "choices": [{"message": {"content": "Hi [EMAIL_1]"}}],
        }));
        let cloud = FakeProvider::failing(connection_error());
        let rig = make_service(Options {
            analyzer: Some(FakeAnalyzer::new(analysis(true))),
            measured_intent: Some("explain"),
            local: Some(local.clone()),
            cloud: Some(cloud.clone()),
            ..Options::default()
        })
        .await;
        let response = rig
            .service
            .chat(
                selected_request(Selection::Auto, "Explain this for alex@example.com."),
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(response.provider, Locality::Local);
        assert_eq!(response.routing.fallback_from, Some(Locality::Cloud));
        assert!(response.routing.reason.contains("fell back"));
        assert_eq!(response.content, "Hi alex@example.com");
        let sent = local.messages(0);
        assert_eq!(
            sent.as_array().unwrap().last().unwrap()["content"],
            "Explain this for [EMAIL_1]."
        );
        assert_eq!(cloud.calls().len(), 1);
    });
}

#[test]
fn fallback_is_reported_as_an_event() {
    run(async {
        let local = FakeProvider::new();
        local.set_chunks(vec![text_chunk("ok")]);
        let rig = make_service(Options {
            measured_intent: Some("explain"),
            local: Some(local),
            cloud: Some(FakeProvider::failing(status_error(503))),
            ..Options::default()
        })
        .await;
        let events: Vec<GatewayEvent> = collect(
            &rig.service,
            selected_request(Selection::Auto, "Explain this."),
        )
        .await
        .into_iter()
        .map(|e| e.unwrap())
        .collect();
        let types: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
        let fallback = types.iter().position(|t| *t == "fallback").unwrap();
        assert!(fallback < types.iter().position(|t| *t == "delta").unwrap());
        assert_eq!(events[fallback].data["from"], "cloud");
        assert_eq!(events[fallback].data["to"], "local");
        assert_eq!(
            types.iter().filter(|t| **t == "generation_started").count(),
            2
        );
    });
}

#[test]
fn explicit_cloud_selection_does_not_fall_back() {
    run(async {
        let rig = make_service(Options {
            cloud: Some(FakeProvider::failing(connection_error())),
            ..Options::default()
        })
        .await;
        let error = rig
            .service
            .chat(selected_request(Selection::Cloud, "solve this"), None, None)
            .await
            .unwrap_err();
        assert!(matches!(error, GatewayError::ProviderOutage { .. }));
        assert!(rig.local.calls().is_empty());
    });
}

#[test]
fn rejected_requests_do_not_fall_back() {
    run(async {
        let rig = make_service(Options {
            measured_intent: Some("explain"),
            cloud: Some(FakeProvider::failing(status_error(400))),
            ..Options::default()
        })
        .await;
        let error = rig
            .service
            .chat(
                selected_request(Selection::Auto, "Explain this."),
                None,
                None,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&error, GatewayError::ProviderRequest { message, .. } if message.contains("Model provider request failed"))
        );
        assert!(rig.local.calls().is_empty());
    });
}

#[test]
fn fallback_to_local_can_be_disabled() {
    run(async {
        let rig = make_service(Options {
            measured_intent: Some("explain"),
            cloud: Some(FakeProvider::failing(connection_error())),
            tweak: Box::new(|s| s.fallback_to_local = false),
            ..Options::default()
        })
        .await;
        let error = rig
            .service
            .chat(
                selected_request(Selection::Auto, "Explain this."),
                None,
                None,
            )
            .await
            .unwrap_err();
        assert!(matches!(error, GatewayError::ProviderOutage { .. }));
        assert!(rig.local.calls().is_empty());
    });
}

#[test]
fn unmatched_local_failure_does_not_send_the_request_to_cloud() {
    run(async {
        let rig = make_service(Options {
            local: Some(FakeProvider::failing(connection_error())),
            measured_intent: Some("explain"),
            ..Options::default()
        })
        .await;
        let error = rig
            .service
            .chat(selected_request(Selection::Auto, "hello"), None, None)
            .await
            .unwrap_err();
        assert!(matches!(error, GatewayError::ProviderOutage { .. }));
        assert!(rig.cloud.calls().is_empty());
    });
}

#[test]
fn open_circuit_skips_the_provider_entirely() {
    run(async {
        let rig = make_service(Options {
            measured_intent: Some("explain"),
            cloud: Some(FakeProvider::failing(connection_error())),
            tweak: Box::new(|s| s.circuit_failure_threshold = 2),
            ..Options::default()
        })
        .await;
        for _ in 0..3 {
            rig.service
                .chat(
                    selected_request(Selection::Auto, "Explain this."),
                    None,
                    None,
                )
                .await
                .unwrap();
        }
        assert_eq!(rig.cloud.calls().len(), 2);
        assert_eq!(rig.local.calls().len(), 3);
        assert_eq!(
            rig.service.provider_status(),
            [
                ("cloud".to_string(), "open".to_string()),
                ("local".to_string(), "closed".to_string())
            ]
        );
    });
}

#[test]
fn open_circuit_without_fallback_reports_unavailable() {
    run(async {
        let rig = make_service(Options {
            cloud: Some(FakeProvider::failing(connection_error())),
            tweak: Box::new(|s| s.circuit_failure_threshold = 1),
            ..Options::default()
        })
        .await;
        let first = rig
            .service
            .chat(selected_request(Selection::Cloud, "solve this"), None, None)
            .await
            .unwrap_err();
        assert!(matches!(first, GatewayError::ProviderOutage { .. }));
        let second = rig
            .service
            .chat(selected_request(Selection::Cloud, "solve this"), None, None)
            .await
            .unwrap_err();
        assert!(
            matches!(&second, GatewayError::ProviderUnavailable(m) if m.contains("temporarily unavailable"))
        );
        assert_eq!(rig.cloud.calls().len(), 1);
    });
}

#[test]
fn no_fallback_after_text_reached_the_client() {
    run(async {
        let failing = Arc::new(FailsMidStream {
            text: "This part of the answer was already shown to the user. ".into(),
            calls: Mutex::new(0),
        });
        let rig = make_service(Options {
            measured_intent: Some("explain"),
            cloud_dyn: Some(failing),
            ..Options::default()
        })
        .await;
        let items = collect(
            &rig.service,
            selected_request(Selection::Auto, "Explain this."),
        )
        .await;
        let error = items.into_iter().find_map(|i| i.err()).expect("an error");
        assert!(matches!(error, GatewayError::ProviderOutage { .. }));
        assert!(rig.local.calls().is_empty());
    });
}

#[test]
fn text_held_back_by_the_output_guard_is_dropped_on_fallback() {
    run(async {
        let local = FakeProvider::new();
        local.set_chunks(vec![text_chunk("Local answer.")]);
        let failing = Arc::new(FailsMidStream {
            text: "partial ".into(),
            calls: Mutex::new(0),
        });
        let rig = make_service(Options {
            measured_intent: Some("explain"),
            local: Some(local),
            cloud_dyn: Some(failing),
            tweak: Box::new(|s| s.output_pii_action = OutputPiiAction::Redact),
            ..Options::default()
        })
        .await;
        let events: Vec<GatewayEvent> = collect(
            &rig.service,
            selected_request(Selection::Auto, "Explain this."),
        )
        .await
        .into_iter()
        .map(|e| e.unwrap())
        .collect();
        let deltas: String = events
            .iter()
            .filter(|e| e.kind == "delta")
            .map(|e| e.data["content"].as_str().unwrap())
            .collect();
        assert_eq!(deltas, "Local answer.");
        assert_eq!(
            events.last().unwrap().response.as_ref().unwrap().content,
            "Local answer."
        );
    });
}
