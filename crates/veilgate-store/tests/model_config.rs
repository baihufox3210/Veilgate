use serde_json::{Value, json};
use veilgate_config::Settings;
use veilgate_config::routing::{RoutingConfig, Target};
use veilgate_core::model::Locality;
use veilgate_store::repo::model_config::{
    Purpose, StoredModels, from_settings, public_view, to_routing,
};

fn local(model: &str) -> Value {
    json!({"locality": "local", "base_url": "http://localhost:11434/v1", "model": model})
}

fn cloud(model: &str) -> Value {
    json!({"locality": "cloud", "base_url": "https://api.example.com/v1",
           "api_key": "sk-test-1234567890", "model": model})
}

fn with(mut model: Value, changes: Value) -> Value {
    for (key, value) in changes.as_object().unwrap() {
        model[key] = value.clone();
    }
    model
}

fn stored(models: Vec<Value>) -> Result<StoredModels, String> {
    StoredModels::from_value(json!({"models": models}))
}

fn names<'a>(routing: &'a RoutingConfig, targets: &[Target]) -> Vec<&'a str> {
    targets
        .iter()
        .map(|t| routing.resolve(t).unwrap().1.public_id())
        .collect()
}

fn chain(routing: &RoutingConfig, locality: Locality) -> Vec<&str> {
    names(routing, routing.defaults.on(locality))
}

fn settings(pairs: &[(&str, &str)]) -> Settings {
    Settings::from_map(
        &pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    )
    .unwrap()
}

#[test]
fn env_settings_seed_the_first_configuration() {
    let seeded = from_settings(&settings(&[
        ("LOCAL_BASE_URL", "http://localhost:11434/v1"),
        ("LOCAL_MODEL", "qwen"),
        ("CLOUD_API_KEY", "AIza-key"),
        (
            "CLOUD_BASE_URL",
            "https://generativelanguage.googleapis.com/v1beta/openai/",
        ),
        ("CLOUD_MODEL", "gemini-flash"),
    ]));
    let routing = to_routing(&seeded);
    routing.validate().unwrap();
    assert_eq!(chain(&routing, Locality::Local), ["qwen"]);
    assert_eq!(chain(&routing, Locality::Cloud), ["gemini-flash"]);
    let names: Vec<_> = routing.providers.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["local", "cloud"]);

    let without_key = from_settings(&settings(&[("LOCAL_MODEL", "qwen"), ("CLOUD_MODEL", "x")]));
    assert!(to_routing(&without_key).defaults.cloud.is_empty());
}

#[test]
fn each_side_uses_its_models_in_the_order_of_the_list() {
    let stored = stored(vec![
        cloud("big"),
        local("small"),
        with(cloud("off"), json!({"enabled": false})),
        with(cloud("code-xl"), json!({"alias": "Coder"})),
        local("large"),
        with(cloud("no-key"), json!({"api_key": ""})),
    ])
    .unwrap();
    let routing = to_routing(&stored);
    routing.validate().unwrap();
    assert_eq!(chain(&routing, Locality::Local), ["small", "large"]);
    assert_eq!(chain(&routing, Locality::Cloud), ["big", "Coder"]);
    assert_eq!(names(&routing, &routing.analysis), ["small", "large"]);
}

#[test]
fn models_kept_for_analysis_and_embeddings_do_not_chat() {
    let stored = stored(vec![
        with(local("nomic"), json!({"purpose": "embedding"})),
        with(local("tiny"), json!({"purpose": "analysis"})),
        local("small"),
    ])
    .unwrap();
    let routing = to_routing(&stored);
    routing.validate().unwrap();
    // The chat model stands in when the one for the analysis does not respond.
    assert_eq!(names(&routing, &routing.analysis), ["tiny", "small"]);
    let embedding = routing.embedding.clone().unwrap();
    assert_eq!(names(&routing, &[embedding]), ["nomic"]);
    let chats: Vec<_> = routing.chat_models().map(|(_, m)| m.id.as_str()).collect();
    assert_eq!(chats, ["small"]);

    let sent_out = StoredModels::from_value(json!({"models": [
        with(cloud("big"), json!({"purpose": "analysis"})),
    ]}));
    assert!(sent_out.unwrap_err().contains("stay on local models"));
}

#[test]
fn a_model_without_an_id_gets_a_readable_one() {
    let stored = stored(vec![
        cloud("models/Gemini-2.5:Pro"),
        cloud("gemini-2.5-pro"),
        with(local("模型"), json!({"id": ""})),
        cloud("a-very-long-model-name-that-goes-on"),
    ])
    .unwrap();
    let ids: Vec<_> = stored.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "gemini-2-5-pro",
            "gemini-2-5-pro-2",
            "model",
            "a-very-long-model-name-that"
        ]
    );
}

