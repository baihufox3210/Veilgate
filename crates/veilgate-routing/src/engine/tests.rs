use std::collections::HashSet;

use serde_json::json;
use veilgate_config::RoutingConfig;
use veilgate_core::GatewayError;
use veilgate_core::model::Locality;
use veilgate_privacy::schemas::RequestAnalysis;

use super::*;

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

fn analysis() -> RequestAnalysis {
    RequestAnalysis {
        contains_personal_data: false,
        personal_data_types: vec![],
        personal_data_values: vec![],
        semantic_intent: None,
        usage: None,
    }
}

#[test]
fn never_cloud_overrides_explicit_cloud_and_model_choices() {
    let engine = RuleEngine::new(config());
    let mut sensitive = analysis();
    sensitive.contains_personal_data = true;
    sensitive.personal_data_types = vec!["taiwan_id".into()];
    for (selection, model) in [(Selection::Auto, Some("pro")), (Selection::Cloud, None)] {
        let route = engine.decide(&sensitive, selection, model).unwrap();
        assert_eq!(route.locality(), Locality::Local);
        assert_eq!(route.rule.as_deref(), Some("privacy.never_cloud"));
        assert!(route.reason.contains("taiwan_id"));
    }
}

#[test]
fn pinned_model_and_unknown_model_override() {
    let engine = RuleEngine::new(config());
    let pinned = engine
        .decide(&analysis(), Selection::Auto, Some("pro"))
        .unwrap();
    assert_eq!(
        (pinned.provider.name.as_str(), pinned.model.id.as_str()),
        ("gemini", "pro")
    );
    let error = engine
        .decide(&analysis(), Selection::Auto, Some("custom-tag"))
        .unwrap_err();
    assert!(matches!(error, GatewayError::ModelNotFound(_)));
}

#[test]
fn unavailable_providers_are_skipped() {
    let engine = RuleEngine::with_available(config(), HashSet::from(["ollama".to_string()]));
    assert_eq!(
        engine
            .decide(&analysis(), Selection::Auto, None)
            .unwrap()
            .provider
            .name,
        "ollama"
    );
    assert!(engine.default_route(Locality::Cloud).is_none());
    assert_eq!(engine.models(), ["qwen"]);
    let error = engine
        .decide(&analysis(), Selection::Cloud, None)
        .unwrap_err();
    assert!(matches!(error, GatewayError::ProviderUnavailable(_)));
}

#[test]
fn conditions_and_labels() {
    let engine = RuleEngine::new(config());
    let local = engine
        .decide(&analysis(), Selection::Local, None)
        .unwrap();
    assert_eq!(local.reason, "Local model selected manually.");
    let cloud = engine
        .decide(&analysis(), Selection::Cloud, None)
        .unwrap();
    assert_eq!(cloud.reason, "Cloud model selected manually.");
    assert_eq!(
        engine
            .decide(&analysis(), Selection::Auto, Some("qwen"))
            .unwrap()
            .reason,
        "Model qwen requested."
    );
    assert_eq!(engine.models(), ["qwen", "flash", "pro"]);
}
