use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_core::usage::TokenUsage;
use veilgate_routing::Selection;
use veilgate_tools::Toolset;

fn default_temperature() -> f64 {
    0.2
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatRequest {
    #[serde(default)]
    pub provider_selection: Selection,
    #[serde(default)]
    pub model: Option<String>,
    pub messages: Vec<ChatMessage>,
    #[serde(default = "default_temperature")]
    pub temperature: f64,
    #[serde(default)]
    pub conversation_prompt: String,
    #[serde(default)]
    pub include_upstream_preview: bool,
    #[serde(skip)]
    pub trusted_messages: usize,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    #[serde(default)]
    pub thinking: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(skip)]
    pub toolset: Option<Arc<Toolset>>,
}

impl ChatRequest {
    pub(super) fn generation_effort(&self) -> Option<&str> {
        self.reasoning_effort.as_deref().or_else(|| {
            self.thinking
                .as_deref()
                .map(|value| if value == "off" { "none" } else { value })
        })
    }

    pub fn new(messages: Vec<ChatMessage>) -> Self {
        Self {
            provider_selection: Selection::Auto,
            model: None,
            messages,
            temperature: default_temperature(),
            conversation_prompt: String::new(),
            include_upstream_preview: false,
            trusted_messages: 0,
            reasoning_effort: None,
            thinking: None,
            agent: None,
            tools: Vec::new(),
            toolset: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Redaction {
    pub placeholder: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RoutingInfo {
    pub classification: super::RequestClassification,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grounded_answer_check: Option<super::classify::GroundedAnswerCheck>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grounded_qa_probe: Option<GroundedQaProbe>,
    pub classification_ms: f64,
    pub candidate_assessments: Vec<super::CandidateAssessment>,
    pub contains_personal_data: bool,
    pub personal_data_types: Vec<String>,
    pub provider: Locality,
    pub provider_name: String,
    pub rule: Option<String>,
    pub reason: String,
    pub redacted_values: usize,
    pub analysis_source: String,
    pub fallback_from: Option<Locality>,
    pub injection_signals: Vec<String>,
    pub output_findings: Vec<String>,
    pub redactions: Vec<Redaction>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GroundedQaProbe {
    pub check: super::classify::GroundedAnswerCheck,
    pub elapsed_ms: f64,
    pub usage: Option<TokenUsage>,
    pub escalation_attempted: bool,
    pub escalation_selected: bool,
    pub escalation_timed_out: bool,
    pub unselected_usage: Option<TokenUsage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct UsageStats {
    pub analysis: Option<TokenUsage>,
    pub generation: Option<TokenUsage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PerformanceStats {
    pub analysis_ms: f64,
    pub generation_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_text_ms: Option<f64>,
    pub total_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChatResponse {
    pub id: String,
    pub model: String,
    pub content: String,
    pub reasoning: Option<String>,
    pub finish_reason: Option<String>,
    pub provider: Locality,
    pub routing: RoutingInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream_preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream_preview_omitted: Option<&'static str>,
    pub usage: Option<UsageStats>,
    pub performance: Option<PerformanceStats>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayEvent {
    pub kind: String,
    pub data: Map<String, Value>,
    pub response: Option<Box<ChatResponse>>,
}

impl GatewayEvent {
    pub fn new(kind: &str, data: Value) -> Self {
        Self {
            kind: kind.into(),
            data: data.as_object().cloned().unwrap_or_default(),
            response: None,
        }
    }

    pub fn bare(kind: &str) -> Self {
        Self::new(kind, json!({}))
    }

    pub fn result(response: ChatResponse) -> Self {
        Self {
            kind: "result".into(),
            data: Map::new(),
            response: Some(Box::new(response)),
        }
    }

    pub fn to_json(&self) -> Value {
        if let Some(response) = &self.response {
            return json!({"type": self.kind, "data": response});
        }
        let mut out = Map::new();
        out.insert("type".into(), Value::String(self.kind.clone()));
        for (key, value) in &self.data {
            out.insert(key.clone(), value.clone());
        }
        Value::Object(out)
    }
}
