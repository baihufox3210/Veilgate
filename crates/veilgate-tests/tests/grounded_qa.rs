mod common;

use common::*;
use serde_json::{Value, json};
use std::time::Duration;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

fn reading(article: &str) -> String {
    format!("請根據段落回答問題，答案須直接摘自段落。\n段落：\n{article}\n\n問題：台北位於哪裡？")
}

async fn cascade_stack(share: u32, timeout_ms: u64) -> Stack {
    Stack::with_routing(&[("ANALYSIS_MODE", "rules"), ("INJECTION_ACTION", "local")], |local, cloud| {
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
            "grounded_qa_cascade": {
                "max_escalation_percent": share,
                "max_escalations_per_minute": 10,
                "min_passage_chars": 10,
                "escalation_timeout_ms": timeout_ms
            }
        }))
    }).await
}

#[tokio::test]
async fn cascade_stream_releases_only_the_selected_answer_and_respects_budget() {
    let stack = cascade_stack(50, 4000).await;
    mount_stream(&stack.local, &["本地草稿"]).await;
    mount_stream(&stack.cloud, &["臺灣北部"]).await;
    let article = "台北位於臺灣北部。這裡有不少公園。";
    for (provider, answer) in [("local", "本地草稿"), ("cloud", "臺灣北部")] {
        let mut body = user(&reading(article));
        body["stream"] = json!(true);
        let response = stack.chat(None, body).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["x-veilgate-provider"], provider);
        let stream = response.text().await.unwrap();
        assert!(stream.contains(answer), "{stream}");
        if provider == "cloud" {
            assert!(!stream.contains("本地草稿"), "{stream}");
            assert!(stream.contains("auto.qa_escalated"), "{stream}");
        }
    }
    let cloud = generations(&stack.cloud).await;
    assert_eq!(cloud.len(), 1);
    assert!(!cloud[0].to_string().contains("本地草稿"));
}

#[tokio::test]
async fn cascade_keeps_the_local_answer_if_second_model_fails_or_policy_blocks_it() {
    let stack = cascade_stack(100, 4000).await;
    mount_answer(&stack.local, "不在原文中").await;
    mount_status(
        &stack.cloud,
        500,
        json!({"error": {"message": "unavailable"}}),
    )
    .await;
    for (article, attempted, rule) in [
        (
            "台北位於臺灣北部。這裡有不少公園。",
            true,
            "auto.qa_local_first",
        ),
        (
            "台北位於臺灣北部。聯絡 mail@example.com。",
            false,
            "privacy.never_cloud",
        ),
    ] {
        let response = stack.chat(None, user(&reading(article))).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["x-veilgate-provider"], "local");
        let body: Value = response.json().await.unwrap();
        let routing = &body["veilgate"]["routing"];
        assert_eq!(routing["rule"], rule);
        assert_eq!(
            routing["grounded_qa_probe"]["escalation_attempted"]
                .as_bool()
                .unwrap_or(false),
            attempted
        );
        assert_eq!(body["choices"][0]["message"]["content"], "不在原文中");
    }
    assert_eq!(generations(&stack.cloud).await.len(), 1);
}

#[tokio::test]
async fn cascade_does_not_resend_verbatim_answers() {
    let stack = cascade_stack(100, 4000).await;
    mount_answer(&stack.local, "臺灣北部").await;
    mount_answer(&stack.cloud, "替代答案").await;
    let article = "台北位於臺灣北部。這裡有不少公園。";
    let single = stack.chat(None, user(&reading(article))).await;
    let body: Value = single.json().await.unwrap();
    assert_eq!(
        body["veilgate"]["routing"]["grounded_qa_probe"]["check"],
        "verbatim"
    );
    let response = stack
        .chat(
            None,
            json!({"model":"veilgate-auto", "messages": [
            {"role": "user", "content": "前一題"},
            {"role": "assistant", "content": "前一則回覆"},
            {"role": "user", "content": reading(article)}
                ]}),
        )
        .await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["x-veilgate-provider"], "local");
    assert!(generations(&stack.cloud).await.is_empty());
}

