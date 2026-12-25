//! Work that only a model on this machine may do, on text that is not masked.

use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use veilgate_core::error::GatewayError;
use veilgate_core::id::new_uuid;
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_privacy::prompts::MEMORY_SYSTEM_PROMPT;
use veilgate_privacy::thinking::strip_thinking;
use veilgate_providers::ChatRequest as ProviderRequest;
use veilgate_providers::embeddings::prompt_tokens;
use veilgate_routing::Route;
use veilgate_store::repo::api_keys::Principal;
use veilgate_store::repo::usage::UsageRecord;

use super::{GatewayService, UNCONFIGURED};
use crate::health::gateway_error;

impl GatewayService {
    pub fn embedding_route(&self) -> Option<Route> {
        self.engine.resolve(self.routing().embedding.as_ref()?)
    }

    pub async fn embed(
        &self,
        input: Value,
        options: Map<String, Value>,
        principal: &Principal,
    ) -> Result<Value, GatewayError> {
        let route = self.embedding_route().ok_or_else(|| {
            GatewayError::Configuration(
                "No embedding model is configured; an administrator can set one on the Models page"
                    .into(),
            )
        })?;
        let provider = self.provider_for(&route)?;
        let model = &route.model.id;
        let mut record = UsageRecord::new(new_uuid());
        record.api_key_id = principal.api_key_id.clone();
        record.user_id = principal.user_id.clone();
        record.provider = Some("local".into());
        record.provider_name = Some(route.provider.name.clone());
        record.model = Some(model.clone());
        let started = Instant::now();
        match provider.embed(model, input, options).await {
            Err(error) => {
                record.status = "error".into();
                record.error = Some(error.name().into());
                self.save(&record).await;
                Err(gateway_error(
                    format!("Embedding request failed: {error}"),
                    &error,
                ))
            }
            Ok(result) => {
                record.prompt_tokens = prompt_tokens(&result) as i64;
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                record.generation_ms = ms;
                record.total_ms = ms;
                self.save(&record).await;
                Ok(result)
            }
        }
    }

    pub async fn summarize_memory(
        &self,
        previous: &str,
        messages: &[(String, String)],
    ) -> Result<String, GatewayError> {
        if !self.configured() {
            return Err(GatewayError::Configuration(UNCONFIGURED.into()));
        }
        let transcript = messages
            .iter()
            .map(|(role, content)| format!("{}: {content}", role.to_uppercase()))
            .collect::<Vec<_>>()
            .join("\n\n");
        let shown = if previous.is_empty() {
            "(empty)"
        } else {
            previous
        };
        let messages = vec![
            ChatMessage::text("system", MEMORY_SYSTEM_PROMPT),
            ChatMessage::text(
                "user",
                &format!("Current memory:\n{shown}\n\nOlder messages:\n{transcript}"),
            ),
        ];
        let mut outcome = Err(GatewayError::ProviderUnavailable(
            "Local provider is unavailable".into(),
        ));
        let (ready, resting) =
            (self.health).sorted(self.engine.chain(Locality::Local), |route| route);
        let others = ready.len();
        for (n, route) in ready.into_iter().chain(resting).enumerate() {
            let mut request = ProviderRequest::new(route.model.id.clone(), messages.clone());
            request.temperature = 0.2;
            request.thinking = route.model.reasoning.thinking(None, true);
            request.hurry = (n + 1 < others)
                .then(|| Duration::from_secs_f64(self.settings.fallback_after_seconds));
            match self.provider_for(&route)?.complete(request).await {
                Ok(completion) => {
                    self.health.worked(&route);
                    outcome = Ok(completion);
                    break;
                }
                Err(error) => {
                    let message = format!("Updating the memory failed: {error}");
                    let failure = gateway_error(message, &error);
                    if !error.is_outage() {
                        return Err(failure);
                    }
                    self.health.failed(&route, &failure);
                    outcome = Err(failure);
                }
            }
        }
        let completion = outcome?;
        let content = completion.content().map(strip_thinking);
        match content {
            Some(text) if !text.trim().is_empty() => Ok(text.trim().to_string()),
            _ => Err(GatewayError::ProviderRequest {
                message: "The local model returned an empty memory".into(),
                status_code: None,
            }),
        }
    }
}
