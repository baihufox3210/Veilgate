use veilgate_config::routing::{MeasuredStrategy, Target};
use veilgate_core::model::Locality;
use veilgate_routing::{Route, RuleEngine, Selection};

use super::{ChatRequest, Context, Disposition, Intent, RequestClassification};

pub(super) fn select(
    engine: &RuleEngine,
    request: &ChatRequest,
    classification: &RequestClassification,
    mut legacy: Route,
    cloud_allowed: bool,
) -> Route {
    let Some(config) = engine.config().measured_auto.as_ref() else {
        return legacy;
    };
    if request.provider_selection != Selection::Auto || request.model.is_some() {
        return legacy;
    }
    let evidence = config.strategy == MeasuredStrategy::Evidence;
    if evidence {
        legacy.rule = Some("auto.evidence_default".into());
        legacy.reason = "No measured model matched this request; used the configured local default.".into();
    } else if (legacy.locality() == Locality::Local && legacy.rule.is_some())
        || matches!(classification.intent, Intent::Explain | Intent::Create | Intent::Compare)
    {
        return legacy;
    }
    if classification.context != Context::Standalone
        || classification.disposition != Disposition::Ready
        || !classification.requirements.is_empty()
        || !classification.secondary_intents.is_empty()
        || classification.operation.is_some()
        || request.messages.iter().filter(|message| message.role == "user").count() != 1
        || request.messages.iter().any(|message| matches!(message.role.as_str(), "assistant" | "tool"))
    {
        return legacy;
    }
    let Ok(intent) = serde_json::to_value(classification.intent) else {
        return legacy;
    };

    let mut best = None;
    for profile in &config.profiles {
        if intent.as_str() != Some(profile.intent.as_str())
            || profile.samples < config.min_samples
            || classification.context_chars > profile.max_context_chars
            || profile.quality < config.min_quality
            || profile.first_text_p95_ms > config.max_first_text_p95_ms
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
            && (!cloud_allowed || (!evidence && !same_model(&route, &legacy)))
        {
            continue;
        }
        let order = (
            profile.generation_cost_usd,
            profile.first_text_p95_ms,
        );
        let baseline = same_model(&route, &legacy);
        if best.as_ref().is_none_or(|(best_order, best_is_legacy, _)| {
            order < *best_order || (order == *best_order && baseline && !best_is_legacy)
        }) {
            best = Some((order, baseline, route));
        }
    }

    match best {
        Some((_, baseline, mut route)) if evidence || !baseline => {
            route.reason = "Lowest measured generation cost among available models meeting quality and first-text latency targets.".into();
            route.rule = Some(if evidence { "auto.evidence" } else { "auto.measured" }.into());
            route
        }
        _ => legacy,
    }
}

fn same_model(left: &Route, right: &Route) -> bool {
    left.provider.name == right.provider.name && left.model.id == right.model.id
}
