use serde::{Deserialize, Serialize};
pub use veilgate_core::usage::TokenUsage;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestAnalysis {
    pub contains_personal_data: bool,
    #[serde(default)]
    pub personal_data_types: Vec<String>,
    #[serde(default)]
    pub personal_data_values: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic_intent: Option<String>,
    #[serde(default)]
    pub usage: Option<TokenUsage>,
}
