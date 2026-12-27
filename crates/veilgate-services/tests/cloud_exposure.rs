//! What may reach a cloud model, and how much it may cost.
//!
//! The plan (育秀盃企劃書) promises two things that these tests hold the
//! gateway to:
//! - tool results, attachments and earlier AI replies never reach a cloud
//!   model unmasked;
//! - requests sent at the same time cannot spend past a monthly cloud budget.

mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use common::*;
use futures_util::future::join_all;
use serde_json::{Map, Value, json};
use veilgate_config::routing::RoutingConfig;
use veilgate_config::settings::{AnalysisMode, Settings};
use veilgate_core::error::GatewayError;
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_providers::{
    ChatCompletion, ChatRequest as ProviderRequest, ChunkStream, Provider, ProviderError,
};
use veilgate_routing::Selection;
use veilgate_services::gateway::{ChatRequest, GatewayParts, GatewayService};
use veilgate_store::Store;
use veilgate_store::repo::api_keys::Principal;
use veilgate_tools::netguard::ToolSettings;
use veilgate_tools::{ToolSpec, Toolset};

const NAME: &str = "Alex Chen";
const PHONE: &str = "0912-345-678";

fn msg(role: &str, content: &str) -> ChatMessage {
    ChatMessage::text(role, content)
}

fn cloud(messages: Vec<ChatMessage>) -> ChatRequest {
    let mut request = ChatRequest::new(messages);
    request.provider_selection = Selection::Cloud;
    request
}

fn name_analyzer() -> Arc<FakeAnalyzer> {
    Arc::new(FakeAnalyzer {
        analysis: std::sync::Mutex::new(analysis(false)),
        inputs: Default::default(),
        spot_name: Some(NAME),
    })
}

/// A toolset with one tool whose result holds personal data.
fn lookup_tool() -> Arc<Toolset> {
    let settings = Arc::new(ToolSettings::from_settings(&Settings::default()));
    let mut toolset = Toolset::new(settings, 1, None);
    let spec = ToolSpec {
        name: "lookup".into(),
        description: "Look up a customer".into(),
        parameters: json!({"type": "object", "properties": {}}),
        run: Arc::new(|_| Box::pin(async { Ok(format!("Customer {NAME}, phone {PHONE}")) })),
        source: "custom",
    };
    toolset.specs.insert(spec.name.clone(), spec);
    Arc::new(toolset)
}

#[test]
fn tool_results_never_reach_a_cloud_model_even_when_cloud_is_asked_for() {
    run(async {
        // The local model asks for the tool once, then answers.
        let local = FakeProvider::with(json!({
            "model": "m",
            "choices": [{"message": {
                "content": "done",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {"name": "lookup", "arguments": "{}"},
                }],
            }}],
        }));
        let rig = make_service(Options {
            local: Some(local.clone()),
            ..Options::default()
        })
        .await;
        let mut request = cloud(vec![msg("user", "Who is customer 42?")]);
        request.toolset = Some(lookup_tool());

        let response = rig.service.chat(request, None, None).await.unwrap();

        assert_eq!(response.provider, Locality::Local);
        assert_eq!(
            response.routing.rule.as_deref(),
            Some("privacy.uninspected_payload")
        );
        assert!(rig.cloud.calls().is_empty(), "a cloud model was called");
        // The tool really ran, and its result went to the local model only.
        assert_eq!(local.calls().len(), 2);
        let second = local.messages(1);
        assert!(
            second.as_array().unwrap().iter().any(|message| {
                message["role"] == "tool" && message["tool_call_id"] == "call_1"
            }),
            "no tool result in {second}"
        );
    });
}

