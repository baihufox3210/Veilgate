use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Map, Value};
use veilgate_core::error::GatewayError;
use veilgate_core::model::Reasoning;
use veilgate_privacy::analyzer::{analysis_messages, parse_analysis};
use veilgate_privacy::schemas::RequestAnalysis;
use veilgate_providers::provider::reasoning_text;
use veilgate_providers::{ChatRequest, Provider, ProviderError};

#[async_trait]
pub trait Analyzer: Send + Sync {
    async fn analyze(&self, user_input: &str) -> Result<RequestAnalysis, GatewayError>;

    async fn analyze_with_intent(&self, user_input: &str) -> Result<RequestAnalysis, GatewayError> {
        self.analyze(user_input).await
    }
}

pub struct RequestAnalyzer {
    provider: Arc<dyn Provider>,
    model: String,
    reasoning: Reasoning,
    max_tokens: Option<u64>,
}

impl RequestAnalyzer {
    pub fn new(
        provider: Arc<dyn Provider>,
        model: impl Into<String>,
        reasoning: Option<Reasoning>,
        max_tokens: Option<u64>,
    ) -> Self {
        Self {
            provider,
            model: model.into(),
            reasoning: reasoning.unwrap_or_default(),
            max_tokens,
        }
    }
}

#[async_trait]
impl Analyzer for RequestAnalyzer {
    async fn analyze(&self, user_input: &str) -> Result<RequestAnalysis, GatewayError> {
        self.complete_analysis(user_input, false).await
    }

    async fn analyze_with_intent(&self, user_input: &str) -> Result<RequestAnalysis, GatewayError> {
        self.complete_analysis(user_input, true).await
    }
}

impl RequestAnalyzer {
    async fn complete_analysis(
        &self,
        user_input: &str,
        include_intent: bool,
    ) -> Result<RequestAnalysis, GatewayError> {
        let mut messages = analysis_messages(user_input);
        if include_intent && let Some(system) = messages[0].content.as_str() {
            messages[0].content = Value::String(format!(
                "{system}\nAlso include \"semantic_intent\" as one of summarize, translate, rewrite, extract, retrieve, explain, create, compare, other, unknown. Classify the main requested deliverable, even when it is described after background. Use other for a recognizable task outside the list and unknown when there is no clear task. Never copy user text into semantic_intent."
            ));
        }
        let mut request = ChatRequest::new(self.model.clone(), messages);
        request.temperature = 0.0;
        request.thinking = self.reasoning.thinking(None, true);
        let mut options = Map::new();
        if let Some(max) = self.max_tokens.filter(|m| *m > 0) {
            options.insert("max_tokens".into(), Value::from(max));
        }
        request.options = options;
        let completion = self.provider.complete(request).await.map_err(|e| match e {
            ProviderError::Timeout(_) => GatewayError::ProviderTimeout(e.to_string()),
            other => GatewayError::ProviderRequest {
                message: other.to_string(),
                status_code: other.status_code(),
            },
        })?;
        let message = completion
            .message()
            .ok_or_else(|| GatewayError::Unexpected("Analysis model returned no choices".into()))?;
        let content = message
            .get("content")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                GatewayError::Unexpected("Analysis model returned no text content".into())
            })?;
        let spare = reasoning_text(Some(message));
        let analysis = parse_analysis(
            content,
            Some(spare.as_str()).filter(|s| !s.is_empty()),
            user_input,
            completion.usage(),
        );
        if let Err(error) = &analysis {
            let began: String = content.chars().take(200).collect();
            tracing::warn!(
                "The analysis model's reply could not be used ({error}). It began: {began:?}. \
                 A model that thinks first may need thinking turned off for the analysis \
                 step, or a larger ANALYSIS_MAX_TOKENS."
            );
        }
        analysis.map(|mut analysis| {
            if !include_intent {
                analysis.semantic_intent = None;
            }
            analysis
        })
    }
}
