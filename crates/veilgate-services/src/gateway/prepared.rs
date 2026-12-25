use std::sync::{Arc, Mutex};

use serde_json::{Map, Value};
use veilgate_core::error::GatewayError;
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_privacy::pii::{
    CustomFinder, FindOptions, find_personal_data, has_slow_finders, supported_types,
};
use veilgate_privacy::redaction::RedactionVault;
use veilgate_privacy::redaction::placeholder::PLACEHOLDER_INSTRUCTION;
use veilgate_privacy::schemas::RequestAnalysis;
use veilgate_providers::Provider;
use veilgate_routing::Route;

use super::{
    ChatRequest, GatewayService, Redaction, RequestClassification, SharedVault, helpers, locked,
    measured,
};

/// A request that is masked and has a model to go to.
#[derive(Clone)]
pub(super) struct PreparedChat {
    pub analysis: RequestAnalysis,
    pub route: Route,
    pub provider: Arc<dyn Provider>,
    pub messages: Vec<ChatMessage>,
    pub vault: SharedVault,
}

impl PreparedChat {
    pub fn locality(&self) -> Locality {
        self.route.locality()
    }

    pub fn model(&self) -> &str {
        &self.route.model.id
    }

    pub fn public_model(&self) -> &str {
        self.route.model.public_id()
    }

    pub fn vault_len(&self) -> usize {
        locked(&self.vault).len()
    }

    pub fn upstream_preview(
        &self,
        request: &ChatRequest,
        options: &Map<String, Value>,
    ) -> Option<Result<String, &'static str>> {
        if !request.include_upstream_preview {
            return None;
        }
        Some(self.preview_text(request, options))
    }

    fn preview_text(
        &self,
        request: &ChatRequest,
        options: &Map<String, Value>,
    ) -> Result<String, &'static str> {
        if self
            .route
            .model
            .reasoning
            .thinking(request.generation_effort(), false)
            .is_some()
        {
            return Err("reasoning");
        }
        if options.contains_key("messages")
            || options
                .get("extra_body")
                .and_then(Value::as_object)
                .is_some_and(|body| body.contains_key("messages"))
        {
            return Err("custom_messages");
        }
        if request
            .toolset
            .as_ref()
            .is_some_and(|tools| !tools.is_empty())
        {
            return Err("tools");
        }
        if request.messages.len() <= request.trusted_messages {
            return Err("no_user_text");
        }
        let input = request
            .messages
            .last()
            .filter(|message| message.role == "user")
            .and_then(|message| message.content.as_str())
            .ok_or("no_user_text")?;
        let sent = self
            .messages
            .last()
            .filter(|message| message.role == "user")
            .and_then(|message| message.content.as_str())
            .ok_or("no_user_text")?;
        if sent == input {
            return Err("unchanged");
        }
        let vault = locked(&self.vault);
        if vault
            .entries()
            .iter()
            .any(|entry| sent.contains(&entry.value))
            || self
                .analysis
                .personal_data_values
                .iter()
                .any(|value| !value.is_empty() && sent.contains(value))
        {
            return Err("unsafe");
        }
        Ok(sent.to_owned())
    }

    pub fn redactions(&self) -> Vec<Redaction> {
        locked(&self.vault)
            .entries()
            .iter()
            .map(|e| Redaction {
                placeholder: e.placeholder.clone(),
                kind: e.kind.clone(),
                value: e.value.clone(),
            })
            .collect()
    }
}

impl GatewayService {
    pub(super) fn prepare(
        &self,
        request: &ChatRequest,
        analysis: &RequestAnalysis,
        redact_off: &[String],
        classification: &RequestClassification,
    ) -> Result<PreparedChat, GatewayError> {
        let mut route = self.engine.decide(
            analysis,
            request.provider_selection,
            request.model.as_deref(),
        )?;
        if route.locality() == Locality::Cloud && !redactable(analysis) {
            let local = self.engine.default_route(Locality::Local).ok_or_else(|| {
                GatewayError::PrivacyRedaction(
                    "Detected personal data could not be safely redacted".into(),
                )
            })?;
            route = Route {
                reason: "Personal data could not be redacted reliably; kept on the local model."
                    .into(),
                rule: Some("privacy.unredactable".into()),
                ..local
            };
        }
        let cloud_allowed = !request.background.stays_here && self.cloud_allowed(analysis);
        let route = measured::select(&self.engine, request, classification, route, cloud_allowed);
        let route = self.by_record(request, classification, route, cloud_allowed);
        let route = self.capable(request, classification, route);
        let provider = self.provider_for(&route)?;
        let mut vault = RedactionVault::new(
            &analysis.personal_data_values,
            CustomFinder::Installed,
            redact_off,
        );
        let messages = self.redacted_messages(request, &mut vault);
        Ok(PreparedChat {
            analysis: analysis.clone(),
            route,
            provider,
            messages,
            vault: Arc::new(Mutex::new(vault)),
        })
    }