#[test]
fn earlier_tool_calls_and_results_keep_the_request_local() {
    run(async {
        let rig = make_service(Options::default()).await;
        let mut asked = msg("assistant", "");
        asked.extra.insert(
            "tool_calls".into(),
            json!([{
                "id": "call_1",
                "type": "function",
                "function": {"name": "lookup", "arguments": "{}"},
            }]),
        );
        let mut result = msg("tool", &format!("Customer {NAME}, phone {PHONE}"));
        result.extra.insert("tool_call_id".into(), json!("call_1"));
        let request = cloud(vec![
            msg("user", "Who is customer 42?"),
            asked,
            result,
            msg("user", "Write them a short thank-you note."),
        ]);

        let response = rig.service.chat(request, None, None).await.unwrap();

        assert_eq!(response.provider, Locality::Local);
        assert_eq!(
            response.routing.rule.as_deref(),
            Some("privacy.uninspected_payload")
        );
        assert!(rig.cloud.calls().is_empty(), "a cloud model was called");
    });
}

#[test]
fn attachments_never_reach_a_cloud_model() {
    run(async {
        let rig = make_service(Options::default()).await;
        let mut message = msg("user", "");
        message.content = json!([
            {"type": "text", "text": "Summarize the attached contract"},
            {"type": "file", "file": {"filename": "contract.pdf", "file_data": "data:application/pdf;base64,JVBERi0="}},
        ]);
        let mut audio = msg("user", "");
        audio.content = json!([
            {"type": "text", "text": "And this recording"},
            {"type": "input_audio", "input_audio": {"data": "UklGRg==", "format": "wav"}},
        ]);

        for request in [cloud(vec![message]), cloud(vec![audio])] {
            let response = rig.service.chat(request, None, None).await.unwrap();
            assert_eq!(response.provider, Locality::Local);
            assert_eq!(
                response.routing.rule.as_deref(),
                Some("privacy.uninspected_payload")
            );
        }
        assert!(rig.cloud.calls().is_empty(), "a cloud model was called");
    });
}

#[test]
fn personal_data_in_earlier_ai_replies_is_masked_before_a_cloud_request() {
    run(async {
        let rig = make_service(Options {
            analyzer: Some(name_analyzer()),
            ..Options::default()
        })
        .await;
        let request = cloud(vec![
            msg("user", "Who signed the lease?"),
            msg("assistant", &format!("It was signed by {NAME}.")),
            msg("tool", &format!("Lease holder: {NAME}")),
            msg("user", "Draft a thank-you note to them."),
        ]);

        let response = rig.service.chat(request, None, None).await.unwrap();

        assert_eq!(response.provider, Locality::Cloud);
        assert_eq!(response.routing.redacted_values, 1);
        let sent = rig.cloud.messages(0).to_string();
        assert!(!sent.contains(NAME), "the cloud model saw: {sent}");
        assert!(rig.local.calls().is_empty());
    });
}

/// A cloud model that takes a while to answer, and counts how many requests
/// it is working on at once.
struct SlowCloud {
    calls: AtomicUsize,
    working: AtomicUsize,
    most_at_once: AtomicUsize,
}

#[async_trait]
impl Provider for SlowCloud {
    fn name(&self) -> &str {
        "slow-cloud"
    }

    fn locality(&self) -> Locality {
        Locality::Cloud
    }

    async fn complete(&self, _request: ProviderRequest) -> Result<ChatCompletion, ProviderError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let now = self.working.fetch_add(1, Ordering::SeqCst) + 1;
        self.most_at_once.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(300)).await;
        self.working.fetch_sub(1, Ordering::SeqCst);
        Ok(ChatCompletion(json!({
            "model": "gpt-test",
            "choices": [{"message": {"content": "hello"}}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 10, "total_tokens": 20},
        })))
    }

    async fn stream(&self, _request: ProviderRequest) -> Result<ChunkStream, ProviderError> {
        Err(ProviderError::Connection("not used".into()))
    }

    async fn embed(
        &self,
        _model: &str,
        _input: Value,
        _options: Map<String, Value>,
    ) -> Result<Value, ProviderError> {
        Ok(json!({}))
    }

    async fn health_check(&self) -> Result<(), ProviderError> {
        Ok(())
    }
}

/// Each request reserves about $0.41 before it is sent: 4096 completion
/// tokens at $100 per million, plus a few prompt tokens at $1 per million.
/// A $1.30 budget covers three of them, and a fourth would pass it.
const BUDGET: f64 = 1.3;

