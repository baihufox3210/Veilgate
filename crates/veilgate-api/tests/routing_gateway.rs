mod common;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use common::{FakeAnalyzer, FakeProvider, analysis, blank_env, run};
use serde_json::json;
use veilgate_config::routing::RoutingConfig;
use veilgate_config::settings::{AnalysisMode, Settings};
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_privacy::schemas::RequestAnalysis;
use veilgate_providers::Provider;
use veilgate_services::gateway::{ChatRequest, GatewayParts, GatewayService};

fn config() -> RoutingConfig {
    RoutingConfig::from_value(json!({
        "providers": [
            {"name": "ollama", "locality": "local", "models": [{"id": "qwen"}]},
            {"name": "gemini", "locality": "cloud", "api_key": "k",
             "models": [{"id": "flash", "output_cost_per_million": 2.5}, {"id": "pro"}]},
        ],
        "defaults": {"local": {"provider": "ollama"}, "cloud": {"provider": "gemini"}},
        "analysis": {"provider": "ollama"},
        "privacy": {"never_cloud": ["taiwan_id"]},
    }))
    .unwrap()
}

fn user(text: &str) -> ChatRequest {
    ChatRequest::new(vec![ChatMessage::text("user", text)])
}

#[test]
fn gateway_uses_routing_config_with_several_models() {
    run(async {
        let ollama = FakeProvider::new();
        let gemini = FakeProvider::new();
        let found = analysis(false);
        let mut providers: HashMap<String, Arc<dyn Provider>> = HashMap::new();
        providers.insert("ollama".into(), ollama.clone());
        providers.insert("gemini".into(), gemini.clone());
        let service = GatewayService::new(GatewayParts {
            settings: Settings {
                analysis_mode: AnalysisMode::Llm,
                ..Settings::default()
            },
            local_provider: ollama.clone(),
            cloud_provider: None,
            analyzer: FakeAnalyzer::new(found),
            routing: Some(config()),
            providers: Some(providers),
            usage_store: None,
        })
        .await;

        let mut request = user("fix bug");
        request.model = Some("pro".into());
        let response = service.chat(request, None, None).await.unwrap();

        assert_eq!(gemini.calls()[0].model, "pro");
        assert_eq!(response.provider, Locality::Cloud);
        assert_eq!(response.routing.provider_name, "gemini");
        assert!(response.routing.rule.is_none());
        assert!(ollama.calls().is_empty());
    });
}

#[test]
fn providers_without_api_keys_are_disabled() {
    run(async {
        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../routing.example.yaml")
            .to_string_lossy()
            .into_owned();
        if std::env::var("GEMINI_API_KEY").is_ok() {
            return;
        }

        let env = blank_env(|s| s.routing_config = example.clone()).await;
        let service = env.state.gateway().await.unwrap();
        assert!(service.engine().is_available("ollama"));
        assert!(!service.engine().is_available("gemini"));
        assert!(service.engine().default_route(Locality::Cloud).is_none());

        let text = std::fs::read_to_string(&example)
            .unwrap()
            .replace("GEMINI_API_KEY", "PATH");
        let path = std::env::temp_dir().join("veilgate-routing-with-key.yaml");
        std::fs::write(&path, text).unwrap();
        let env = blank_env(|s| s.routing_config = path.to_string_lossy().into_owned()).await;
        let service = env.state.gateway().await.unwrap();
        assert!(service.engine().is_available("ollama"));
        assert!(service.engine().is_available("gemini"));
        assert!(service.engine().default_route(Locality::Cloud).is_some());
        let _ = std::fs::remove_file(path);
    });
}

#[test]
fn unredactable_personal_data_is_refused_without_a_local_model() {
    run(async {
        let found = RequestAnalysis {
            contains_personal_data: true,
            personal_data_types: vec!["name".into()],
            personal_data_values: vec![],
            semantic_intent: None,
            usage: None,
        };
        let cloud = FakeProvider::new();
        let mut providers: HashMap<String, Arc<dyn Provider>> = HashMap::new();
        providers.insert("gemini".into(), cloud.clone());
        let service = GatewayService::new(GatewayParts {
            settings: Settings {
                analysis_mode: AnalysisMode::Llm,
                ..Settings::default()
            },
            local_provider: FakeProvider::new(),
            cloud_provider: None,
            analyzer: FakeAnalyzer::new(found),
            routing: Some(config()),
            providers: Some(providers),
            usage_store: None,
        })
        .await;

        let mut request = user("Explain the ticket.");
        request.provider_selection = veilgate_routing::Selection::Cloud;
        let err = service
            .chat(request, None, None)
            .await
            .unwrap_err();

        assert!(
            err.to_string().contains("could not be safely redacted"),
            "{err}"
        );
        assert!(cloud.calls().is_empty());
    });
}
