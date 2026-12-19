use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::Deserialize;
use veilgate_core::model::Complexity;
use veilgate_privacy::complexity::{CASES_JSON, assess_complexity};
use veilgate_privacy::pii::{
    EVAL_CASES_JSON, FindOptions, find_personal_data, redact_personal_data,
};

#[derive(Deserialize)]
struct Entity {
    kind: String,
    value: String,
}

#[derive(Deserialize)]
struct PiiCase {
    text: String,
    entities: Vec<Entity>,
}

#[derive(Deserialize)]
struct RoutingCase {
    text: String,
    previous: Option<String>,
    label: Complexity,
}

#[derive(Default)]
struct Tally {
    expected: usize,
    found: usize,
    correct: usize,
}

fn ratio(part: usize, whole: usize) -> f64 {
    if whole == 0 {
        1.0
    } else {
        part as f64 / whole as f64
    }
}

fn percent(part: usize, whole: usize) -> String {
    format!("{:.1}%", ratio(part, whole) * 100.0)
}

fn f1(t: &Tally) -> String {
    let p = ratio(t.correct, t.found);
    let r = ratio(t.correct, t.expected);
    if p + r == 0.0 {
        return "0.0%".into();
    }
    format!("{:.1}%", 2.0 * p * r / (p + r) * 100.0)
}

fn timing(mut samples: Vec<Duration>) -> String {
    if samples.is_empty() {
        return "no timing samples".into();
    }
    samples.sort_unstable();
    let mean = samples.iter().sum::<Duration>() / samples.len() as u32;
    let p95 = samples[samples.len() - samples.len() / 20 - 1];
    format!(
        "mean {:.1} µs, p95 {:.1} µs",
        mean.as_secs_f64() * 1e6,
        p95.as_secs_f64() * 1e6
    )
}

fn evaluate_pii(cases: &[PiiCase]) {
    let mut tallies: BTreeMap<String, Tally> = BTreeMap::new();
    let mut misses = Vec::new();
    let mut false_alarms = Vec::new();
    let options = FindOptions::default();
    for case in cases {
        let mut remaining: Vec<(String, String)> = case
            .entities
            .iter()
            .map(|e| (e.kind.clone(), e.value.clone()))
            .collect();
        for e in &case.entities {
            tallies.entry(e.kind.clone()).or_default().expected += 1;
        }
        for m in find_personal_data(&case.text, &options) {
            let tally = tallies.entry(m.kind.clone()).or_default();
            tally.found += 1;
            match remaining
                .iter()
                .position(|(k, v)| *k == m.kind && *v == m.value)
            {
                Some(i) => {
                    tally.correct += 1;
                    remaining.remove(i);
                }
                None => false_alarms.push(format!("{} {:?} in {:?}", m.kind, m.value, case.text)),
            }
        }
        misses.extend(
            remaining
                .into_iter()
                .map(|(k, v)| format!("{k} {v:?} in {:?}", case.text)),
        );
    }

    let total = tallies.values().fold(Tally::default(), |acc, t| Tally {
        expected: acc.expected + t.expected,
        found: acc.found + t.found,
        correct: acc.correct + t.correct,
    });
    println!(
        "Personal data detection ({} texts, {} labelled items)",
        cases.len(),
        total.expected
    );
    println!(
        "  {:<28} {:>8} {:>6} {:>8} {:>10} {:>8} {:>8}",
        "type", "expected", "found", "correct", "precision", "recall", "F1"
    );
    for (kind, t) in tallies.iter().chain([(&"overall".to_string(), &total)]) {
        println!(
            "  {:<28} {:>8} {:>6} {:>8} {:>10} {:>8} {:>8}",
            kind,
            t.expected,
            t.found,
            t.correct,
            percent(t.correct, t.found),
            percent(t.correct, t.expected),
            f1(t)
        );
    }
    for (title, list) in [("Missed", &misses), ("False alarms", &false_alarms)] {
        if !list.is_empty() {
            println!("  {title}:");
            for line in list {
                println!("    {line}");
            }
        }
    }
}

