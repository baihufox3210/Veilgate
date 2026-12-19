use std::io::{self, BufRead, Write};
use std::time::Instant;

use serde::Deserialize;
use serde_json::json;
use veilgate_core::message::ChatMessage;
use veilgate_services::gateway::{ChatRequest, classify_request};

#[derive(Deserialize)]
struct Case {
    id: String,
    language: String,
    messages: Vec<ChatMessage>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut output = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let case: Case = serde_json::from_str(&line?)?;
        let multi_turn = case.messages.len() > 1;
        let request = ChatRequest::new(case.messages);
        let start = Instant::now();
        let classification = classify_request(&request);
        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        serde_json::to_writer(
            &mut output,
            &json!({
                "id": case.id,
                "language": case.language,
                "multi_turn": multi_turn,
                "classification": classification,
                "classification_ms": elapsed_ms,
            }),
        )?;
        writeln!(output)?;
    }
    Ok(())
}
