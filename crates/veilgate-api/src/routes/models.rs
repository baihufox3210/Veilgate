use std::time::{Duration, Instant};

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_providers::{
    ChatRequest as ProviderRequest, ClientConfig, OpenAiCompatibleProvider, Provider,
};
use veilgate_services::gateway::person;
use veilgate_store::repo::model_config::{
    Purpose, StoredAnalysisMode, StoredModel, StoredModels, public_view, sealed,
};

use crate::error::{ApiError, ApiResult, Checks};
use crate::extract::{Caller, Valid, Validate};
use crate::state::{AppState, MODELS_SETTING};

const PROBE_TIMEOUT: f64 = 30.0;

fn check_url(value: &str, field: &str, checks: &mut Checks) {
    if !value.is_empty() && !value.starts_with("http://") && !value.starts_with("https://") {
        checks.fail(
            field,
            "Value error, The base URL must start with http:// or https://",
        );
    }
}

fn trim(text: &mut String) {
    *text = text.trim().to_string();
}

fn same_url(a: &str, b: &str) -> bool {
    !a.is_empty() && a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// The whole list of models, in the order in which they are tried.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelsUpdate {
    models: Vec<ModelUpdate>,
    #[serde(default)]
    analysis_mode: StoredAnalysisMode,
    #[serde(default = "shown")]
    show_thinking: bool,
    #[serde(default)]
    learn: bool,
}

fn shown() -> bool {
    true
}

/// The browser never sees a key, so it can only leave it alone (no key),
/// remove it (an empty one) or replace it.
#[derive(Deserialize)]
struct ModelUpdate {
    #[serde(default)]
    api_key: Option<String>,
    #[serde(flatten)]
    model: StoredModel,
}

impl Validate for ModelsUpdate {
    fn validate(&mut self, checks: &mut Checks) {
        for update in &mut self.models {
            if let Some(key) = &mut update.api_key {
                trim(key);
            }
            let model = &mut update.model;
            for text in [
                &mut model.id,
                &mut model.base_url,
                &mut model.model,
                &mut model.alias,
            ] {
                trim(text);
            }
            check_url(&model.base_url, "base_url", checks);
            for (field, cost) in [
                ("input_cost_per_million", model.input_cost_per_million),
                ("output_cost_per_million", model.output_cost_per_million),
            ] {
                checks.range(field, cost, 0.0, 10_000.0);
            }
        }
    }
}

impl ModelsUpdate {
    fn into_models(self, saved: &StoredModels) -> StoredModels {
        let typed: Vec<Option<String>> = self.models.iter().map(|m| m.api_key.clone()).collect();
        let mut models: Vec<StoredModel> = self.models.into_iter().map(|m| m.model).collect();
        let kept = |model: &StoredModel| {
            saved
                .find(&model.id)
                .map_or(String::new(), |saved| saved.api_key.clone())
        };
        let old: Vec<String> = models.iter().map(kept).collect();
        for (model, (typed, old)) in models.iter_mut().zip(typed.iter().zip(&old)) {
            model.api_key = typed.as_ref().unwrap_or(old).clone();
        }
        // Models on one server share its key: a new key replaces the old one
        // at all of them, and a model that comes to it gets the key that is there.
        let entered: Vec<(String, String, String)> = models
            .iter()
            .zip(typed.iter().zip(&old))
            .filter(|(_, (typed, _))| typed.as_ref().is_some_and(|key| !key.is_empty()))
            .map(|(model, (_, old))| (model.base_url.clone(), old.clone(), model.api_key.clone()))
            .collect();
        for (n, typed) in typed.iter().enumerate() {
            if typed.is_some() {
                continue;
            }
            let url = models[n].base_url.clone();
            let moved = saved
                .find(&models[n].id)
                .is_none_or(|before| !same_url(&url, &before.base_url));
            let replaced = entered.iter().find(|(there, before, _)| {
                same_url(&url, there) && (moved || (!before.is_empty() && *before == old[n]))
            });
            if let Some((_, _, key)) = replaced {
                models[n].api_key.clone_from(key);
            } else if let Some(key) = key_at(saved, &url).filter(|_| moved) {
                models[n].api_key = key;
            }
        }
        StoredModels {
            models,
            analysis_mode: self.analysis_mode,
            show_thinking: self.show_thinking,
            learn: self.learn,
        }
    }
}

