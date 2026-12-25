//! The way one message took, drawn like branches in a history. The main line is
//! your server, with the local model on it. The cloud is a branch: it is given a
//! copy, and its answer is merged back in. A branch that was not used, or that
//! got no response, ends where it is.

use dioxus::prelude::*;

use crate::choice::{Choice, ModelOption};
use crate::common::Icon;
use crate::icons;
use crate::overview::LogLines;
use crate::request_log::{data_label, LogEntry};
use crate::types::{
    no_response, FailedModel, Phase, PiiState, Preview, PrivacyView, Provider, RouteInfo,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ModelsStatus {
    Loading,
    Loaded,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Ahead,
    Now,
    Done,
    /// A way that was open and not taken.
    Unused,
    /// Something to look at: no response, or personal data left as it was.
    Bad,
}

impl Mark {
    fn class(self) -> &'static str {
        match self {
            Mark::Ahead => "ahead",
            Mark::Now => "now",
            Mark::Done => "done",
            Mark::Unused => "unused",
            Mark::Bad => "bad",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    mark: Mark,
    label: String,
    value: String,
    /// Whose model it happened at, if at a model.
    side: Option<Provider>,
}

impl Step {
    fn new(mark: Mark, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            mark,
            label: label.into(),
            value: value.into(),
            side: None,
        }
    }

    fn on(self, side: Provider) -> Self {
        Self {
            side: Some(side),
            ..self
        }
    }
}

fn list_types(types: &[String]) -> String {
    let mut names: Vec<String> = types.iter().map(|t| data_label(t)).collect();
    names.dedup();
    let list = names.join(", ");
    let mut letters = list.chars();
    letters.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn details(count: u32) -> String {
    format!("{count} detail{}", if count == 1 { "" } else { "s" })
}

/// The gateway's reason for its choice, in as few words as it takes.
fn why(reason: &str) -> String {
    let reason = reason.trim().trim_end_matches('.');
    let short = match reason {
        "Local model selected by the default routing policy"
        | "No measured model matched this request; used the configured local default" => {
            "The local model is the default"
        }
        "Lowest measured generation cost among available models meeting quality and first-text latency targets" => {
            "The cheapest one that is good and fast enough"
        }
        "Local model selected manually" | "Cloud model selected manually" => "You chose it",
        "Personal data could not be redacted reliably; kept on the local model" => {
            "The personal data could not be masked safely"
        }
        "Possible prompt injection; kept on the local model" => "It may be a prompt injection",
        _ => "",
    };
    if !short.is_empty() {
        return short.into();
    }
    if reason.starts_with("Model ") && reason.ends_with(" requested") {
        return "You chose it".into();
    }
    if let Some(types) = reason
        .strip_prefix("Contains ")
        .and_then(|rest| rest.strip_suffix("; policy keeps it local"))
    {
        let types: Vec<String> = types.split(", ").map(String::from).collect();
        return format!("{}: your rules keep it here", list_types(&types));
    }
    reason.into()
}

fn asked_the_cloud(route: &RouteInfo) -> bool {
    let cloud = |failed: &FailedModel| failed.side() == Provider::Cloud;
    route.provider == Some(Provider::Cloud) || route.failed.iter().any(cloud)
}

/// Where the message went in a few words, and the reason.
fn outcome(phase: Phase, route: &RouteInfo, choice: &Choice) -> (&'static str, String) {
    let headline = match (route.provider, phase, choice.side()) {
        (_, Phase::Failed, _) => "Not answered",
        // It was sent out first, so it did not simply stay.
        (Some(Provider::Local), ..) if asked_the_cloud(route) => "Answered on your server",
        (Some(Provider::Local), ..) => "Stayed on your server",
        (Some(Provider::Cloud), ..) => "Went to the cloud",
        (_, Phase::Sending | Phase::Analyzing, _) => "Checking…",
        (_, Phase::Analyzed, _) => "Choosing a model…",
        (_, _, Some(Provider::Local)) => "Stays on your server",
        (_, _, Some(Provider::Cloud)) => "Goes to the cloud",
        _ => "Local or cloud",
    };
    let reason = match route.provider {
        Some(_) => no_response(&route.failed).unwrap_or_else(|| why(&route.reason)),
        None => String::new(),
    };
    (headline, reason)
}

fn checked(pii: &PiiState) -> Step {
    let value = match (pii.found, pii.types.is_empty()) {
        (false, _) => "No personal data".to_string(),
        (true, true) => "Personal data".to_string(),
        (true, false) => list_types(&pii.types),
    };
    Step::new(Mark::Done, "Checked", value)
}

/// The model that would be tried first on each side.
struct Names<'a> {
    local: &'a str,
    /// Without one there is no other way.
    cloud: Option<&'a str>,
}

fn steps(phase: Phase, route: &RouteInfo, choice: &Choice, names: Names) -> Vec<Step> {
    let checking = matches!(phase, Phase::Sending | Phase::Analyzing);
    let pii = route.pii.as_ref().filter(|_| !checking);
    let found = pii.is_some_and(|p| p.found);
    let masked = pii.map_or(0, |p| p.redacted);
    let took = route.provider;
    let mut steps = Vec::new();

    // Nothing to show for the steps that a failed request never got to.
    if took.is_none() && phase == Phase::Failed {
        if let Some(pii) = pii {
            steps.push(checked(pii));
        }
        steps.push(Step::new(Mark::Bad, "Not answered", ""));
        return steps;
    }

    steps.push(match pii {
        None if checking => Step::new(Mark::Now, "Checking", ""),
        None => Step::new(Mark::Ahead, "Check", "Personal data"),
        Some(pii) => checked(pii),
    });
    if !route.injection_signals.is_empty() {
        let signals = route.injection_signals.join(", ");
        steps.push(Step::new(Mark::Bad, "Possible prompt injection", signals));
    }
    match (took, masked, found) {
        (None, _, false) if pii.is_some() => {}
        (None, ..) => steps.push(Step::new(Mark::Ahead, "Mask", "")),
        (_, 1.., _) => steps.push(Step::new(Mark::Done, "Masked", details(masked))),
        (_, 0, true) if asked_the_cloud(route) => {
            steps.push(Step::new(Mark::Bad, "Nothing masked", ""));
        }
        _ => {}
    }

    if took == Some(Provider::Local) && names.cloud.is_some() && !asked_the_cloud(route) {
        steps.push(Step::new(Mark::Unused, "Cloud", "Not used").on(Provider::Cloud));
    }
    for failed in &route.failed {
        steps.push(Step::new(Mark::Bad, failed.name(), "No answer").on(failed.side()));
    }
    let answering = match phase {
        Phase::Complete => Mark::Done,
        Phase::Failed => Mark::Bad,
        _ => Mark::Now,
    };
    let cloud = names.cloud.unwrap_or("Not set up");
    match took {
        Some(side) => {
            let first = match side {
                Provider::Local => names.local,
                Provider::Cloud => cloud,
            };
            let name = [route.model.as_str(), first]
                .into_iter()
                .find(|name| !name.is_empty())
                .unwrap_or_default();
            steps.push(Step::new(answering, name, "").on(side));
        }
        None => {
            // Both ways are open until one is chosen.
            let asked = choice.side();
            if asked != Some(Provider::Cloud) {
                steps.push(Step::new(Mark::Ahead, names.local, "").on(Provider::Local));
            }
            if asked == Some(Provider::Cloud) || (asked.is_none() && names.cloud.is_some()) {
                steps.push(Step::new(Mark::Ahead, cloud, "").on(Provider::Cloud));
            }
        }
    }

    match (took, masked, phase) {
        (None, ..) if pii.is_some() && !found => {}
        (None, ..) => steps.push(Step::new(Mark::Ahead, "Put back", "")),
        (_, 0, _) => {}
        (_, _, Phase::Complete) => {
            steps.push(Step::new(Mark::Done, "Put back", details(masked)));
        }
        _ => steps.push(Step::new(Mark::Ahead, "Put back", details(masked))),
    }
    steps.push(match phase {
        Phase::Complete => Step::new(Mark::Done, "Answered", ""),
        Phase::Failed => Step::new(Mark::Bad, "Not answered", ""),
        _ => Step::new(Mark::Ahead, "Answer", ""),
    });
    steps
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Ahead,
    Unused,
    Home,
    Cloud,
}

impl Tone {
    fn class(self) -> &'static str {
        match self {
            Tone::Ahead => "ahead",
            Tone::Unused => "unused",
            Tone::Home => "home",
            Tone::Cloud => "cloud",
        }
    }
}

