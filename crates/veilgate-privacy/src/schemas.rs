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

impl RequestAnalysis {
    pub fn reports_never_cloud_type(&self, kind: &str) -> bool {
        if kind.is_empty() {
            return false;
        }
        if self.personal_data_types.iter().any(|t| t == kind) {
            return true;
        }
        is_person_name(kind) && self.personal_data_types.iter().any(|t| is_person_name(t))
    }
}

fn is_person_name(kind: &str) -> bool {
    let words: Vec<String> = kind
        .split(|c: char| c == '_' || c.is_whitespace())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    matches!(
        words.join("_").as_str(),
        "person_name" | "name" | "person" | "full_name"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn analysis(types: &[&str]) -> RequestAnalysis {
        RequestAnalysis {
            contains_personal_data: true,
            personal_data_types: types.iter().map(|t| t.to_string()).collect(),
            personal_data_values: vec![],
            semantic_intent: None,
            usage: None,
        }
    }

    #[test]
    fn person_name_aliases_match_canonical_policy() {
        for alias in [
            "name",
            "Name",
            "person",
            "person name",
            "Person_Name",
            " full  name ",
            "FULL_NAME",
        ] {
            assert!(analysis(&[alias]).reports_never_cloud_type("person_name"));
        }
    }

    #[test]
    fn unrelated_types_stay_exact() {
        for other in ["username", "company name", "company_name", "file_name", ""] {
            assert!(!analysis(&[other]).reports_never_cloud_type("person_name"));
        }
        assert!(!analysis(&["name"]).reports_never_cloud_type("email"));
        assert!(!analysis(&["name"]).reports_never_cloud_type(""));
        assert!(analysis(&["email"]).reports_never_cloud_type("email"));
    }
}
