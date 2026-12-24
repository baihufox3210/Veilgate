pub mod custom;

use crate::pii::detect_personal_data;
use crate::schemas::RequestAnalysis;

pub fn rule_analysis(user_input: &str) -> RequestAnalysis {
    let personal_data_types = detect_personal_data(user_input);
    RequestAnalysis {
        contains_personal_data: !personal_data_types.is_empty(),
        personal_data_types,
        personal_data_values: Vec::new(),
        semantic_intent: None,
        usage: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_analysis_reports_detected_personal_data_types() {
        let result = rule_analysis("call 0912-345-678");
        assert!(result.contains_personal_data);
        assert_eq!(result.personal_data_types, ["taiwan_mobile"]);
    }
}
