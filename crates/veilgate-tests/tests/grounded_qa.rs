mod common;

use common::*;
use serde_json::{Value, json};

fn reading(article: &str) -> String {
    format!("請根據段落回答問題，答案須直接摘自段落。\n段落：\n{article}\n\n問題：台北位於哪裡？")
}

#[tokio::test]
async fn grounded_qa_auto_uses_context_ranges_and_never_crosses_keep_local() {
    let stack = Stack::with_routing(&[("ANALYSIS_MODE", "rules")], |local, cloud| {
        Some(json!({
            "providers": [
                {"name": "local", "locality": "local", "base_url": format!("{}/v1", local.uri()),
                 "models": [{"id": "qwen"}]},
                {"name": "cloud", "locality": "cloud", "base_url": format!("{}/v1", cloud.uri()),
                 "api_key": "cloud-secret", "models": [{"id": "pro"}]}
            ],
            "defaults": {"local": {"provider": "local"}, "cloud": {"provider": "cloud"}},
            "analysis": {"provider": "local"},
            "privacy": {"never_cloud": ["email"]},
            "measured_auto": {
                "min_samples": 3, "min_quality": 0.9, "max_first_text_p95_ms": 500,
                "profiles": [
                    {"intent": "grounded_qa", "provider": "local", "model": "qwen", "samples": 4,
                     "quality": 0.95, "generation_cost_usd": 0.01, "first_text_p95_ms": 250,
                     "max_context_chars": 800},
                    {"intent": "grounded_qa", "provider": "cloud", "model": "pro", "samples": 4,
                     "quality": 0.95, "generation_cost_usd": 0.005, "first_text_p95_ms": 200,
                     "min_context_chars": 801, "max_context_chars": 20000}
                ]
            }
        }))
    })
    .await;
    mount_answer(&stack.local, "北部").await;
    mount_answer(&stack.cloud, "北部").await;

    let long = "台北是臺灣北部的城市。".repeat(40);
    let cases = [
        (
            "veilgate-auto",
            reading("台北位於臺灣北部。"),
            "local",
            "auto.evidence",
        ),
        ("veilgate-auto", reading(&long), "cloud", "auto.evidence"),
        (
            "veilgate-auto",
            reading(&format!("{long}聯絡 agent@example.com。")),
            "local",
            "privacy.never_cloud",
        ),
        (
            "veilgate-auto",
            format!("{long}\n台北位於哪裡？"),
            "local",
            "auto.evidence_default",
        ),
    ];
    for (model, prompt, provider, rule) in cases {
        let response = stack
            .chat(
                None,
                json!({"model": model, "messages": [{"role": "user", "content": prompt}]}),
            )
            .await;
        assert_eq!(response.status(), 200, "{rule}");
        let actual_provider = response.headers()["x-veilgate-provider"].clone();
        let body: Value = response.json().await.unwrap();
        assert_eq!(actual_provider, provider, "{rule}: {body}");
        assert_eq!(body["veilgate"]["routing"]["rule"], rule);
    }

    let response = stack
        .chat(
            None,
            json!({"model": "veilgate-local", "messages": [{"role": "user", "content": reading(&long)}]}),
        )
        .await;
    assert_eq!(response.headers()["x-veilgate-provider"], "local");

    let response = stack
        .chat(
            None,
            json!({"model": "veilgate-auto", "messages": [
                {"role": "user", "content": "hi"},
                {"role": "assistant", "content": "hello"},
                {"role": "user", "content": reading(&long)}
            ]}),
        )
        .await;
    assert_eq!(response.headers()["x-veilgate-provider"], "local");

    let cloud = received(&stack.cloud).await;
    assert_eq!(cloud.len(), 1);
    assert!(!cloud[0].to_string().contains("agent@example.com"));
}
