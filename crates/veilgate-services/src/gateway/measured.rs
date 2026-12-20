use veilgate_config::routing::Target;
use veilgate_core::model::Locality;
use veilgate_routing::{Route, RuleEngine, Selection};

use super::{ChatRequest, Context, Disposition, IntentSource, RequestClassification};

pub(super) fn select(
    engine: &RuleEngine,
    request: &ChatRequest,
    classification: &RequestClassification,
    mut default: Route,
    cloud_allowed: bool,
) -> Route {
    let Some(config) = engine.config().measured_auto.as_ref() else {
        return default;
    };
    if request.provider_selection != Selection::Auto || request.model.is_some() {
        return default;
    }
    let has_privacy_rule = default
        .rule
        .as_deref()
        .is_some_and(|rule| rule.starts_with("privacy."));
    if !has_privacy_rule {
        default.rule = Some("auto.evidence_default".into());
        default.reason =
            "No measured model matched this request; used the configured local default.".into();
    }
    if classification.context != Context::Standalone
        || classification.disposition != Disposition::Ready
        || !classification.requirements.is_empty()
        || !classification.secondary_intents.is_empty()
        || classification.operation.is_some()
        || request
            .messages
            .iter()
            .filter(|message| message.role == "user")
            .count()
            != 1
        || request
            .messages
            .iter()
            .any(|message| matches!(message.role.as_str(), "assistant" | "tool"))
    {
        return default;
    }
    let Ok(intent) = serde_json::to_value(classification.intent) else {
        return default;
    };

    let mut best = None;
    for profile in &config.profiles {
        if intent.as_str() != Some(profile.intent.as_str())
            || profile.samples < config.min_samples
            || !(profile.min_context_chars..=profile.max_context_chars)
                .contains(&classification.context_chars)
            || profile.quality < config.min_quality
            || profile.first_text_p95_ms > config.max_first_text_p95_ms
            || profile.grounded_evidence.is_some_and(|rule| {
                classification.grounded_evidence.is_none_or(|evidence| {
                    evidence.priority(rule.ambiguity_weight) < rule.min_priority
                })
            })
            || !engine.is_available(&profile.provider)
        {
            continue;
        }
        let Some(route) = engine.resolve(&Target {
            provider: profile.provider.clone(),
            model: Some(profile.model.clone()),
        }) else {
            continue;
        };
        if route.locality() == Locality::Cloud
            && (!cloud_allowed || classification.intent_source == IntentSource::LocalModel)
        {
            continue;
        }
        let order = (profile.generation_cost_usd, profile.first_text_p95_ms);
        let baseline = same_model(&route, &default);
        if best
            .as_ref()
            .is_none_or(|(best_order, best_is_default, _, _)| {
                order < *best_order || (order == *best_order && baseline && !best_is_default)
            })
        {
            best = Some((order, baseline, route, profile.grounded_evidence.is_some()));
        }
    }

    match best {
        Some((_, _, mut route, uses_grounded_evidence)) => {
            if has_privacy_rule {
                route.reason = default.reason;
                route.rule = default.rule;
            } else {
                route.reason = if uses_grounded_evidence {
                    "The passage evidence and length meet this model's measured routing profile."
                } else {
                    "Lowest measured generation cost among available models meeting quality and first-text latency targets."
                }.into();
                route.rule = Some("auto.evidence".into());
            }
            route
        }
        _ => default,
    }
}

fn same_model(left: &Route, right: &Route) -> bool {
    left.provider.name == right.provider.name && left.model.id == right.model.id
}