async fn budgeted(settings: Settings, usage: &Store) -> (Arc<GatewayService>, Arc<SlowCloud>) {
    let cloud = Arc::new(SlowCloud {
        calls: AtomicUsize::new(0),
        working: AtomicUsize::new(0),
        most_at_once: AtomicUsize::new(0),
    });
    let routing = RoutingConfig::from_value(json!({
        "providers": [
            {"name": "ollama", "locality": "local", "models": [{"id": "qwen"}]},
            {"name": "proxy", "locality": "cloud", "api_key": "k", "models": [{
                "id": "gpt-test",
                "input_cost_per_million": 1.0,
                "output_cost_per_million": 100.0,
            }]},
        ],
        "analysis": {"provider": "ollama"},
        "defaults": {"local": {"provider": "ollama"}, "cloud": {"provider": "proxy"}},
    }))
    .unwrap();
    let mut providers: HashMap<String, Arc<dyn Provider>> = HashMap::new();
    providers.insert("ollama".into(), FakeProvider::new());
    providers.insert("proxy".into(), cloud.clone());
    let service = GatewayService::new(GatewayParts {
        settings: Settings {
            analysis_mode: AnalysisMode::Llm,
            ..settings
        },
        analyzer: Some(FakeAnalyzer::simple()),
        routing,
        providers,
        usage_store: Some(usage.clone()),
    })
    .await;
    (service, cloud)
}

async fn six_at_once(
    service: &Arc<GatewayService>,
    principal: Option<Principal>,
) -> (usize, Vec<GatewayError>) {
    let results = join_all((0..6).map(|number| {
        let request = cloud(vec![msg("user", &format!("question {number}"))]);
        service.chat(request, None, principal.clone())
    }))
    .await;
    let mut answered = 0;
    let mut refused = Vec::new();
    for result in results {
        match result {
            Ok(response) => {
                assert_eq!(response.provider, Locality::Cloud);
                answered += 1;
            }
            Err(error) => refused.push(error),
        }
    }
    (answered, refused)
}

fn refused_for_budget(errors: &[GatewayError]) -> bool {
    errors.iter().all(|error| {
        matches!(error, GatewayError::PolicyViolation(message) if message.contains("budget"))
    })
}

#[test]
fn requests_sent_at_once_cannot_pass_the_site_budget() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        let usage = Store::open(path.to_str().unwrap()).await.unwrap();
        let settings = Settings {
            site_monthly_budget_usd: Some(BUDGET),
            ..Settings::default()
        };
        let (service, cloud) = budgeted(settings, &usage).await;

        let (answered, refused) = six_at_once(&service, None).await;

        assert_eq!(answered, 3);
        assert_eq!(refused.len(), 3);
        assert!(refused_for_budget(&refused), "{refused:?}");
        assert_eq!(cloud.calls.load(Ordering::SeqCst), 3);
        assert_eq!(cloud.most_at_once.load(Ordering::SeqCst), 3);
        assert!(usage.site_month_spend().await.unwrap() <= BUDGET);
    });
}

#[test]
fn requests_sent_at_once_cannot_pass_an_api_key_budget() {
    run(async {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        let usage = Store::open(path.to_str().unwrap()).await.unwrap();
        let (key, _) = usage
            .create_key("team", true, Some(BUDGET), None)
            .await
            .unwrap();
        let principal = Principal {
            api_key_id: Some(key.id.clone()),
            allow_cloud: true,
            monthly_budget_usd: Some(BUDGET),
            ..Principal::default()
        };
        let (service, cloud) = budgeted(Settings::default(), &usage).await;

        let (answered, refused) = six_at_once(&service, Some(principal)).await;

        assert_eq!(answered, 3);
        assert_eq!(refused.len(), 3);
        assert!(refused_for_budget(&refused), "{refused:?}");
        assert_eq!(cloud.calls.load(Ordering::SeqCst), 3);
        assert!(usage.month_spend(&key.id).await.unwrap() <= BUDGET);
    });
}