    /// The route, or the first substitute that can take what the request
    /// carries when its own model cannot.
    fn capable(
        &self,
        request: &ChatRequest,
        classification: &RequestClassification,
        route: Route,
    ) -> Route {
        if !self.settings.enforce_model_capabilities {
            return route;
        }
        let Some(requirement) = classification.incompatible_payload(&route.model) else {
            return route;
        };
        let instead = self
            .substitutes(request, classification, &route)
            .into_iter()
            .find(|other| classification.incompatible_payload(&other.model).is_none());
        match instead {
            Some(other) => Route {
                reason: format!(
                    "Model '{}' has no declared support for {}; used '{}'.",
                    route.model.public_id(),
                    requirement.label(),
                    other.model.public_id(),
                ),
                rule: route.rule,
                ..other
            },
            None => route,
        }
    }

    pub(super) fn substitutes(
        &self,
        request: &ChatRequest,
        classification: &RequestClassification,
        route: &Route,
    ) -> Vec<Route> {
        let routes = self.engine.substitutes(
            route,
            request.provider_selection,
            request.model.as_deref(),
            self.settings.fallback_to_local,
        );
        self.best_first(request, classification, route.locality(), routes)
    }

    pub(super) fn provider_for(&self, route: &Route) -> Result<Arc<dyn Provider>, GatewayError> {
        self.providers
            .get(&route.provider.name)
            .cloned()
            .ok_or_else(|| {
                GatewayError::ProviderUnavailable(format!(
                    "The {} provider is unavailable",
                    route.provider.name
                ))
            })
    }

    pub(super) fn cloud_allowed(&self, analysis: &RequestAnalysis) -> bool {
        redactable(analysis)
            && !self
                .engine
                .config()
                .privacy
                .never_cloud
                .iter()
                .any(|kind| analysis.personal_data_types.contains(kind))
    }

    /// What an answer may repeat, because the request said it.
    pub(super) fn allowed_output_values(
        &self,
        request: &ChatRequest,
        analysis: &RequestAnalysis,
        prepared: &PreparedChat,
    ) -> Vec<String> {
        let mut allowed: Vec<String> = Vec::new();
        for text in helpers::message_texts(&request.messages) {
            for found in find_personal_data(&text, &FindOptions::default()) {
                allowed.push(found.value);
            }
        }
        allowed.extend(analysis.personal_data_values.iter().cloned());
        allowed.extend(locked(&prepared.vault).values());
        allowed
    }

    fn redacted_messages(
        &self,
        request: &ChatRequest,
        vault: &mut RedactionVault,
    ) -> Vec<ChatMessage> {
        let all = helpers::message_texts(&request.messages);
        vault.reserve(all.iter().map(String::as_str));
        let trusted_count = request.trusted_messages.min(request.messages.len());
        let trusted_texts = helpers::message_texts(&request.messages[..trusted_count]);
        vault.allow_words(trusted_texts.iter().map(String::as_str));
        let mut messages = Vec::with_capacity(request.messages.len());
        for (position, message) in request.messages.iter().enumerate() {
            let trusted = position < request.trusted_messages;
            let mut redacted = message.clone();
            match &message.content {
                Value::String(text) => {
                    redacted.content = Value::String(vault.redact(text, trusted));
                }
                Value::Array(parts) => {
                    let mut out = Vec::with_capacity(parts.len());
                    for part in parts {
                        let mut part = part.clone();
                        if let Some(object) = part.as_object_mut()
                            && let Some(Value::String(text)) = object.get("text")
                        {
                            let replaced = vault.redact(&text.clone(), trusted);
                            object.insert("text".into(), Value::String(replaced));
                        }
                        out.push(part);
                    }
                    redacted.content = Value::Array(out);
                }
                _ => {}
            }
            messages.push(redacted);
        }
        let mut messages = helpers::merged_system_messages(messages);
        if !vault.is_empty() {
            messages = helpers::with_system_instruction(messages, PLACEHOLDER_INSTRUCTION);
        }
        messages
    }
}

fn redactable(analysis: &RequestAnalysis) -> bool {
    if has_slow_finders() {
        return true;
    }
    let mut covered = supported_types();
    covered.remove("address");
    let unredactable_types = analysis
        .personal_data_types
        .iter()
        .any(|t| !covered.contains(&t.to_lowercase()));
    if unredactable_types && analysis.personal_data_values.is_empty() {
        return false;
    }
    !(analysis.contains_personal_data
        && analysis.personal_data_types.is_empty()
        && analysis.personal_data_values.is_empty())
}
