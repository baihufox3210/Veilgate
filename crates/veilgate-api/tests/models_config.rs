mod common;

use common::{Env, Reply, run};
use serde_json::{Value, json};
use veilgate_api::AppState;
use veilgate_config::settings::Settings;
use veilgate_core::model::{Level, Locality};
use veilgate_store::Store;
use veilgate_store::repo::model_config::StoredModel;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn local() -> Value {
    json!({"id": "local", "locality": "local",
           "base_url": "http://localhost:11434/v1", "model": "qwen3:8b"})
}

fn cloud() -> Value {
    json!({"id": "cloud", "locality": "cloud", "base_url": "https://api.example.com/v1",
           "api_key": "sk-test-1234567890", "model": "big"})
}

fn body(models: &[Value]) -> Value {
    json!({"models": models})
}

fn merged(base: Value, extra: Value) -> Value {
    let mut out = base;
    for (k, v) in extra.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
}

fn without(value: Value, key: &str) -> Value {
    let mut out = value;
    out.as_object_mut().unwrap().remove(key);
    out
}

struct ModelsEnv {
    env: Env,
    admin: String,
}

impl ModelsEnv {
    async fn new() -> Self {
        Self::with(|_| {}).await
    }

    async fn with(tweak: impl FnOnce(&mut Settings)) -> Self {
        let store = Store::memory().await.unwrap();
        let mut settings = Settings::default();
        tweak(&mut settings);
        let state = AppState::with_parts(settings, Some(store.clone()), None).unwrap();
        let base = Env::new().await;
        let env = Env {
            app: veilgate_api::app(state.clone()),
            state,
            store,
            ..base
        };
        let admin = env.token("alice").await;
        Self { env, admin }
    }

    async fn put(&self, payload: Value) -> Reply {
        self.put_as(payload, &self.admin).await
    }

    async fn put_as(&self, payload: Value, token: &str) -> Reply {
        self.env
            .user_put("/v1/veilgate/models", token, payload)
            .await
    }

    async fn get(&self) -> Reply {
        self.env.user_get("/v1/veilgate/models", &self.admin).await
    }

    async fn stored(&self, id: &str) -> StoredModel {
        let models = self.env.state.current_models().await.0;
        models.find(id).unwrap().clone()
    }

    async fn engine_has(&self, locality: Locality) -> bool {
        let gateway = self.env.state.gateway().await.unwrap();
        gateway.engine().default_route(locality).is_some()
    }
}

#[test]
fn only_administrators_see_or_change_models() {
    run(async {
        let env = ModelsEnv::new().await;
        let member = env.env.token("bob").await;
        assert_eq!(
            env.env
                .user_get("/v1/veilgate/models", &member)
                .await
                .code(),
            403
        );
        assert_eq!(env.put_as(body(&[]), &member).await.code(), 403);
        assert_eq!(env.env.get("/v1/veilgate/models").await.code(), 403);
    });
}

#[test]
fn saved_models_drive_the_gateway_without_a_restart() {
    run(async {
        let env = ModelsEnv::new().await;
        assert_eq!(env.get().await.json()["source"], "env");

        let saved = env
            .put(body(&[
                merged(cloud(), json!({"alias": "Smart"})),
                merged(local(), json!({"alias": "House"})),
                merged(cloud(), json!({"id": "", "model": "models/Big.2"})),
            ]))
            .await;
        assert_eq!(saved.code(), 200, "{}", saved.text());
        assert_eq!(saved.json()["config"]["models"][2]["id"], "big-2");

        let config = env
            .env
            .user_get("/v1/veilgate/config", &env.admin)
            .await
            .json();
        assert_eq!(config["local_model"], "House");
        assert_eq!(config["cloud_model"], "Smart");
        assert_eq!(config["cloud_enabled"], true);
        assert_eq!(
            config["models"],
            json!([
                {"name": "House", "locality": "local"},
                {"name": "Smart", "locality": "cloud"},
                {"name": "models/Big.2", "locality": "cloud"},
            ])
        );
        let gateway = env.env.state.gateway().await.unwrap();
        let route = gateway.engine().default_route(Locality::Cloud).unwrap();
        assert_eq!(
            route.provider.base_url.as_deref(),
            Some("https://api.example.com/v1")
        );
        assert_eq!(route.model.id, "big");
    });
}

#[test]
fn api_keys_are_never_returned_and_kept_when_omitted() {
    run(async {
        let env = ModelsEnv::new().await;
        let secret = merged(cloud(), json!({"api_key": "AIza-secret-abcd"}));
        env.put(body(&[local(), secret])).await;

        let view = env.get().await.json();
        assert!(!view.to_string().contains("AIza-secret-abcd"));
        assert_eq!(view["config"]["models"][1]["has_api_key"], true);
        assert_eq!(view["config"]["models"][1]["api_key_hint"], "…abcd");

        let raw = env.env.store.load_setting("models").await.unwrap().unwrap();
        let raw = raw["models"][1]["api_key"].as_str().unwrap().to_string();
        assert!(raw.starts_with("enc:v1:") && !raw.contains("AIza"));

        let without_key = merged(without(cloud(), "api_key"), json!({"model": "other"}));
        env.put(body(&[local(), without_key.clone()])).await;
        assert_eq!(env.stored("cloud").await.api_key, "AIza-secret-abcd");
        assert_eq!(env.stored("cloud").await.model, "other");
        let removed = merged(without_key, json!({"api_key": "", "enabled": false}));
        assert_eq!(env.put(body(&[local(), removed])).await.code(), 200);
        assert_eq!(env.stored("cloud").await.api_key, "");
    });
}

