use anyhow::Result;
use serde_json::{Value, json};
use veilgate_api::AppState;
use veilgate_config::settings::AnalysisMode;
use veilgate_services::gateway::ChatRequest;

use super::serve::{init_tracing, load_settings};

async fn state(always_ask: bool) -> Result<AppState> {
    init_tracing();
    let mut settings = load_settings()?;
    if always_ask {
        settings.analysis_mode = AnalysisMode::Llm;
    }
    AppState::new(settings)
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))
}

fn request(messages: Vec<Value>, trusted: usize) -> Result<ChatRequest> {
    let mut request = ChatRequest::new(serde_json::from_value(Value::Array(messages))?);
    request.trusted_messages = trusted;
    Ok(request)
}

pub async fn diagnose_analysis(
    turns: Vec<String>,
    with_system_prompt: bool,
    always_ask: bool,
) -> Result<()> {
    let state = state(always_ask).await?;
    let gateway = state.gateway().await.map_err(|e| anyhow::anyhow!(e))?;
    println!("== Analysis setup");
    println!("   mode                 {:?}", state.settings.analysis_mode);
    let routing = gateway.routing();
    let models: Vec<&str> = (routing.analysis.iter())
        .filter_map(|target| routing.resolve(target))
        .map(|(_, model)| model.public_id())
        .collect();
    println!(
        "   analysis models      {} (ANALYSIS_MAX_TOKENS={})",
        match &models[..] {
            [] => "none".to_string(),
            models => models.join(", "),
        },
        state.settings.analysis_max_tokens
    );

    let system = if with_system_prompt {
        veilgate_api::routes::prompts::system_prompt(&state).await
    } else {
        String::new()
    };
    let mut messages: Vec<Value> = Vec::new();
    if !system.is_empty() {
        messages.push(json!({"role": "system", "content": system}));
    }
    let trusted = messages.len();
    let mut failures = 0;
    for (number, turn) in turns.iter().enumerate() {
        messages.push(json!({"role": "user", "content": turn}));
        println!("\n== Message {}: {turn:?}", number + 1);
        match gateway
            .analyze(&request(messages.clone(), trusted)?, turn)
            .await
        {
            Ok((analysis, millis, source)) => {
                let types = if analysis.personal_data_types.is_empty() {
                    "none".to_string()
                } else {
                    format!("{:?}", analysis.personal_data_types)
                };
                println!(
                    "\n   RESULT ({millis:.0} ms, by {source}): personal_data={types}, semantic_intent={}",
                    analysis.semantic_intent.as_deref().unwrap_or("unknown"),
                );
            }
            Err(error) => {
                failures += 1;
                println!("\n   FAILED: {error}");
            }
        }
        messages.push(json!({"role": "assistant", "content": "(an earlier answer)"}));
    }
    println!("\n== Summary");
    if failures == 0 {
        println!("   Every message was analyzed.");
    } else {
        println!("   {failures} of {} message(s) failed.", turns.len());
        println!("   - If the analysis model's reply starts with thinking text or is cut off,");
        println!(
            "     turn thinking off for this model (Models page -> Thinking) or raise ANALYSIS_MAX_TOKENS."
        );
        println!(
            "   - If the request itself failed, check the server logs for the rejected parameter."
        );
    }
    Ok(())
}