#[test]
fn models_are_validated() {
    let error = |models| stored(models).unwrap_err();
    assert!(error(vec![with(local("a"), json!({"id": "Bad Id"}))]).contains("match pattern"));
    let same_id = with(local("a"), json!({"id": "one"}));
    assert!(
        error(vec![same_id.clone(), with(same_id, json!({"model": "b"}))])
            .contains("must be different")
    );
    assert_eq!(
        error(vec![
            cloud("big"),
            with(cloud("x"), json!({"alias": "big"}))
        ]),
        "Two cloud models are called 'big'; give one of them another name"
    );
    assert!(stored(vec![cloud("big"), local("big")]).is_ok());
    assert!(
        error(vec![with(
            cloud("big"),
            json!({"input_cost_per_million": -1})
        )])
        .contains("greater than")
    );
    let many = (0..51).map(|n| local(&format!("m{n}"))).collect();
    assert!(error(many).contains("at most 50"));
}

#[test]
fn public_view_never_contains_keys() {
    let stored = stored(vec![local("small"), cloud("big")]).unwrap();
    let view = public_view(&stored);
    assert!(!view.to_string().contains("sk-test-1234567890"));
    assert_eq!(view["models"][0]["has_api_key"], false);
    assert_eq!(view["models"][1]["has_api_key"], true);
    assert_eq!(view["models"][1]["api_key_hint"], "…7890");
    assert!(view["models"][1].get("api_key").is_none());
}

#[test]
fn settings_from_before_the_list_are_carried_over() {
    let old = json!({
        "local": {"base_url": "http://localhost:11434/v1", "api_key": "", "model": "qwen3:8b",
                  "alias": "", "reasoning": {"level": "off"},
                  "analysis_model": "qwen3:1.7b", "embedding_model": "nomic"},
        "cloud_enabled": true,
        "cloud": {"base_url": "https://api.example.com/v1", "api_key": "sk-1", "model": "big",
                  "input_cost_per_million": 0.3, "output_cost_per_million": 2.5},
        "analysis_mode": "llm",
        "show_thinking": false,
        "extra": [
            {"id": "coder", "name": "Code model", "locality": "cloud", "api_key": "sk-2",
             "base_url": "https://code.example.com/v1", "model": "code-xl", "alias": ""},
            {"id": "same", "name": "Model", "locality": "cloud", "api_key": "sk-3",
             "base_url": "https://other.example.com/v1", "model": "big"},
            {"id": "server", "name": "Server", "locality": "local",
             "base_url": "http://server:8000/v1", "model": "llama", "alias": "Llama"},
        ],
        "order": ["same", "cloud", "local", "coder"],
    });
    let new = StoredModels::from_value(old).unwrap();
    let routing = to_routing(&new);
    routing.validate().unwrap();
    assert_eq!(chain(&routing, Locality::Local), ["qwen3:8b", "Llama"]);
    assert_eq!(
        chain(&routing, Locality::Cloud),
        ["big", "big 2", "Code model"]
    );
    let shown: Vec<_> = new
        .models
        .iter()
        .map(|m| (m.id.as_str(), m.model.as_str(), m.purpose))
        .collect();
    assert_eq!(
        shown,
        [
            ("local", "qwen3:8b", Purpose::Chat),
            ("cloud", "big", Purpose::Chat),
            ("same", "big", Purpose::Chat),
            ("coder", "code-xl", Purpose::Chat),
            ("server", "llama", Purpose::Chat),
            ("qwen3-1-7b", "qwen3:1.7b", Purpose::Analysis),
            ("nomic", "nomic", Purpose::Embedding),
        ]
    );
    assert_eq!(new.find("cloud").unwrap().output_cost_per_million, 2.5);
    assert_eq!(new.find("coder").unwrap().api_key, "sk-2");
    assert_eq!(new.models[5].base_url, "http://localhost:11434/v1");
    assert!(!new.show_thinking);

    // Once saved it is a list, and stays the same.
    let saved = serde_json::to_value(&new).unwrap();
    assert!(saved.get("local").is_none());
    assert_eq!(StoredModels::from_value(saved).unwrap(), new);
}

#[test]
fn an_unfinished_old_cloud_model_is_kept_but_off() {
    let old = |cloud: Value| {
        StoredModels::from_value(json!({
            "local": {"base_url": "http://localhost:11434/v1", "model": "qwen", "analysis_model": "qwen"},
            "cloud_enabled": false, "cloud": cloud, "extra": [], "order": ["local", "cloud"],
        }))
        .unwrap()
    };
    assert_eq!(old(json!({})).models.len(), 1);
    let draft = old(json!({"base_url": "https://api.example.com/v1", "model": "big"}));
    assert_eq!(draft.models.len(), 2);
    assert!(!draft.models[1].enabled);
}
