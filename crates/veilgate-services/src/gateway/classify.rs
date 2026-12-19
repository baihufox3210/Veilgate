//! Read-only request classification. These observations do not authorize egress.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use veilgate_config::routing::{ModelCapability, ModelConfig};
use veilgate_core::message::ChatMessage;
use veilgate_core::model::Locality;
use veilgate_routing::{RuleEngine, Selection};

use super::ChatRequest;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Intent {
    Summarize,
    Translate,
    Rewrite,
    Extract,
    Retrieve,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Context {
    Standalone,
    PriorConversation,
    PreviousAnswer,
    MissingReference,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Requirement {
    Image,
    Audio,
    File,
    OtherInput,
    ExternalLookup,
    ToolExecution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Ready,
    NeedsClarification,
    NeedsCapabilityCheck,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestClassification {
    pub version: u8,
    pub intent: Intent,
    pub context: Context,
    pub reference_turn_index: Option<usize>,
    pub requirements: Vec<Requirement>,
    pub disposition: Disposition,
    pub current_user_chars: usize,
    pub context_chars: usize,
}

fn starts_with_action(text: &str, english: &[&str], chinese: &[&str]) -> bool {
    chinese.iter().any(|word| text.starts_with(word))
        || english.iter().any(|word| {
            text.strip_prefix(word).is_some_and(|rest| {
                rest.chars()
                    .next()
                    .is_none_or(|ch| !ch.is_alphanumeric() && ch != '_')
            })
        })
}

fn intent(text: &str) -> Intent {
    let text = text.trim_start();
    let text = text.strip_prefix("please ").unwrap_or(text);
    let text = text
        .strip_prefix("請幫我")
        .or_else(|| text.strip_prefix("幫我"))
        .or_else(|| text.strip_prefix("請"))
        .unwrap_or(text)
        .trim_start();
    for (kind, english, chinese) in [
        (
            Intent::Summarize,
            &["summarize", "summarise", "write a summary"][..],
            &["摘要", "總結", "整理重點"][..],
        ),
        (Intent::Translate, &["translate"][..], &["翻譯", "譯成"][..]),
        (
            Intent::Rewrite,
            &["rewrite", "rephrase", "proofread"][..],
            &["改寫", "潤飾", "校對"][..],
        ),
        (
            Intent::Extract,
            &["extract"][..],
            &["擷取", "抽取", "提取"][..],
        ),
        (
            Intent::Retrieve,
            &["look up", "search for", "find the latest"][..],
            &["查詢", "上網查", "搜尋"][..],
        ),
    ] {
        if starts_with_action(text, english, chinese) {
            return kind;
        }
    }
    Intent::Unknown
}

fn is_continuation(text: &str) -> bool {
    matches!(
        text.trim()
            .trim_end_matches(['。', '！', '？', '.', '!', '?']),
        "繼續" | "接著" | "然後呢" | "下一步" | "continue" | "go on" | "keep going"
    )
}

fn context(instruction: &str, history: &[ChatMessage]) -> (Context, Option<usize>) {
    let reference = if is_continuation(instruction) {
        Context::PriorConversation
    } else if [
        "上一則回答",
        "上一個回答",
        "剛才的回答",
        "剛才第二段",
        "上個回答",
        "your previous answer",
        "your last answer",
    ]
    .iter()
    .any(|reference| instruction.contains(reference))
    {
        Context::PreviousAnswer
    } else {
        return (Context::Standalone, None);
    };

    let index = history.iter().rposition(|message| {
        let eligible = message.role == "assistant"
            || (reference == Context::PriorConversation && message.role == "user");
        eligible
            && super::helpers::message_texts(std::slice::from_ref(message))
                .iter()
                .any(|text| {
                    !text.trim().is_empty()
                        && (message.role == "assistant" || !is_continuation(&text.to_lowercase()))
                })
    });
    index.map_or((Context::MissingReference, None), |index| {
        let turn_index = history[..index]
            .iter()
            .filter(|message| matches!(message.role.as_str(), "user" | "assistant"))
            .count();
        (reference, Some(turn_index))
    })
}

pub(super) fn classify(request: &ChatRequest) -> RequestClassification {
    let last_user = request
        .messages
        .iter()
        .rposition(|message| message.role == "user");
    let latest = last_user.map_or(&[][..], |index| &request.messages[index..=index]);
    let history = last_user.map_or(&[][..], |index| &request.messages[..index]);
    let current = super::helpers::message_texts(latest);
    let text = current.join("\n");
    // Use the instruction line to avoid interpreting document content as an action.
    let instruction = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    let intent = intent(&instruction);
    let (context, reference_turn_index) = context(&instruction, history);
    let mut requirements = Vec::new();
    for part in request
        .messages
        .iter()
        .filter_map(|message| message.content.as_array())
        .flatten()
    {
        let requirement = match part.get("type").and_then(Value::as_str) {
            Some("text" | "input_text") => continue,
            Some("image_url" | "input_image" | "image") => Requirement::Image,
            Some("input_audio" | "audio") => Requirement::Audio,
            Some("file" | "input_file") => Requirement::File,
            _ => Requirement::OtherInput,
        };
        if !requirements.contains(&requirement) {
            requirements.push(requirement);
        }
    }
    if intent == Intent::Retrieve {
        requirements.push(Requirement::ExternalLookup);
    }
    if request
        .toolset
        .as_ref()
        .is_some_and(|tools| !tools.is_empty())
    {
        requirements.push(Requirement::ToolExecution);
    }

    let disposition = if context == Context::MissingReference {
        Disposition::NeedsClarification
    } else if !requirements.is_empty() {
        Disposition::NeedsCapabilityCheck
    } else if intent == Intent::Unknown && context == Context::Standalone {
        Disposition::Unknown
    } else {
        Disposition::Ready
    };
    RequestClassification {
        version: 1,
        intent,
        context,
        reference_turn_index,
        requirements,
        disposition,
        current_user_chars: current.iter().map(|text| text.chars().count()).sum(),
        context_chars: super::helpers::message_texts(&request.messages)
            .iter()
            .map(|text| text.chars().count())
            .sum(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateStatus {
    ExcludedBySelection,
    ExcludedByPolicy,
    Unavailable,
    UnsupportedCapability,
    UnverifiedCapability,
    NeedsEgressCheck,
    Eligible,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CandidateAssessment {
    pub locality: Locality,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub status: CandidateStatus,
}

impl Requirement {
    fn model_capability(self) -> Option<ModelCapability> {
        match self {
            Self::Image => Some(ModelCapability::Image),
            Self::Audio => Some(ModelCapability::Audio),
            Self::File => Some(ModelCapability::File),
            Self::ToolExecution => Some(ModelCapability::Tools),
            Self::ExternalLookup | Self::OtherInput => None,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Image => "image input",
            Self::Audio => "audio input",
            Self::File => "file input",
            Self::OtherInput => "unrecognized input type",
            Self::ToolExecution => "tool calls",
            Self::ExternalLookup => "external lookup",
        }
    }

    fn support(self, model: &ModelConfig) -> CandidateStatus {
        match (self.model_capability(), &model.capabilities) {
            (Some(capability), Some(declared)) if declared.contains(&capability) => {
                CandidateStatus::Eligible
            }
            (Some(_), Some(_)) => CandidateStatus::UnsupportedCapability,
            _ => CandidateStatus::UnverifiedCapability,
        }
    }
}

impl RequestClassification {
    pub(super) fn incompatible_payload(&self, model: &ModelConfig) -> Option<Requirement> {
        self.requirements.iter().copied().find(|requirement| {
            // A semantic guess about lookups does not affect transport compatibility.
            *requirement != Requirement::ExternalLookup
                && requirement.support(model) != CandidateStatus::Eligible
        })
    }
}

pub(super) fn assess_candidates(
    engine: &RuleEngine,
    request: &ChatRequest,
    classification: &RequestClassification,
    cloud_blocked: bool,
) -> Vec<CandidateAssessment> {
    [Locality::Local, Locality::Cloud]
        .into_iter()
        .map(|locality| {
            let mut candidate = CandidateAssessment {
                locality,
                provider: None,
                model: None,
                status: CandidateStatus::Unavailable,
            };
            if locality == Locality::Cloud && cloud_blocked {
                candidate.status = CandidateStatus::ExcludedByPolicy;
                return candidate;
            }
            let route = if let Some(name) = request.model.as_deref() {
                let Some((provider, model)) = engine.config().find_model(name) else {
                    return candidate;
                };
                if provider.locality == locality {
                    engine.resolve(&veilgate_config::routing::Target {
                        provider: provider.name.clone(),
                        model: Some(model.id.clone()),
                    })
                } else if cloud_blocked && locality == Locality::Local {
                    engine.default_route(locality)
                } else {
                    candidate.status = CandidateStatus::ExcludedBySelection;
                    return candidate;
                }
            } else {
                if matches!(
                    (request.provider_selection, locality),
                    (Selection::Local, Locality::Cloud) | (Selection::Cloud, Locality::Local)
                ) && !(cloud_blocked && locality == Locality::Local)
                {
                    candidate.status = CandidateStatus::ExcludedBySelection;
                    return candidate;
                }
                engine.default_route(locality)
            };
            let Some(route) = route.filter(|route| engine.is_available(&route.provider.name))
            else {
                return candidate;
            };
            candidate.provider = Some(route.provider.name);
            candidate.model = Some(route.model.public_id().to_owned());
            let mut unverified = false;
            for requirement in &classification.requirements {
                match requirement.support(&route.model) {
                    CandidateStatus::UnsupportedCapability => {
                        candidate.status = CandidateStatus::UnsupportedCapability;
                        return candidate;
                    }
                    CandidateStatus::UnverifiedCapability => unverified = true,
                    _ => {}
                }
            }
            candidate.status = if unverified {
                CandidateStatus::UnverifiedCapability
            } else if locality == Locality::Cloud {
                CandidateStatus::NeedsEgressCheck
            } else {
                CandidateStatus::Eligible
            };
            candidate
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use veilgate_config::routing::RoutingConfig;

    use super::*;

    fn engine(local_capabilities: Value) -> RuleEngine {
        RuleEngine::new(
            RoutingConfig::from_value(json!({
                "providers": [
                    {"name": "desktop", "locality": "local",
                     "models": [{"id": "desktop-model", "capabilities": local_capabilities}]},
                    {"name": "remote", "locality": "cloud",
                     "models": [{"id": "remote-model", "capabilities": ["image"]}]}
                ],
                "defaults": {"local": {"provider": "desktop"}, "cloud": {"provider": "remote"}},
                "analysis": {"provider": "desktop"}
            }))
            .unwrap(),
        )
    }

    #[test]
    fn privacy_and_capability_checks_remain_distinct() {
        let request = ChatRequest::new(vec![ChatMessage {
            role: "user".into(),
            content: json!([
                {"type": "text", "text": "Extract the ticket number"},
                {"type": "image_url", "image_url": {"url": "https://example.com/ticket.png"}}
            ]),
            extra: Default::default(),
        }]);
        let classification = classify(&request);
        for (declared, expected) in [
            (Value::Null, CandidateStatus::UnverifiedCapability),
            (json!([]), CandidateStatus::UnsupportedCapability),
            (json!(["image"]), CandidateStatus::Eligible),
        ] {
            let engine = engine(declared);
            let candidates = assess_candidates(&engine, &request, &classification, false);
            assert_eq!(candidates[0].status, expected);
            assert_eq!(candidates[1].status, CandidateStatus::NeedsEgressCheck);
            let candidates = assess_candidates(&engine, &request, &classification, true);
            assert_eq!(candidates[1].status, CandidateStatus::ExcludedByPolicy);
        }
    }
}
