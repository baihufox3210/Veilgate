mod common;

use common::*;
use serde_json::{Value, json};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, ResponseTemplate};

#[tokio::test]
async fn an_overlapping_keep_local_rule_applies_in_history_and_on_a_cached_request() {
    let stack = Stack::with(&[("ADMIN_API_KEY", "admin-secret")]).await;
    let history_analysis = completion(
        &json!({
            "contains_personal_data": true,
            "personal_data_types": ["email"],
            "personal_data_values": ["support@example.com"],
        })
        .to_string(),
    );
    Mock::given(method("POST"))
        .and(path("/v1/chat/completions"))
        .and(body_string_contains("personal_data_values"))
        .and(body_string_contains("Earlier contact"))
        .respond_with(ResponseTemplate::new(200).set_body_json(history_analysis))
        .with_priority(1)
        .mount(&stack.local)
        .await;
    mount_analysis(&stack.local).await;
    mount_answer(&stack.local, "Summary ready").await;

    let rule = json!({
        "rules": [{"name": "Restricted Contact", "pattern": "support@example.com", "keep_local": true}],
    });
    let preview: Value = stack
        .http
        .post(stack.url("/v1/veilgate/privacy/test"))
        .header("x-api-key", "admin-secret")
        .json(&json!({"text": "Contact support@example.com", "settings": rule}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(preview["keeps_local"], json!(["custom:restricted_contact"]));
    assert_eq!(preview["matches"].as_array().unwrap().len(), 1);
    assert_eq!(preview["matches"][0]["type"], "email");
    assert_eq!(preview["redacted"], "Contact [EMAIL_1]");

    stack
        .http
        .put(stack.url("/v1/veilgate/privacy"))
        .header("x-api-key", "admin-secret")
        .json(&rule)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    let request = json!({
        "provider_selection": "cloud",
        "messages": [
            {"role": "user", "content": "Earlier contact: support@example.com"},
            {"role": "assistant", "content": "Contact noted."},
            {"role": "user", "content": "Summarize the corrected ticket."},
        ],
    });
    for repeat in 0..2 {
        let answer: Value = stack
            .http
            .post(stack.url("/v1/veilgate/chat"))
            .header("x-api-key", "admin-secret")
            .json(&request)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(answer["provider"], "local");
        assert_eq!(answer["routing"]["rule"], "privacy.never_cloud");
        if repeat == 1 {
            assert_eq!(answer["routing"]["analysis_source"], "cache");
        }
    }
    assert!(received(&stack.cloud).await.is_empty());
}