fn key_at(saved: &StoredModels, url: &str) -> Option<String> {
    saved
        .models
        .iter()
        .find(|m| !m.api_key.is_empty() && same_url(url, &m.base_url))
        .map(|m| m.api_key.clone())
}

fn require_store(state: &AppState) -> ApiResult<&veilgate_store::Store> {
    state
        .store()
        .ok_or_else(|| ApiError::new(503, "Saving models needs a database; set USAGE_DB_PATH"))
}

/// How each saved chat model that is on does at each kind of task.
async fn abilities(state: &AppState, caller: &Caller) -> Value {
    let person = caller.identify(state).await.as_ref().map(person);
    match state.gateway().await {
        Ok(gateway) => gateway.abilities(&person.unwrap_or_default()).await,
        Err(_) => json!({}),
    }
}

async fn get_models(State(state): State<AppState>, caller: Caller) -> ApiResult<Json<Value>> {
    caller.check_admin(&state).await?;
    let (models, source) = state.current_models().await;
    Ok(Json(json!({
        "source": if state.settings.routing_config.is_empty() { source } else { "routing_file" },
        "config": public_view(&models),
        "abilities": abilities(&state, &caller).await,
    })))
}

async fn save_models(
    State(state): State<AppState>,
    caller: Caller,
    Valid(body): Valid<ModelsUpdate>,
) -> ApiResult<Json<Value>> {
    caller.check_admin(&state).await?;
    let store = require_store(&state)?;
    if !state.settings.routing_config.is_empty() {
        return Err(ApiError::new(
            409,
            "Models come from the ROUTING_CONFIG file; edit that file instead",
        ));
    }
    let (saved, _) = state.current_models().await;
    let models = body
        .into_models(&saved)
        .checked()
        .map_err(ApiError::unprocessable)?;
    if let Some(model) = models.models.iter().find(|m| m.enabled && !m.complete()) {
        let name = match model.public_name() {
            "" => "The new model".to_string(),
            name => format!("'{name}'"),
        };
        return Err(ApiError::unprocessable(format!(
            "{name} needs a base URL and a model{} before it can be on",
            match model.locality {
                Locality::Local => "",
                Locality::Cloud => " and an API key",
            }
        )));
    }

    store
        .save_setting(MODELS_SETTING, &sealed(&models, &state.secret_box))
        .await?;
    state.models_changed();
    caller
        .audit(
            &state,
            "models_updated",
            json!({
                "analysis_mode": models.analysis_mode,
                "show_thinking": models.show_thinking,
                "learn": models.learn,
                "models": models.models.iter().map(|m| json!({
                    "id": m.id,
                    "name": m.public_name(),
                    "model": m.model,
                    "locality": m.locality,
                    "purpose": m.purpose,
                    "enabled": m.enabled,
                    "base_url": m.base_url,
                    "thinking": m.reasoning,
                })).collect::<Vec<_>>(),
            }),
        )
        .await;
    Ok(Json(json!({
        "source": "database",
        "config": public_view(&models),
        "abilities": abilities(&state, &caller).await,
    })))
}

/// A connection to try before it is saved.
#[derive(Deserialize)]
pub struct Probe {
    /// The saved model that is being changed, if there is one.
    #[serde(default)]
    id: String,
    locality: Locality,
    #[serde(default)]
    purpose: Purpose,
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    model: String,
}

impl Validate for Probe {
    fn validate(&mut self, checks: &mut Checks) {
        trim(&mut self.base_url);
        checks.length("base_url", &self.base_url, 0, 500);
        check_url(&self.base_url, "base_url", checks);
        if let Some(key) = &mut self.api_key {
            trim(key);
            checks.length("api_key", key, 0, 500);
        }
        checks.length("model", &self.model, 0, 200);
    }
}

