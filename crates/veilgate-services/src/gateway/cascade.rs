use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use veilgate_config::routing::GroundedQaCascade;
use veilgate_routing::Selection;

use super::{
    ChatRequest, Context, Disposition, GroundedAnswerCheck, Intent, RequestClassification,
};

#[derive(Default)]
pub(super) struct Budget {
    credit: u64,
    attempts: VecDeque<Instant>,
}

impl Budget {
    pub(super) fn observe(&mut self, config: GroundedQaCascade) {
        self.credit = (self.credit + u64::from(config.max_escalation_percent))
            .min(u64::from(config.max_escalations_per_minute) * 100);
    }

    fn available(&mut self, config: GroundedQaCascade, now: Instant) -> bool {
        while self
            .attempts
            .front()
            .is_some_and(|old| now.duration_since(*old) >= Duration::from_secs(60))
        {
            self.attempts.pop_front();
        }
        self.credit >= 100 && self.attempts.len() < config.max_escalations_per_minute as usize
    }

    pub(super) fn reserve(
        &mut self,
        config: GroundedQaCascade,
        now: Instant,
        spare_only: bool,
    ) -> bool {
        if !self.available(config, now) || (spare_only && self.credit < 200) {
            return false;
        }
        self.credit -= 100;
        self.attempts.push_back(now);
        true
    }
}

pub(super) fn eligible(
    config: GroundedQaCascade,
    request: &ChatRequest,
    classification: &RequestClassification,
    options: &Map<String, Value>,
) -> bool {
    request.provider_selection == Selection::Auto
        && request.model.is_none()
        && request.tools.is_empty()
        && request.agent.is_none()
        && request
            .toolset
            .as_ref()
            .is_none_or(|tools| tools.is_empty())
        && ![
            "response_format",
            "tools",
            "tool_choice",
            "functions",
            "function_call",
            "n",
        ]
        .iter()
        .any(|key| options.contains_key(*key))
        && classification.intent == Intent::GroundedQa
        && classification.context == Context::Standalone
        && classification.disposition == Disposition::Ready
        && classification.requirements.is_empty()
        && classification.secondary_intents.is_empty()
        && classification.operation.is_none()
        && classification
            .grounded_evidence
            .is_some_and(|evidence| evidence.passage_chars >= config.min_passage_chars)
        && request
            .messages
            .last()
            .is_some_and(|message| message.role == "user")
        && !request
            .messages
            .iter()
            .any(|message| message.role == "tool")
}

pub(super) fn should_escalate(
    check: GroundedAnswerCheck,
    classification: &RequestClassification,
) -> bool {
    match check {
        GroundedAnswerCheck::Empty
        | GroundedAnswerCheck::Truncated
        | GroundedAnswerCheck::NotVerbatim
        | GroundedAnswerCheck::LongVerbatim => true,
        GroundedAnswerCheck::Abstained => classification
            .grounded_evidence
            .is_some_and(|evidence| evidence.best_overlap > 0),
        GroundedAnswerCheck::Verbatim => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_enforces_share_and_rolling_minute() {
        let config = GroundedQaCascade {
            max_escalation_percent: 50,
            max_escalations_per_minute: 2,
            min_passage_chars: 10,
            escalation_timeout_ms: 4000,
        };
        let now = Instant::now();
        let mut budget = Budget::default();
        budget.observe(config);
        assert!(!budget.reserve(config, now, false));
        budget.observe(config);
        assert!(budget.reserve(config, now, false));
        assert!(!budget.reserve(config, now, false));
        for _ in 0..6 {
            budget.observe(config);
        }
        assert!(budget.reserve(config, now, false));
        assert!(!budget.reserve(config, now + Duration::from_secs(59), false));
        assert!(budget.reserve(config, now + Duration::from_secs(60), false));
    }

    #[test]
    fn spare_only_reservations_keep_one_escalation_in_reserve() {
        let config = GroundedQaCascade {
            max_escalation_percent: 50,
            max_escalations_per_minute: 10,
            min_passage_chars: 10,
            escalation_timeout_ms: 4000,
        };
        let now = Instant::now();
        let mut budget = Budget::default();
        for _ in 0..3 {
            budget.observe(config);
        }
        assert!(!budget.reserve(config, now, true));
        budget.observe(config);
        assert!(budget.reserve(config, now, true));
        assert!(!budget.reserve(config, now, true));
        assert!(budget.reserve(config, now, false));
    }
}
