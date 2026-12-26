mod common;

use std::sync::Arc;

use async_trait::async_trait;
use common::*;
use futures_util::StreamExt;
use serde_json::json;
use veilgate_config::routing::RoutingConfig;
use veilgate_config::settings::{AnalysisMode, Settings};
use veilgate_core::error::GatewayError;
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_privacy::schemas::RequestAnalysis;
use veilgate_providers::{Provider, ProviderError};
use veilgate_routing::Selection;
use veilgate_services::analyzer::Analyzer;
use veilgate_services::gateway::{ChatRequest, GatewayParts, GatewayService};
use veilgate_store::Store;

const ASK: &str = "Extract the capital verbatim from this passage: The capital of France is Paris. Contact ann@example.com";
const CARD: &str = "Extract the capital verbatim from this passage: The capital is Paris. Card 4111 1111 1111 1111";

struct Setup {
    service: Arc<GatewayService>,
    local: Arc<FakeProvider>,
    dear: Arc<FakeProvider>,
    cheap: Arc<FakeProvider>,
    analyzer: Arc<FakeAnalyzer>,
}

struct BrokenAnalyzer;

#[async_trait]
impl Analyzer for BrokenAnalyzer {
    async fn analyze(&self, _user_input: &str) -> Result<RequestAnalysis, GatewayError> {
        Err(GatewayError::Unexpected("down".into()))
    }
}

async fn setup(local_answer: &str) -> Setup {
    setup_with(local_answer, None).await
}

async fn setup_with(local_answer: &str, broken: Option<Arc<dyn Analyzer>>) -> Setup {
    let routing = RoutingConfig::from_value(json!({
        "providers": [
            {"name": "home", "locality": "local", "api_key": "k", "models": [{"id": "small"}]},
            {"name": "dear", "locality": "cloud", "api_key": "k", "models": [{"id": "dear", "input_cost_per_million": 4.0, "output_cost_per_million": 20.0}]},
            {"name": "cheap", "locality": "cloud", "api_key": "k", "models": [{"id": "cheap", "input_cost_per_million": 0.1, "output_cost_per_million": 0.5}]},
        ],
        "defaults": {"local": {"provider": "home"}, "cloud": [{"provider": "dear"}, {"provider": "cheap"}]},
        "analysis": {"provider": "home"},
        "privacy": {"never_cloud": ["credit_card"]},
        "measured_auto": {"learn": true, "min_samples": 5, "min_quality": 0.7, "max_first_text_p95_ms": 5000},
    }))
    .unwrap();
    let local = FakeProvider::with(reply(local_answer));
    local.set_chunks(vec![text_chunk(local_answer), usage_chunk(1)]);
    let dear = FakeProvider::with(reply("dear"));
    let cheap = FakeProvider::with(reply("Paris"));
    cheap.set_chunks(vec![text_chunk("Paris"), usage_chunk(1)]);
    let analyzer = FakeAnalyzer::simple();
    let service = GatewayService::new(GatewayParts {
        settings: Settings {
            analysis_mode: AnalysisMode::Hybrid,
            ..Settings::default()
        },
        routing,
        providers: [("home", &local), ("dear", &dear), ("cheap", &cheap)]
            .into_iter()
            .map(|(name, p)| (name.to_string(), p.clone() as Arc<dyn Provider>))
            .collect(),
        analyzer: Some(broken.unwrap_or_else(|| analyzer.clone())),
        usage_store: Some(Store::memory().await.unwrap()),
    })
    .await;
    Setup {
        service,
        local,
        dear,
        cheap,
        analyzer,
    }
}

fn ask(selection: Selection, text: &str) -> ChatRequest {
    let mut request = ChatRequest::new(vec![ChatMessage::text("user", text)]);
    request.provider_selection = selection;
    request
}