fn evaluate_routing(cases: &[RoutingCase]) {
    let mut exact = 0;
    let mut confusion = [[0; 2]; 2];
    let mut certain = 0;
    let mut certain_right = 0;
    for case in cases {
        let result = assess_complexity(&case.text, case.previous.as_deref());
        let expected = usize::from(case.label != Complexity::Simple);
        let predicted = usize::from(result.complexity != Complexity::Simple);
        confusion[expected][predicted] += 1;
        exact += usize::from(result.complexity == case.label);
        if result.certain {
            certain += 1;
            certain_right += usize::from(expected == predicted);
        }
    }
    let [[local_local, local_cloud], [cloud_local, cloud_cloud]] = confusion;
    println!();
    println!(
        "Local or cloud routing, rules only ({} labelled requests)",
        cases.len()
    );
    println!(
        "  right model (local vs cloud)   {}",
        percent(local_local + cloud_cloud, cases.len())
    );
    println!(
        "  exact difficulty              {}",
        percent(exact, cases.len())
    );
    println!(
        "  decided without a model       {} (right {})",
        percent(certain, cases.len()),
        percent(certain_right, certain)
    );
    println!(
        "  kept on the local model       {}",
        percent(local_local + cloud_local, cases.len())
    );
    println!("  Label / prediction             local    cloud");
    println!("  local                       {local_local:>7}  {local_cloud:>7}");
    println!("  cloud                       {cloud_local:>7}  {cloud_cloud:>7}");
}

fn evaluate_speed(pii: &[PiiCase], routing: &[RoutingCase], iterations: usize) {
    let mut redaction = Vec::new();
    let mut analysis = Vec::new();
    for _ in 0..iterations.max(1) {
        for case in pii {
            let start = Instant::now();
            std::hint::black_box(redact_personal_data(&case.text, &[]));
            redaction.push(start.elapsed());
        }
        for case in routing {
            let start = Instant::now();
            std::hint::black_box(assess_complexity(&case.text, case.previous.as_deref()));
            analysis.push(start.elapsed());
        }
    }
    println!();
    println!("Standalone function timings ({} rounds)", iterations.max(1));
    println!("  redaction                     {}", timing(redaction));
    println!("  rule analysis                 {}", timing(analysis));
}

pub fn run(iterations: usize) -> Result<()> {
    let pii: Vec<PiiCase> = serde_json::from_str(EVAL_CASES_JSON)?;
    let routing: Vec<RoutingCase> = serde_json::from_str(CASES_JSON)?;
    println!("Embedded PII and complexity fixtures from this build.");
    println!("PII detection matches type and value with default finder options.");
    println!("Routing maps Simple to local and other labels to cloud.");
    println!("Timings exclude the gateway, redaction vault and providers.");
    evaluate_pii(&pii);
    evaluate_routing(&routing);
    evaluate_speed(&pii, &routing, iterations);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_pii_fixture_has_only_the_known_name_miss() {
        let cases: Vec<PiiCase> = serde_json::from_str(EVAL_CASES_JSON).unwrap();
        assert_eq!(cases.len(), 52);
        assert_eq!(
            cases.iter().map(|case| case.entities.len()).sum::<usize>(),
            60
        );
        assert_eq!(
            cases.iter().filter(|case| case.entities.is_empty()).count(),
            18
        );

        for mut case in cases {
            if case.text == "王小明明天要來公司面試" {
                let before = case.entities.len();
                case.entities
                    .retain(|entity| !(entity.kind == "person_name" && entity.value == "王小明"));
                assert_eq!(case.entities.len() + 1, before);
            }
            let mut expected: Vec<_> = case
                .entities
                .into_iter()
                .map(|e| (e.kind, e.value))
                .collect();
            let mut found: Vec<_> = find_personal_data(&case.text, &FindOptions::default())
                .into_iter()
                .map(|item| (item.kind, item.value))
                .collect();
            expected.sort_unstable();
            found.sort_unstable();
            assert_eq!(found, expected, "{}", case.text);
        }
    }
}
