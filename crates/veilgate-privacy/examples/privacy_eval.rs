use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::io::{self, BufRead};

use serde::{Deserialize, Serialize};
use veilgate_privacy::analyzer::parse_analysis;
use veilgate_privacy::pii::{FindOptions, find_personal_data};
use veilgate_privacy::redaction::{PLACEHOLDER_PATTERN, RedactionVault};

#[derive(Debug, Deserialize, Ord, PartialOrd, Eq, PartialEq)]
struct Span {
    kind: String,
    start: usize,
    end: usize,
}

#[derive(Deserialize)]
struct Case {
    group: String,
    template: String,
    text: String,
    spans: Vec<Span>,
    #[serde(default)]
    analysis_values: Vec<String>,
}

#[derive(Default, Serialize)]
struct SpanCounts {
    expected: usize,
    predictions: usize,
    exact_matches: usize,
    overlapping_same_kind: usize,
    overlapping_any_kind: usize,
    fully_masked: usize,
    fully_masked_with_extra_bytes: usize,
    verbatim_value_present_after_masking: usize,
}

#[derive(Default, Serialize)]
struct CaseCounts {
    cases: usize,
    positive_cases: usize,
    fully_masked_positive_cases: usize,
    negative_cases: usize,
    negative_cases_with_detections: usize,
    negative_cases_changed_by_masking: usize,
    exact_round_trips: usize,
}

impl CaseCounts {
    fn record(
        &mut self,
        case: &Case,
        detected: usize,
        masked: usize,
        output: &str,
        restored: &str,
    ) {
        self.cases += 1;
        self.exact_round_trips += usize::from(restored == case.text);
        if case.spans.is_empty() {
            self.negative_cases += 1;
            self.negative_cases_with_detections += usize::from(detected > 0);
            self.negative_cases_changed_by_masking += usize::from(output != case.text);
        } else {
            self.positive_cases += 1;
            self.fully_masked_positive_cases += usize::from(masked == case.spans.len());
        }
    }
}

#[derive(Default, Serialize)]
struct Report {
    cases: CaseCounts,
    spans: SpanCounts,
    by_kind: BTreeMap<String, SpanCounts>,
    by_group: BTreeMap<String, CaseCounts>,
    by_template: BTreeMap<String, CaseCounts>,
    templates: usize,
    cases_with_additional_analysis_values: usize,
    mask_operations_without_a_gold_overlap: usize,
}

// Replay the output using vault entries to recover the source byte range of each
// actual replacement. Identical values at different positions remain separate.
fn masked_ranges(
    source: &str,
    output: &str,
    vault: &RedactionVault,
) -> Result<Vec<(usize, usize)>, Box<dyn Error>> {
    let entries: BTreeMap<_, _> = vault
        .entries()
        .iter()
        .map(|entry| (entry.placeholder.as_str(), entry.value.as_str()))
        .collect();
    let mut ranges = Vec::new();
    let mut source_offset = 0;
    let mut output_offset = 0;
    for token in PLACEHOLDER_PATTERN.find_iter(output) {
        let Some(value) = entries.get(token.as_str()) else {
            continue;
        };
        let literal = &output[output_offset..token.start()];
        let start = source_offset + literal.len();
        let end = start + value.len();
        if source.get(source_offset..start) != Some(literal)
            || source.get(start..end) != Some(*value)
        {
            return Err("cannot align vault replacement with input".into());
        }
        ranges.push((start, end));
        source_offset = end;
        output_offset = token.end();
    }
    if source.get(source_offset..) != Some(&output[output_offset..]) {
        return Err("cannot align final unchanged text with input".into());
    }
    Ok(ranges)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut report = Report::default();
    for line in io::stdin().lock().lines() {
        let case: Case = serde_json::from_str(&line?)?;
        let expected: BTreeSet<_> = case.spans.iter().collect();
        if expected.len() != case.spans.len()
            || expected
                .iter()
                .any(|span| span.start >= span.end || case.text.get(span.start..span.end).is_none())
        {
            return Err(format!("invalid gold span in {}", case.template).into());
        }
        let detected: BTreeSet<_> = find_personal_data(&case.text, &FindOptions::default())
            .into_iter()
            .map(|hit| Span {
                kind: hit.kind,
                start: hit.start,
                end: hit.end,
            })
            .collect();

        let analysis_values = if case.analysis_values.is_empty() {
            Vec::new()
        } else {
            // Replay captured model values through the current validation rules.
            let captured = serde_json::json!({
                "contains_personal_data": true,
                "personal_data_values": case.analysis_values,
            });
            parse_analysis(&captured.to_string(), None, &case.text, None)?.personal_data_values
        };
        report.cases_with_additional_analysis_values += usize::from(!analysis_values.is_empty());
        let mut vault = RedactionVault::new(
            &analysis_values,
            veilgate_privacy::pii::CustomFinder::Installed,
            &[],
        );
        vault.reserve([case.text.as_str()]);
        let output = vault.redact(&case.text, false);
        let restored = vault.restore(&output);
        let ranges = masked_ranges(&case.text, &output, &vault)?;
        report.mask_operations_without_a_gold_overlap += ranges
            .iter()
            .filter(|&&(start, end)| {
                !expected
                    .iter()
                    .any(|span| start < span.end && span.start < end)
            })
            .count();

        let mut masked = 0;
        for span in expected {
            let counts = report.by_kind.entry(span.kind.clone()).or_default();
            let exact = usize::from(detected.contains(span));
            let overlaps = |hit: &Span| hit.start < span.end && span.start < hit.end;
            let any_overlap = usize::from(detected.iter().any(overlaps));
            let same_overlap = usize::from(
                detected
                    .iter()
                    .any(|hit| hit.kind == span.kind && overlaps(hit)),
            );
            let replacement = ranges
                .iter()
                .find(|&&(start, end)| start <= span.start && end >= span.end);
            let covered = usize::from(replacement.is_some());
            let extra =
                usize::from(replacement.is_some_and(|&range| range != (span.start, span.end)));
            let residual = usize::from(output.contains(&case.text[span.start..span.end]));
            counts.expected += 1;
            counts.exact_matches += exact;
            counts.overlapping_same_kind += same_overlap;
            counts.overlapping_any_kind += any_overlap;
            counts.fully_masked += covered;
            counts.fully_masked_with_extra_bytes += extra;
            counts.verbatim_value_present_after_masking += residual;
            report.spans.expected += 1;
            report.spans.exact_matches += exact;
            report.spans.overlapping_same_kind += same_overlap;
            report.spans.overlapping_any_kind += any_overlap;
            report.spans.fully_masked += covered;
            report.spans.fully_masked_with_extra_bytes += extra;
            report.spans.verbatim_value_present_after_masking += residual;
            masked += covered;
        }
        for span in &detected {
            report
                .by_kind
                .entry(span.kind.clone())
                .or_default()
                .predictions += 1;
        }
        report.spans.predictions += detected.len();
        report
            .cases
            .record(&case, detected.len(), masked, &output, &restored);
        report
            .by_group
            .entry(case.group.clone())
            .or_default()
            .record(&case, detected.len(), masked, &output, &restored);
        report
            .by_template
            .entry(case.template.clone())
            .or_default()
            .record(&case, detected.len(), masked, &output, &restored);
    }
    if report.cases.cases == 0 {
        return Err("no input cases".into());
    }
    report.templates = report.by_template.len();
    serde_json::to_writer_pretty(io::stdout().lock(), &report)?;
    println!();
    Ok(())
}