#[test]
fn a_defective_local_answer_goes_to_the_cheapest_cloud_model_with_masked_text() {
    run(async {
        for defective in ["Lyon", "Not found", "  "] {
            let setup = setup(defective).await;
            let answer = setup
                .service
                .chat(ask(Selection::Auto, ASK), None, None)
                .await
                .unwrap();
            assert_eq!(answer.content, "Paris");
            assert_eq!(answer.provider, Locality::Cloud);
            assert_eq!(answer.routing.rule.as_deref(), Some("auto.answer_check"));
            assert_eq!(setup.local.calls().len(), 1);
            assert!(setup.dear.calls().is_empty());
            assert!(!setup.analyzer.inputs().is_empty());
            let sent = setup.cheap.messages(0).to_string();
            assert!(!sent.contains("ann@example.com"), "{sent}");
            let learned = setup.service.abilities("").await;
            assert_eq!(learned["cheap"], json!([]));
        }
    });
}

#[test]
fn a_sound_local_answer_stays_here() {
    run(async {
        let setup = setup("- Paris\n- France").await;
        let answer = setup
            .service
            .chat(ask(Selection::Auto, ASK), None, None)
            .await
            .unwrap();
        assert_eq!(answer.provider, Locality::Local);
        assert!(setup.cheap.calls().is_empty());
    });
}

#[test]
fn policy_and_an_explicit_local_choice_prevent_the_second_opinion() {
    run(async {
        for (selection, text) in [(Selection::Auto, CARD), (Selection::Local, ASK)] {
            let setup = setup("Lyon").await;
            if text == CARD {
                let mut found = analysis(true);
                found.personal_data_types = vec!["credit_card".into()];
                *setup.analyzer.analysis.lock().unwrap() = found;
            }
            let answer = setup
                .service
                .chat(ask(selection, text), None, None)
                .await
                .unwrap();
            assert_eq!(answer.content, "Lyon");
            assert!(setup.cheap.calls().is_empty() && setup.dear.calls().is_empty());
        }
    });
}

#[test]
fn the_local_answer_is_kept_when_the_cloud_fails() {
    run(async {
        for error in [
            ProviderError::Connection("down".into()),
            ProviderError::Status {
                status: 400,
                message: "credit balance is too low".into(),
                body: None,
            },
        ] {
            let setup = setup("Lyon").await;
            *setup.cheap.error.lock().unwrap() = Some(error);
            let answer = setup
                .service
                .chat(ask(Selection::Auto, ASK), None, None)
                .await
                .unwrap();
            assert_eq!(answer.content, "Lyon");
            assert_eq!(answer.provider, Locality::Local);
            assert_eq!(setup.local.calls().len(), 1);
        }
    });
}

#[test]
fn a_failed_check_keeps_the_request_here_and_still_answers() {
    run(async {
        let setup = setup_with("Lyon", Some(Arc::new(BrokenAnalyzer))).await;
        let answer = setup
            .service
            .chat(ask(Selection::Auto, ASK), None, None)
            .await
            .unwrap();
        assert_eq!(answer.content, "Lyon");
        assert!(setup.cheap.calls().is_empty() && setup.dear.calls().is_empty());
    });
}

#[test]
fn a_stream_shows_only_the_chosen_answer() {
    run(async {
        for (local, cloud_down, shown) in [
            ("Lyon", false, "Paris"),
            ("Lyon", true, "Lyon"),
            ("France", false, "France"),
        ] {
            let setup = setup(local).await;
            if cloud_down {
                *setup.cheap.error.lock().unwrap() = Some(ProviderError::Connection("down".into()));
            }
            let mut events = setup
                .service
                .events(ask(Selection::Auto, ASK), true, None, None);
            let mut text = String::new();
            while let Some(event) = events.next().await {
                let event = event.unwrap();
                if event.kind == "delta" {
                    text.push_str(event.data["content"].as_str().unwrap());
                }
            }
            assert_eq!(text, shown);
        }
    });
}
