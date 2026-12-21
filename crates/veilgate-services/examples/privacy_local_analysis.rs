//! Enrich a synthetic privacy-evaluation JSONL stream using the gateway's analyzer.

use std::error::Error;
use std::io::{self, BufRead, Write};
use std::sync::Arc;
use std::time::Instant;

use futures_util::{StreamExt, stream};
use serde_json::Value;
use veilgate_core::model::Locality;
use veilgate_providers::{ClientConfig, OpenAiCompatibleProvider};
use veilgate_services::analyzer::{Analyzer, RequestAnalyzer};

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [base, model, concurrency, options @ ..] = args.as_slice() else {
        return Err(
            "usage: privacy_local_analysis http://127.0.0.1:PORT/v1 MODEL CONCURRENCY [--name-recheck]"
                .into(),
        );
    };
    let name_recheck = match options {
        [] => false,
        [flag] if flag == "--name-recheck" => true,
        _ => return Err("expected only the optional --name-recheck flag".into()),
    };
    let url = url::Url::parse(base)?;
    if url.scheme() != "http"
        || url.host_str() != Some("127.0.0.1")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("the benchmark requires a local IPv4 loopback HTTP endpoint".into());
    }
    let concurrency = concurrency.parse::<usize>()?;
    if !(1..=32).contains(&concurrency) {
        return Err("concurrency must be between 1 and 32".into());
    }
    let mut config = ClientConfig::new("local", Some(url.to_string()));
    config.timeout = 45.0;
    let provider = Arc::new(OpenAiCompatibleProvider::new(
        &config,
        "privacy-benchmark",
        Locality::Local,
    )?);
    let analyzer = RequestAnalyzer::new(provider, model.as_str(), None, Some(160))
        .with_name_recheck(name_recheck);
    let lines = io::stdin().lock().lines();
    let records = stream::iter(lines).map(|line| {
        let analyzer = &analyzer;
        async move {
            let mut case: Value = serde_json::from_str(&line?)?;
            let text = case["text"].as_str().ok_or("missing text in fixture")?;
            let started = Instant::now();
            let analysis = analyzer.analyze(text).await;
            let latency_ms = started.elapsed().as_millis();
            let failed = analysis.is_err();
            let values = analysis.map_or_else(|_| Vec::new(), |result| result.personal_data_values);
            case["analysis_values"] = serde_json::to_value(values)?;
            Ok::<_, Box<dyn Error>>((case, latency_ms, failed))
        }
    });
    let mut results = records.buffered(concurrency);
    let mut out = io::BufWriter::new(io::stdout().lock());
    let mut failures = 0;
    let mut latencies = Vec::new();
    while let Some(result) = results.next().await {
        let (case, latency_ms, failed) = result?;
        failures += usize::from(failed);
        latencies.push(latency_ms);
        serde_json::to_writer(&mut out, &case)?;
        writeln!(out)?;
    }
    out.flush()?;
    if latencies.is_empty() {
        return Err("no input cases".into());
    }
    latencies.sort_unstable();
    eprintln!(
        "attempted={} failed={} concurrency={} p50_ms={} p95_ms={}",
        latencies.len(),
        failures,
        concurrency,
        latencies[(latencies.len() - 1) * 50 / 100],
        latencies[(latencies.len() - 1) * 95 / 100],
    );
    Ok(())
}
