use serde_json::json;
use veilgate_config::Settings;
use veilgate_core::model::Locality;
use veilgate_store::repo::model_config::{
    StoredAnalysisMode, StoredModels, from_settings, public_view, to_routing,
};

fn local() -> serde_json::Value {
    json!({"base_url": "http://localhost:11434/v1", "model": "qwen3:8b"})
}

fn cloud() -> serde_json::Value {
    json!({"base_url": "https://api.example.com/v1", "api_key": "sk-test-1234567890", "model": "big"})
}

fn coder() -> serde_json::Value {
    json!({"id": "coder", "name": "Code model", "locality": "cloud",
           "base_url": "https://code.example.com/v1", "api_key": "sk-coder-key-0001",
           "model": "code-xl"})
}

#[test]
fn env_settings_seed_the_first_configuration() {
    let settings = Settings::from_map(
        &[
            ("LOCAL_BASE_URL", "http://localhost:11434/v1"),
            ("LOCAL_MODEL", "qwen"),
            ("LOCAL_ANALYSIS_MODEL", "gemma-4-e2b"),
            ("CLOUD_API_KEY", "AIza-key"),
            (
                "CLOUD_BASE_URL",
                "https://generativelanguage.googleapis.com/v1beta/openai/",
            ),
            ("CLOUD_MODEL", "gemini-flash"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect(),
    )
    .unwrap();
    let seeded = from_settings(&settings);
    assert_eq!(seeded.local.base.model, "qwen");
    assert_eq!(seeded.analysis_mode, StoredAnalysisMode::Hybrid);
    assert!(seeded.cloud_enabled && seeded.cloud.base.model == "gemini-flash");
    let routing = to_routing(&seeded);
    assert_eq!(
        routing.resolve(&routing.defaults.local).unwrap().1.id,
        "qwen"
    );
    assert_eq!(
        routing.resolve(&routing.analysis).unwrap().1.id,
        "gemma-4-e2b"
    );
    let localities: Vec<Locality> = routing.providers.iter().map(|p| p.locality).collect();
    assert_eq!(localities, [Locality::Local, Locality::Cloud]);
}

#[test]
fn no_cloud_when_disabled() {
    let stored = StoredModels::from_value(json!({"local": local(), "cloud": cloud()})).unwrap();
    let names: Vec<_> = to_routing(&stored)
        .providers
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(names, ["local"]);
}

#[test]
fn a_separate_analysis_model_analyzes_requests() {
    let mut with_analysis = local();
    with_analysis["analysis_model"] = json!("qwen3:1.7b");
    let stored = StoredModels::from_value(json!({"local": with_analysis})).unwrap();
    let routing = to_routing(&stored);
    assert_eq!(routing.analysis.model.as_deref(), Some("qwen3:1.7b"));
    assert_eq!(
        routing.resolve(&routing.defaults.local).unwrap().1.id,
        "qwen3:8b"
    );
}

#[test]
fn extra_models_remain_available_for_manual_selection() {
    let stored = StoredModels::from_value(json!({
        "local": local(), "cloud_enabled": true, "cloud": cloud(), "extra": [coder()],
    }))
    .unwrap();
    let routing = to_routing(&stored);
    let provider = routing.provider("extra-coder").unwrap();
    assert_eq!(provider.locality, Locality::Cloud);
    assert_eq!(provider.models[0].id, "code-xl");
}

#[test]
fn display_order_is_saved_and_repaired() {
    let legacy = StoredModels::from_value(json!({"local": local(), "extra": [coder()]})).unwrap();
    assert_eq!(legacy.order, ["local", "cloud", "coder"]);
    let stored = StoredModels::from_value(json!({
        "local": local(), "extra": [coder()],
        "order": ["coder", "ghost", "coder", "local"],
    }))
    .unwrap();
    assert_eq!(stored.order, ["coder", "local", "cloud"]);
}

#[test]
fn public_view_never_contains_keys() {
    let stored = StoredModels::from_value(json!({
        "local": local(), "cloud_enabled": true, "cloud": cloud(), "extra": [coder()],
    }))
    .unwrap();
    let view = public_view(&stored);
    let text = view.to_string();
    assert!(!text.contains("sk-test-1234567890") && !text.contains("sk-coder-key-0001"));
    assert_eq!(view["cloud"]["has_api_key"], true);
    assert_eq!(view["cloud"]["api_key_hint"], "…7890");
    assert_eq!(view["local"]["has_api_key"], false);
}

#[test]
fn extra_models_are_validated() {
    let mut bad = coder();
    bad["id"] = json!("Bad Id");
    assert!(StoredModels::from_value(json!({"local": local(), "extra": [bad]})).is_err());
    let duplicate = StoredModels::from_value(json!({
        "local": local(), "extra": [coder(), coder()],
    }));
    assert!(duplicate.unwrap_err().contains("must be different"));
}