#[tokio::test]
async fn cascade_escalates_long_verbatim_answers() {
    let stack = cascade_stack(100, 4000).await;
    mount_answer(&stack.local, "台北位於臺灣北部").await;
    mount_answer(&stack.cloud, "臺灣北部").await;
    for (provider, answer) in [("local", "台北位於臺灣北部"), ("cloud", "臺灣北部")] {
        let response = stack
            .chat(None, user(&reading("台北位於臺灣北部。這裡有不少公園。")))
            .await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["x-veilgate-provider"], provider);
        let body: Value = response.json().await.unwrap();
        assert_eq!(
            body["veilgate"]["routing"]["grounded_qa_probe"]["check"],
            "long_verbatim"
        );
        assert_eq!(body["choices"][0]["message"]["content"], answer);
    }
}

#[tokio::test]
async fn cascade_escalates_corrected_follow_ups() {
    let stack = cascade_stack(100, 4000).await;
    mount_answer(&stack.local, "我先等你確認").await;
    mount_answer(&stack.cloud, "臺灣北部").await;
    let response = stack
        .chat(
            None,
            json!({"model": "veilgate-auto", "messages": [
                {"role": "user", "content": "我的問題是日期嗎？先不要作答。"},
                {"role": "assistant", "content": "我先等你確認最後的問題。"},
                {"role": "user", "content": "更正，請以我下一則的問題與段落為準。"},
                {"role": "user", "content": reading("台北位於臺灣北部。這裡有不少公園。")}
            ]}),
        )
        .await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["x-veilgate-provider"], "cloud");
    let body: Value = response.json().await.unwrap();
    assert_eq!(body["choices"][0]["message"]["content"], "臺灣北部");
}

#[tokio::test]
async fn cascade_deadline_keeps_local_stream_and_headers() {
    let stack = cascade_stack(100, 100).await;
    mount_stream(&stack.local, &["本地回答"]).await;
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_secs(1))
                .set_body_string(sse(&["較晚的答案"])),
        )
        .mount(&stack.cloud)
        .await;
    let mut body = user(&reading("台北位於臺灣北部。這裡有不少公園。"));
    body["stream"] = json!(true);
    let response = stack.chat(None, body).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["x-veilgate-provider"], "local");
    let stream = response.text().await.unwrap();
    assert!(stream.contains("本地回答"), "{stream}");
    assert!(!stream.contains("較晚的答案"), "{stream}");
    assert!(stream.contains("\"escalation_timed_out\":true"), "{stream}");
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

#[tokio::test]
async fn grounded_qa_profile_can_route_by_evidence_at_comparable_lengths() {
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
            "measured_auto": {
                "min_samples": 3, "min_quality": 0.9, "max_first_text_p95_ms": 500,
                "profiles": [{
                    "intent": "grounded_qa", "provider": "cloud", "model": "pro", "samples": 4,
                    "quality": 0.95, "generation_cost_usd": 0.005, "first_text_p95_ms": 200,
                    "max_context_chars": 20000,
                    "grounded_evidence": {"ambiguity_weight": 1.0, "min_priority": 0.9}
                }]
            }
        }))
    })
    .await;
    mount_answer(&stack.local, "東門").await;
    mount_answer(&stack.cloud, "東門").await;
    for (passage, expected) in [
        ("遊客中心位於東門。售票時間到傍晚。", "local"),
        ("遊客中心位於東門。遊客中心位於南門。", "cloud"),
    ] {
        let prompt = format!("請根據段落回答問題。\n段落：{passage}\n問題：遊客中心位於哪裡？");
        let response = stack.chat(None, user(&prompt)).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["x-veilgate-provider"], expected);
        let body: Value = response.json().await.unwrap();
        let check = &body["veilgate"]["routing"]["grounded_answer_check"];
        if expected == "local" {
            assert_eq!(check, "verbatim");
        } else {
            assert!(check.is_null());
        }
    }
}