#[test]
fn models_on_one_server_share_its_key() {
    run(async {
        let env = ModelsEnv::new().await;
        let on = |id: &str, url: &str| json!({"id": id, "locality": "cloud", "base_url": url, "model": id});
        let here = "https://api.example.com/v1";
        let there = "https://other.example.com/v1";
        let own = merged(on("own", there), json!({"api_key": "sk-other-000000"}));

        // A new model starts with the key that is there, not with another one.
        env.put(body(&[cloud(), own])).await;
        let added = env
            .put(body(&[
                without(cloud(), "api_key"),
                on("own", there),
                on("pro", "https://api.example.com/v1/"),
            ]))
            .await;
        assert_eq!(added.code(), 200, "{}", added.text());
        assert_eq!(env.stored("pro").await.api_key, "sk-test-1234567890");
        assert_eq!(env.stored("own").await.api_key, "sk-other-000000");
        let unknown = env
            .put(body(&[on("new", "https://unknown.example.com/v1")]))
            .await;
        assert_eq!(unknown.code(), 422);

        // A new key replaces the old one wherever it was used.
        let changed = merged(on("pro", here), json!({"api_key": "sk-new-111111"}));
        env.put(body(&[
            without(cloud(), "api_key"),
            on("own", there),
            changed,
        ]))
        .await;
        assert_eq!(env.stored("cloud").await.api_key, "sk-new-111111");
        assert_eq!(env.stored("own").await.api_key, "sk-other-000000");

        // A model that moves to a known server takes the key of that server.
        env.put(body(&[
            without(cloud(), "api_key"),
            on("own", here),
            on("pro", here),
        ]))
        .await;
        assert_eq!(env.stored("own").await.api_key, "sk-new-111111");
    });
}

#[test]
fn turning_a_model_off_keeps_its_settings() {
    run(async {
        let env = ModelsEnv::new().await;
        env.put(body(&[local(), cloud()])).await;
        assert!(env.engine_has(Locality::Cloud).await);
        let off = merged(without(cloud(), "api_key"), json!({"enabled": false}));
        env.put(body(&[local(), off])).await;

        assert!(!env.engine_has(Locality::Cloud).await);
        assert_eq!(env.stored("cloud").await.model, "big");
        assert_eq!(env.stored("cloud").await.api_key, "sk-test-1234567890");
    });
}

#[test]
fn a_model_that_is_on_needs_everything() {
    run(async {
        for missing in ["base_url", "api_key", "model"] {
            let env = ModelsEnv::new().await;
            let part = without(cloud(), missing);
            let response = env.put(body(&[local(), part.clone()])).await;
            assert_eq!(response.code(), 422, "{missing}");
            let detail = response.json()["detail"].as_str().unwrap().to_string();
            assert!(detail.contains("before it can be on"), "{detail}");
            let off = merged(part, json!({"enabled": false}));
            assert_eq!(env.put(body(&[local(), off])).await.code(), 200);
        }
        let env = ModelsEnv::new().await;
        let bad_url = merged(local(), json!({"base_url": "localhost:11434"}));
        assert_eq!(env.put(body(&[bad_url])).await.code(), 422);
        let same_name = env
            .put(body(&[local(), merged(local(), json!({"id": "two"}))]))
            .await;
        assert_eq!(same_name.code(), 422);
        assert!(same_name.text().contains("Two local models are called"));
    });
}

#[test]
fn settings_from_before_the_list_still_work() {
    run(async {
        let env = ModelsEnv::new().await;
        let old = json!({
            "local": {"base_url": "http://localhost:11434/v1", "model": "qwen3:8b"},
            "cloud_enabled": true,
            "cloud": {"base_url": "https://api.example.com/v1", "api_key": "sk-1", "model": "big"},
            "extra": [{"id": "coder", "name": "Code model", "locality": "cloud", "api_key": "sk-2",
                       "base_url": "https://code.example.com/v1", "model": "code-xl"}],
            "order": ["coder", "local", "cloud"],
        });
        env.env.store.save_setting("models", &old).await.unwrap();
        env.env.state.models_changed();

        let view = env.get().await.json()["config"].clone();
        let names: Vec<_> = (0..3).map(|n| view["models"][n]["id"].clone()).collect();
        assert_eq!(names, ["local", "cloud", "coder"]);
        assert_eq!(view["models"][2]["alias"], "Code model");
        let gateway = env.env.state.gateway().await.unwrap();
        let chain: Vec<_> = gateway
            .engine()
            .chain(Locality::Cloud)
            .map(|route| route.provider.resolved_api_key())
            .collect();
        assert_eq!(chain, ["sk-1", "sk-2"]);
    });
}