impl Probe {
    /// The key to try. One that is saved only goes to the address it was
    /// saved for.
    fn key(&self, saved: &StoredModels) -> ApiResult<String> {
        if self.base_url.is_empty() {
            return Err(ApiError::unprocessable("Enter the base URL first"));
        }
        let own = saved.find(&self.id).filter(|m| !m.api_key.is_empty());
        let key = match (&self.api_key, own) {
            (Some(typed), _) => typed.clone(),
            (None, Some(own)) if same_url(&self.base_url, &own.base_url) => own.api_key.clone(),
            (None, _) => key_at(saved, &self.base_url).unwrap_or_default(),
        };
        match (key.as_str(), self.locality) {
            ("", Locality::Local) => Ok("local".into()),
            ("", Locality::Cloud) if self.api_key.is_none() && own.is_some() => {
                Err(ApiError::unprocessable(
                    "The saved key is only sent to the saved base URL; enter the key to try this address",
                ))
            }
            ("", Locality::Cloud) => Err(ApiError::unprocessable("Enter the API key first")),
            _ => Ok(key),
        }
    }
}

fn short(message: &str) -> String {
    let message = message.trim();
    if message.chars().count() <= 300 {
        message.to_string()
    } else {
        format!("{}…", message.chars().take(300).collect::<String>())
    }
}

async fn test_connection(
    State(state): State<AppState>,
    caller: Caller,
    Valid(probe): Valid<Probe>,
) -> ApiResult<Json<Value>> {
    caller.check_admin(&state).await?;
    if probe.model.is_empty() {
        return Err(ApiError::unprocessable("Choose a model first"));
    }
    let key = probe.key(&state.current_models().await.0)?;
    let mut config = ClientConfig::new(key, Some(probe.base_url));
    config.timeout = PROBE_TIMEOUT;
    config.max_retries = 0;
    let provider = match OpenAiCompatibleProvider::new(&config, "probe", Locality::Local) {
        Ok(provider) => provider,
        Err(error) => {
            return Ok(Json(
                json!({"ok": false, "error": short(&error.to_string())}),
            ));
        }
    };
    let started = Instant::now();
    let answer = if probe.purpose == Purpose::Embedding {
        let embedded = provider.embed(&probe.model, json!("OK"), Map::new()).await;
        embedded.map(|_| ())
    } else {
        let message = ChatMessage::text("user", "Reply with OK.");
        let mut request = ProviderRequest::new(probe.model.clone(), vec![message]);
        request.options.insert("max_tokens".into(), json!(16));
        provider.complete(request).await.map(|_| ())
    };
    match answer {
        Ok(()) => Ok(Json(json!({
            "ok": true,
            "latency_ms": (started.elapsed().as_secs_f64() * 1000.0).round() as i64,
        }))),
        Err(error) => Ok(Json(
            json!({"ok": false, "error": short(&error.to_string())}),
        )),
    }
}

async fn list_models(
    State(state): State<AppState>,
    caller: Caller,
    Valid(probe): Valid<Probe>,
) -> ApiResult<Json<Value>> {
    caller.check_admin(&state).await?;
    let key = probe.key(&state.current_models().await.0)?;
    match fetch_models(&probe.base_url, &key).await {
        Ok(ids) => Ok(Json(json!({
            "models": ids.iter().map(|id| id.strip_prefix("models/").unwrap_or(id)).collect::<Vec<_>>(),
        }))),
        Err(message) => Ok(Json(json!({"models": [], "error": short(&message)}))),
    }
}

async fn fetch_models(base_url: &str, key: &str) -> Result<Vec<String>, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs_f64(PROBE_TIMEOUT))
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!("{}/models", base_url.trim_end_matches('/'));
    let response = client.get(url).bearer_auth(key).send().await.map_err(|e| {
        if e.is_timeout() {
            "Request timed out.".to_string()
        } else {
            "Connection error.".to_string()
        }
    })?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        let body = serde_json::from_str::<Value>(text.trim())
            .map_or_else(|_| text.trim().to_string(), |v| v.to_string());
        return Err(format!("Error code: {} - {body}", status.as_u16()));
    }
    let data: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut ids: Vec<String> = data
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|m| m.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/veilgate/models", get(get_models).put(save_models))
        .route("/v1/veilgate/models/test", post(test_connection))
        .route("/v1/veilgate/models/list", post(list_models))
}
