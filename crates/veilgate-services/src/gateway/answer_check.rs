use veilgate_core::model::Locality;
use veilgate_routing::{Route, Selection};

use super::helpers::message_texts;
use super::learned::Standing;
use super::prepared::PreparedChat;
use super::{ChatRequest, GatewayService, Intent, RequestClassification};

const VERBATIM: [&str; 9] = [
    "逐字摘錄",
    "逐字引用",
    "逐字擷取",
    "原文摘錄",
    "原文照抄",
    "一字不漏",
    "verbatim",
    "word for word",
    "exact quote",
];
const ABSTENTIONS: [&str; 11] = [
    "資料不足",
    "資訊不足",
    "找不到答案",
    "找不到",
    "無法回答",
    "沒有答案",
    "insufficientinformation",
    "notenoughinformation",
    "notfound",
    "idontknow",
    "icannotanswer",
];

fn squash(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn may_need_another(intent: Intent) -> bool {
    matches!(intent, Intent::Extract | Intent::Unknown)
}

fn defect(request: &ChatRequest, intent: Intent, answer: &str) -> Option<&'static str> {
    if answer.trim().is_empty() {
        return Some("was empty");
    }
    if intent != Intent::Extract {
        return None;
    }
    let squashed = squash(answer);
    if ABSTENTIONS.contains(&squashed.as_str()) {
        return Some("found no answer");
    }
    let asked = request
        .messages
        .iter()
        .rfind(|m| m.role == "user")
        .map(|m| {
            message_texts(std::slice::from_ref(m))
                .join("\n")
                .to_lowercase()
        })?;
    let texts: Vec<_> = message_texts(&request.messages)
        .iter()
        .map(|text| squash(text))
        .collect();
    let quoted = answer.lines().all(|line| {
        let line = line.trim_start_matches(|c: char| c.is_ascii_digit() || " .-*•、)".contains(c));
        let line = squash(line);
        texts.iter().any(|text| text.contains(&line))
    });
    (VERBATIM.iter().any(|word| asked.contains(word)) && !quoted)
        .then_some("was not a verbatim quote")
}

impl GatewayService {
    pub(super) fn may_check_answer(&self, request: &ChatRequest, intent: Intent) -> bool {
        may_need_another(intent)
            && request.provider_selection == Selection::Auto
            && self.engine.default_route(Locality::Cloud).is_some()
    }

    pub(super) fn checks_answer(
        &self,
        request: &ChatRequest,
        prepared: &PreparedChat,
        intent: Intent,
    ) -> bool {
        self.learns().is_some()
            && may_need_another(intent)
            && prepared.locality() == Locality::Local
            && request.provider_selection == Selection::Auto
            && request.model.as_deref().is_none_or(str::is_empty)
            && request.replaces.is_none()
            && request.agent.is_none()
            && request.tools.is_empty()
            && request.toolset.as_ref().is_none_or(|t| t.is_empty())
            && !request.background.stays_here
            && self.cloud_allowed(&prepared.analysis)
    }

    pub(super) fn second_opinion(
        &self,
        request: &ChatRequest,
        classification: &RequestClassification,
        prepared: &PreparedChat,
        answer: &str,
    ) -> Option<PreparedChat> {
        let defect = defect(request, classification.intent, answer)?;
        let picked = self.pick(
            self.learns()?,
            request,
            classification,
            super::learned::task(request, classification),
            &[Locality::Cloud],
        )?;
        if picked.standing == Standing::Weak
            || !self.health.responds(&picked.route)
            || (self.settings.enforce_model_capabilities
                && classification
                    .incompatible_payload(&picked.route.model)
                    .is_some())
        {
            return None;
        }
        let route = Route {
            reason: format!(
                "The answer of {} {defect}; asked {}.",
                prepared.public_model(),
                picked.route.model.public_id()
            ),
            rule: Some("auto.answer_check".into()),
            ..picked.route
        };
        Some(PreparedChat {
            provider: self.provider_for(&route).ok()?,
            route,
            ..prepared.clone()
        })
    }
}