#[test]
fn routing_file_takes_precedence() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("routing.yaml");
        let env = ModelsEnv::with(|s| s.routing_config = file.to_string_lossy().into_owned()).await;
        assert_eq!(env.get().await.json()["source"], "routing_file");
        assert_eq!(env.put(body(&[local()])).await.code(), 409);
    });
}

#[test]
fn test_and_list_use_the_saved_key_unless_one_is_given() {
    run(async {
        let server = MockServer::start().await;
        let base = format!("{}/v1", server.uri());
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .and(header("authorization", "Bearer saved-key-9999"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": "x", "object": "chat.completion", "created": 0, "model": "gemini-a",
                "choices": [{"index": 0, "message": {"role": "assistant", "content": "ok"}, "finish_reason": "stop"}],
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .and(header("authorization", "Bearer typed-key"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "object": "list",
                "data": [{"id": "models/gemini-b"}, {"id": "models/gemini-a"}],
            })))
            .expect(1)
            .mount(&server)
            .await;

        let env = ModelsEnv::new().await;
        let saved = merged(
            cloud(),
            json!({"api_key": "saved-key-9999", "base_url": base}),
        );
        env.put(body(&[saved])).await;
        let probe = json!({"id": "cloud", "locality": "cloud", "base_url": format!("{base}/"), "model": "gemini-a"});
        let tested = env
            .env
            .user_post("/v1/veilgate/models/test", &env.admin, probe.clone())
            .await;
        assert_eq!(tested.json()["ok"], true, "{}", tested.text());
        let listed = env
            .env
            .user_post(
                "/v1/veilgate/models/list",
                &env.admin,
                merged(probe.clone(), json!({"api_key": "typed-key"})),
            )
            .await;
        assert_eq!(
            listed.json()["models"],
            json!(["gemini-a", "gemini-b"]),
            "{}",
            listed.text()
        );

        let elsewhere = env
            .env
            .user_post(
                "/v1/veilgate/models/test",
                &env.admin,
                merged(
                    probe.clone(),
                    json!({"base_url": "https://evil.example/v1"}),
                ),
            )
            .await;
        assert_eq!(elsewhere.code(), 422);
        assert!(elsewhere.text().contains("saved base URL"));
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    });
}

#[test]
fn a_failed_test_reports_the_error() {
    run(async {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(json!({"error": {"message": "invalid api key"}})),
            )
            .mount(&server)
            .await;
        let env = ModelsEnv::new().await;
        let base = format!("{}/v1", server.uri());
        let saved = merged(
            cloud(),
            json!({"api_key": "saved-key-9999", "base_url": base}),
        );
        env.put(body(&[saved])).await;
        let failed = env
            .env
            .user_post(
                "/v1/veilgate/models/test",
                &env.admin,
                json!({"locality": "cloud", "base_url": base, "model": "gemini-a"}),
            )
            .await
            .json();
        assert_eq!(failed["ok"], false);
        assert!(
            failed["error"]
                .as_str()
                .unwrap()
                .contains("invalid api key"),
            "{failed}"
        );
    });
}

#[test]
fn unconfigured_gateway_points_to_the_models_page() {
    run(async {
        let env = ModelsEnv::new().await;
        let response = env.env.chat(Some(&env.admin), json!({})).await;
        assert_eq!(response.code(), 503);
        assert!(
            response.json()["detail"]
                .as_str()
                .unwrap()
                .contains("Models page")
        );
    });
}

#[test]
fn fields_that_are_gone_are_refused() {
    run(async {
        let env = ModelsEnv::new().await;
        for old in ["rules", "local", "cloud_enabled"] {
            let mut payload = body(&[local()]);
            payload[old] = json!({});
            let bad = env.put(payload).await;
            assert_eq!(bad.code(), 422);
            assert!(bad.text().contains("unknown field"), "{}", bad.text());
        }
    });
}

#[test]
fn thinking_settings_are_saved_per_model_and_reach_the_routing() {
    run(async {
        let env = ModelsEnv::new().await;
        let think =
            |model: Value, level: &str| merged(model, json!({"reasoning": {"level": level}}));

        let saved = env
            .put(json!({
                "models": [think(local(), "off"), think(cloud(), "high")],
                "show_thinking": false,
            }))
            .await;

        assert_eq!(saved.code(), 200, "{}", saved.text());
        let view = env.get().await.json()["config"].clone();
        assert_eq!(view["show_thinking"], false);
        assert_eq!(view["models"][0]["reasoning"]["level"], "off");
        assert_eq!(view["models"][1]["reasoning"]["level"], "high");
        let gateway = env.env.state.gateway().await.unwrap();
        let routing = gateway.engine().config();
        assert!(!routing.show_thinking);
        assert_eq!(routing.providers[0].models[0].reasoning.level, Level::Off);

        let bad = env.put(body(&[think(local(), "extreme")])).await;
        assert_eq!(bad.code(), 422);
    });
}