/// A line from its lane at one step to its lane at the next step. The main line
/// is lane 0 and the branch to the cloud is lane 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Link {
    from: usize,
    to: usize,
    tone: Tone,
}

fn lane(step: &Step) -> usize {
    usize::from(step.side == Some(Provider::Cloud))
}

/// The lines between each step and the one after it.
fn links(steps: &[Step]) -> Vec<Vec<Link>> {
    let mut gaps = vec![Vec::new(); steps.len().saturating_sub(1)];
    let tone = |to: &Step, tone| match to.mark {
        Mark::Ahead => Tone::Ahead,
        Mark::Unused => Tone::Unused,
        _ => tone,
    };
    let main: Vec<usize> = (0..steps.len()).filter(|&i| lane(&steps[i]) == 0).collect();
    for ends in main.windows(2) {
        for gap in &mut gaps[ends[0]..ends[1]] {
            gap.push(Link {
                from: 0,
                to: 0,
                tone: tone(&steps[ends[1]], Tone::Home),
            });
        }
    }
    // The branch runs from the step before the models to the step after them.
    for at in (0..steps.len()).filter(|&i| lane(&steps[i]) == 1) {
        let own = |i: &usize| steps[*i].side.is_none();
        let (Some(start), Some(end)) = ((0..at).rev().find(own), (at..steps.len()).find(own))
        else {
            continue;
        };
        for (gap, lines) in gaps.iter_mut().enumerate().take(end).skip(start) {
            let after = gap >= at;
            // Nothing came back from it.
            if after && matches!(steps[at].mark, Mark::Bad | Mark::Unused) {
                break;
            }
            let link = Link {
                from: usize::from(gap != start),
                to: usize::from(gap + 1 != end),
                tone: tone(if after { &steps[end] } else { &steps[at] }, Tone::Cloud),
            };
            // Several models on one branch share the way to the first of them.
            if !lines.iter().any(|l| (l.from, l.to) == (link.from, link.to)) {
                lines.push(link);
            }
        }
    }
    gaps
}

