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

fn names(engine: &RuleEngine) -> Vec<String> {
    engine.models().into_iter().map(|r| r.model.id).collect()
}

fn several() -> RuleEngine {
    RuleEngine::new(
        RoutingConfig::from_value(json!({
            "providers": [
                {"name": "laptop", "locality": "local", "models": [{"id": "small"}]},
                {"name": "server", "locality": "local", "models": [{"id": "large"}]},
                {"name": "gemini", "locality": "cloud", "api_key": "k", "models": [{"id": "flash"}]},
                {"name": "openai", "locality": "cloud", "api_key": "k", "models": [{"id": "gpt"}, {"id": "small"}]},
            ],
            "defaults": {
                "local": [{"provider": "laptop"}, {"provider": "server"}],
                "cloud": [{"provider": "gemini"}, {"provider": "openai"}],
            },
            "analysis": {"provider": "laptop"},
        }))
        .unwrap(),
    )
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
    assert_eq!(names(&engine), ["qwen"]);
    let error = engine
        .decide(&analysis(), Selection::Cloud, None)
        .unwrap_err();
    assert!(matches!(error, GatewayError::ProviderUnavailable(_)));
}

#[test]
fn conditions_and_labels() {
    let engine = RuleEngine::new(config());
    let local = engine.decide(&analysis(), Selection::Local, None).unwrap();
    assert_eq!(local.reason, "Local model selected manually.");
    let cloud = engine.decide(&analysis(), Selection::Cloud, None).unwrap();
    assert_eq!(cloud.reason, "Cloud model selected manually.");
    assert_eq!(
        engine
            .decide(&analysis(), Selection::Auto, Some("qwen"))
            .unwrap()
            .reason,
        "Model qwen requested."
    );
    assert_eq!(names(&engine), ["qwen", "flash", "pro"]);
}

#[test]
fn every_model_of_a_side_can_stand_in_for_another() {
    let engine = several();
    let instead = |selection, model: Option<&str>, to_local| {
        let route = engine.decide(&analysis(), selection, model).unwrap();
        engine
            .substitutes(&route, selection, model, to_local)
            .into_iter()
            .map(|r| r.model.id)
            .collect::<Vec<_>>()
    };
    // What is on this machine is never sent out instead.
    assert_eq!(instead(Selection::Auto, None, true), ["large"]);
    assert_eq!(instead(Selection::Local, None, true), ["large"]);
    assert_eq!(instead(Selection::Cloud, None, true), ["gpt"]);
    assert!(instead(Selection::Auto, Some("flash"), true).is_empty());

    let cloud = engine.default_route(Locality::Cloud).unwrap();
    let from_cloud = |to_local| {
        engine
            .substitutes(&cloud, Selection::Auto, None, to_local)
            .into_iter()
            .map(|r| r.model.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(from_cloud(true), ["gpt", "small", "large"]);
    assert_eq!(from_cloud(false), ["gpt"]);
}

#[test]
fn the_side_that_is_asked_for_decides_which_model_a_name_means() {
    let engine = several();
    let provider = |selection| {
        engine
            .decide(&analysis(), selection, Some("small"))
            .map(|r| r.provider.name)
    };
    assert_eq!(provider(Selection::Auto).unwrap(), "laptop");
    assert_eq!(provider(Selection::Local).unwrap(), "laptop");
    assert_eq!(provider(Selection::Cloud).unwrap(), "openai");
    let elsewhere = engine.decide(&analysis(), Selection::Local, Some("gpt"));
    assert!(matches!(elsewhere, Err(GatewayError::ModelNotFound(_))));
}

#[test]
fn a_model_without_a_working_provider_is_not_replaced_in_silence() {
    let engine = RuleEngine::with_available(config(), HashSet::from(["ollama".to_string()]));
    let error = engine
        .decide(&analysis(), Selection::Auto, Some("pro"))
        .unwrap_err();
    assert!(matches!(error, GatewayError::ProviderUnavailable(_)));
}