/// The first lane, the space to the second, and the height of a step on one
/// line; style.css puts the dots in the same places.
const LEFT: usize = 15;
const LANE: usize = 34;
const ROW: usize = 48;

fn path(link: Link) -> String {
    let (a, b) = (LEFT + link.from * LANE, LEFT + link.to * LANE);
    if a == b {
        format!("M{a} 0V{ROW}")
    } else {
        format!("M{a} 0C{a} 28 {b} 20 {b} {ROW}")
    }
}

/// With only one step on the branch and none beside it, the steps it leaves
/// from and stops at are longer, so that it is as long as next to the local
/// model.
fn stretched(steps: &[Step]) -> Vec<bool> {
    let on = |side| steps.iter().filter(|s| s.side == Some(side)).count();
    let alone = on(Provider::Local) == 0 && on(Provider::Cloud) == 1;
    let cloud = |i: usize| steps.get(i).is_some_and(|s| lane(s) == 1);
    (0..steps.len())
        .map(|i| alone && (cloud(i) || cloud(i + 1)))
        .collect()
}

fn segments(text: &str, needles: &[String]) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        let next = needles
            .iter()
            .filter(|n| !n.is_empty())
            .filter_map(|n| rest.find(n.as_str()).map(|i| (i, n.len())))
            .min_by_key(|&(i, len)| (i, std::cmp::Reverse(len)));
        let Some((start, len)) = next else {
            break;
        };
        if start > 0 {
            out.push((rest[..start].to_string(), false));
        }
        out.push((rest[start..start + len].to_string(), true));
        rest = &rest[start + len..];
    }
    if !rest.is_empty() {
        out.push((rest.to_string(), false));
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Seen {
    Written,
    Sent,
    Shown,
}

/// The same message as written, as sent and as answered, with what was masked
/// marked in each.
#[component]
fn SeenByModel(view: PrivacyView) -> Element {
    let mut tab = use_signal(|| Seen::Sent);
    let values: Vec<String> = view.masked.iter().map(|m| m.value.clone()).collect();
    let placeholders: Vec<String> = view.masked.iter().map(|m| m.placeholder.clone()).collect();
    let (text, needles, mark) = match tab() {
        Seen::Written => (&view.prompt, values, "value"),
        Seen::Sent => (&view.upstream_text, placeholders, "placeholder"),
        Seen::Shown => (&view.reply, values, "value"),
    };
    rsx! {
        div { class: "segmented", role: "radiogroup", "aria-label": "Version of the message",
            for (value, label) in [(Seen::Written, "You wrote"), (Seen::Sent, "Model saw"), (Seen::Shown, "You got")] {
                button { key: "{label}", r#type: "button", role: "radio", class: if tab() == value { "selected" }, "aria-checked": "{tab() == value}", onclick: move |_| tab.set(value), "{label}" }
            }
        }
        p { class: "seen-text",
            for (index, (part, hit)) in segments(text, &needles).into_iter().enumerate() {
                if hit { mark { key: "{index}", class: mark, "{part}" } } else { span { key: "{index}", "{part}" } }
            }
        }
    }
}

#[component]
fn History(steps: Vec<Step>) -> Element {
    let mut links = links(&steps).into_iter();
    let stretched = stretched(&steps);
    let mut beside = 0;
    let rows = steps.iter().enumerate().map(|(index, step)| {
        let lines = links.next().unwrap_or_default();
        let lane = lane(step);
        // The text starts after the outermost line that passes it.
        let text = lane.max(beside);
        beside = lines.iter().map(|l| l.to).max().unwrap_or(0);
        let place = step.side.map(|side| match side {
            Provider::Local => ("local", "Local", icons::SERVER),
            Provider::Cloud => ("cloud", "Cloud", icons::CLOUD),
        });
        let class = place.map_or("", |(class, ..)| class);
        rsx! {
            li { key: "{index}", class: "step {step.mark.class()} {class}", class: if stretched[index] { "stretched" }, style: "--row:{index};--lane:{lane};--text-lane:{text}",
                if !lines.is_empty() {
                    svg { class: "links", view_box: "0 0 64 {ROW}", preserve_aspect_ratio: "none", "aria-hidden": "true",
                        for (n, link) in lines.into_iter().enumerate() {
                            path { key: "{n}", class: link.tone.class(), d: path(link) }
                        }
                    }
                }
                i { class: "dot {class}", if let Some((.., icon)) = place { Icon { d: icon } } }
                b { "{step.label}" }
                if !step.value.is_empty() {
                    span { "{step.value}" }
                } else if let Some((_, name, _)) = place {
                    span { class: "sr-only", "{name}" }
                }
            }
        }
    });
    rsx! { ol { class: "steps", {rows} } }
}

#[component]
pub fn RoutePanel(
    phase: Phase,
    route: RouteInfo,
    preview: Option<Preview>,
    /// The message this is about, when it is not the latest one.
    message: String,
    choice: Choice,
    models: Vec<ModelOption>,
    models_status: ModelsStatus,
    log: Option<LogEntry>,
    on_close: EventHandler<()>,
) -> Element {
    let unnamed = match models_status {
        ModelsStatus::Loading => "Loading…",
        ModelsStatus::Error => "Could not load the models",
        ModelsStatus::Loaded => "Not set up",
    };
    let names = Names {
        local: choice.first_on(Provider::Local, &models).unwrap_or(unnamed),
        cloud: choice
            .first_on(Provider::Cloud, &models)
            .or((models_status != ModelsStatus::Loaded).then_some(unnamed)),
    };
    let (headline, reason) = outcome(phase, &route, &choice);
    let steps = steps(phase, &route, &choice, names);
    let preview = preview.filter(|_| phase == Phase::Complete);
    let hidden = preview
        .as_ref()
        .is_some_and(|p| p.omitted.as_deref() == Some("unsafe"));

    rsx! {
        aside { class: "route-panel", "aria-label": "How this message was routed",
            header {
                h2 { "{headline}" }
                button { r#type: "button", class: "icon-button", "aria-label": "Close route details", title: "Close", onclick: move |_| on_close.call(()), Icon { d: icons::CLOSE } }
            }
            div { class: "route-scroll",
                if !message.is_empty() { p { class: "route-message", "{message}" } }
                p { class: "route-why", "{reason}" }
                History { steps }
                if let Some(view) = preview.and_then(|p| p.view) {
                    section {
                        h3 { "What the model saw" }
                        SeenByModel { view }
                    }
                }
                if hidden { p { class: "flag", "The text sent may still hold personal data, so it is not shown here." } }
                if let Some(log) = log {
                    details { class: "fold",
                        summary { "Technical log" }
                        LogLines { lines: log.lines }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(provider: Provider, types: &[&str], redacted: u32) -> RouteInfo {
        RouteInfo {
            provider: Some(provider),
            model: "answering-model".into(),
            pii: Some(PiiState {
                found: !types.is_empty(),
                types: types.iter().map(|t| t.to_string()).collect(),
                redacted,
            }),
            ..Default::default()
        }
    }

    fn steps(phase: Phase, route: &RouteInfo, choice: &str, cloud: Option<&str>) -> Vec<Step> {
        let names = Names {
            local: "small",
            cloud,
        };
        super::steps(phase, route, &Choice::read(choice), names)
    }

    fn failed(provider: &str, model: &str) -> FailedModel {
        FailedModel {
            provider: provider.into(),
            model: model.into(),
        }
    }

    fn labels(phase: Phase, route: &RouteInfo, choice: &str) -> Vec<String> {
        steps(phase, route, choice, Some("big"))
            .iter()
            .map(|s| format!("{} {}", s.label, s.value).trim().to_string())
            .collect()
    }

    #[test]
    fn a_step_is_there_only_when_it_happened() {
        let clean = sent(Provider::Local, &[], 0);
        assert_eq!(
            labels(Phase::Complete, &clean, "auto"),
            [
                "Checked No personal data",
                "Cloud Not used",
                "answering-model",
                "Answered"
            ]
        );
        let masked = sent(Provider::Cloud, &["email"], 2);
        assert_eq!(
            labels(Phase::Complete, &masked, "auto"),
            [
                "Checked Email",
                "Masked 2 details",
                "answering-model",
                "Put back 2 details",
                "Answered"
            ]
        );
    }

    fn link(from: usize, to: usize, tone: Tone) -> Link {
        Link { from, to, tone }
    }

    fn lanes(steps: &[Step]) -> Vec<usize> {
        steps.iter().map(lane).collect()
    }

    #[test]
    fn the_cloud_is_a_branch_that_leaves_one_step_and_is_merged_at_the_next() {
        let cloud = sent(Provider::Cloud, &[], 0);
        let steps = steps(Phase::Complete, &cloud, "auto", Some("big"));
        assert_eq!(lanes(&steps), [0, 1, 0]);
        assert_eq!(
            links(&steps),
            [
                [link(0, 0, Tone::Home), link(0, 1, Tone::Cloud)],
                [link(0, 0, Tone::Home), link(1, 0, Tone::Cloud)],
            ]
        );
    }

    #[test]
    fn a_branch_is_as_long_without_the_local_model_as_next_to_it() {
        let idle = RouteInfo::default();
        let length = |selection| {
            let steps = steps(Phase::Idle, &idle, selection, Some("big"));
            let longer = stretched(&steps).iter().filter(|s| **s).count();
            // Two stretched steps are half a step longer each.
            steps.len() * 2 + longer
        };
        assert_eq!(length("cloud"), length("auto"));
    }

    #[test]
    fn the_local_model_is_on_the_main_line_and_the_unused_branch_ends() {
        let local = sent(Provider::Local, &[], 0);
        let both = steps(Phase::Complete, &local, "auto", Some("big"));
        assert_eq!(lanes(&both), [0, 1, 0, 0]);
        assert_eq!(links(&both)[0][1], link(0, 1, Tone::Unused));
        assert_eq!(links(&both)[1], [link(0, 0, Tone::Home)]);
        // Without a cloud model there is no other way.
        let alone = steps(Phase::Complete, &local, "auto", None);
        assert_eq!(lanes(&alone), [0, 0, 0]);
    }

    #[test]
    fn a_line_is_only_drawn_as_far_as_the_message_has_come() {
        let cloud = sent(Provider::Cloud, &[], 0);
        let steps = steps(Phase::Generating, &cloud, "auto", Some("big"));
        assert_eq!(links(&steps)[0][1], link(0, 1, Tone::Cloud));
        assert_eq!(links(&steps)[1][1], link(1, 0, Tone::Ahead));
    }

    #[test]
    fn a_message_without_an_answer_says_so_first() {
        let route = RouteInfo {
            failed: vec![failed("cloud", "big")],
            ..sent(Provider::Cloud, &[], 0)
        };
        let (headline, reason) = outcome(Phase::Failed, &route, &Choice::Auto);
        assert_eq!(headline, "Not answered");
        assert_eq!(reason, "big could not answer");
    }

    #[test]
    fn personal_data_that_left_unmasked_is_pointed_out() {
        let bare = sent(Provider::Cloud, &["address"], 0);
        let steps = steps(Phase::Complete, &bare, "auto", Some("big"));
        assert_eq!(
            (steps[1].mark, steps[1].label.as_str()),
            (Mark::Bad, "Nothing masked")
        );
    }

    #[test]
    fn everything_is_ahead_before_a_message_is_sent() {
        let idle = RouteInfo::default();
        let all = steps(Phase::Idle, &idle, "auto", Some("big"));
        assert!(all.iter().all(|s| s.mark == Mark::Ahead));
        assert_eq!(lanes(&all), [0, 0, 0, 1, 0, 0]);
        // Without a cloud model there is nothing to choose.
        let alone = steps(Phase::Idle, &idle, "auto", None);
        assert_eq!(lanes(&alone), [0; 5]);
        assert_eq!(
            outcome(Phase::Idle, &idle, &Choice::read("cloud")).0,
            "Goes to the cloud"
        );
    }

    #[test]
    fn each_model_that_does_not_respond_is_a_step_of_its_own() {
        let route = RouteInfo {
            failed: vec![failed("cloud", "big"), failed("cloud", "bigger")],
            ..sent(Provider::Local, &[], 0)
        };
        assert_eq!(
            labels(Phase::Complete, &route, "auto"),
            [
                "Checked No personal data",
                "big No answer",
                "bigger No answer",
                "answering-model",
                "Answered"
            ]
        );
        // Their branch ends there, and the main line goes on.
        let steps = steps(Phase::Complete, &route, "auto", Some("big"));
        assert_eq!(lanes(&steps), [0, 1, 1, 0, 0]);
        assert_eq!(links(&steps)[0][1..], [link(0, 1, Tone::Cloud)]);
        assert_eq!(links(&steps)[1][1..], [link(1, 1, Tone::Cloud)]);
        assert_eq!(links(&steps)[2], [link(0, 0, Tone::Home)]);
        let (headline, reason) = outcome(Phase::Complete, &route, &Choice::Auto);
        assert_eq!(headline, "Answered on your server");
        assert_eq!(reason, "big and bigger could not answer");
    }

    #[test]
    fn a_model_steps_in_on_the_same_line() {
        let cloud = RouteInfo {
            failed: vec![failed("cloud", "big")],
            ..sent(Provider::Cloud, &[], 0)
        };
        let at_cloud = steps(Phase::Generating, &cloud, "auto", Some("big"));
        assert_eq!(lanes(&at_cloud), [0, 1, 1, 0]);
        assert_eq!(links(&at_cloud)[1][1..], [link(1, 1, Tone::Cloud)]);
        assert_eq!(links(&at_cloud)[2][1..], [link(1, 0, Tone::Ahead)]);
        assert!(stretched(&at_cloud).iter().all(|longer| !longer));

        let local = RouteInfo {
            failed: vec![failed("local", "small")],
            ..sent(Provider::Local, &[], 0)
        };
        assert_eq!(
            labels(Phase::Complete, &local, "auto"),
            [
                "Checked No personal data",
                "Cloud Not used",
                "small No answer",
                "answering-model",
                "Answered"
            ]
        );
        assert_eq!(
            outcome(Phase::Complete, &local, &Choice::Auto).0,
            "Stayed on your server"
        );
    }

    #[test]
    fn an_answer_from_before_there_were_several_models_still_says_which_side_failed() {
        let route = RouteInfo {
            failed: vec![failed("cloud", "")],
            ..sent(Provider::Local, &[], 0)
        };
        assert_eq!(
            labels(Phase::Complete, &route, "auto")[1],
            "Cloud No answer"
        );
    }

    #[test]
    fn reasons_are_short_and_unknown_ones_are_kept() {
        assert_eq!(
            why("Local model selected by the default routing policy."),
            "The local model is the default"
        );
        assert_eq!(
            why("Contains credit_card, email; policy keeps it local."),
            "Credit card, email: your rules keep it here"
        );
        assert_eq!(why("Model big requested."), "You chose it");
        assert_eq!(why("Something new."), "Something new");
    }

    #[test]
    fn segments_mark_every_masked_value_and_keep_the_text() {
        let needles = vec!["Ann".to_string(), "Ann Lee".to_string(), String::new()];
        let parts = segments("Ann Lee and Ann", &needles);
        assert_eq!(
            parts,
            [
                ("Ann Lee".to_string(), true),
                (" and ".to_string(), false),
                ("Ann".to_string(), true),
            ]
        );
    }
}
