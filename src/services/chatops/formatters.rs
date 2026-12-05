//! Zero-PII ChatOps alert payload model and provider-specific formatters
//! (Discord Embed, Slack Block Kit, and Telegram MarkdownV2).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::models::chatops_endpoints::{ChatopsProvider, ChatopsTriggerType};

/// Visual alert severity mapped to Discord embed colors and text badges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatopsSeverity {
    Info,
    Warning,
    Critical,
}

impl ChatopsSeverity {
    #[must_use]
    pub const fn discord_color(self) -> u32 {
        match self {
            Self::Info => 0x22c55e,
            Self::Warning => 0xf59e0b,
            Self::Critical => 0xef4444,
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Warning => "WARNING",
            Self::Critical => "CRITICAL",
        }
    }
}

/// Single key/value operational fact inside a zero-PII ChatOps alert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatopsFact {
    pub label: String,
    pub value: String,
}

/// Structured zero-PII payload persisted in `chatops_deliveries.payload_json` and rendered
/// cleanly per provider at delivery time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatopsAlertPayload {
    pub trigger_type: ChatopsTriggerType,
    pub severity: ChatopsSeverity,
    pub title: String,
    pub summary: String,
    pub event_pid: Option<Uuid>,
    pub event_title: Option<String>,
    pub deep_link_path: String,
    pub facts: Vec<ChatopsFact>,
    pub occurred_at: String,
}

impl ChatopsAlertPayload {
    /// Resolve absolute deep link from `settings.frontend_url` while constraining the path to
    /// an internal admin route starting with `/`.
    #[must_use]
    pub fn absolute_deep_link(&self, frontend_url: &str) -> String {
        let base = frontend_url.trim().trim_end_matches('/');
        let path = if self.deep_link_path.starts_with('/') {
            self.deep_link_path.as_str()
        } else {
            "/admin"
        };
        format!("{base}{path}")
    }
}

/// Sanitize a single-line human-readable operational label/title so control chars are stripped.
#[must_use]
pub fn sanitize_alert_text(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let collapsed: String = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut count = 0usize;
    for (idx, _) in collapsed.char_indices() {
        if count == max_chars {
            return format!("{}…", &collapsed[..idx]);
        }
        count += 1;
    }
    collapsed
}

/// Format `alert` for `provider` (Discord Embed, Slack Block Kit, or Telegram MarkdownV2).
#[must_use]
pub fn format_provider_payload(
    provider: ChatopsProvider,
    alert: &ChatopsAlertPayload,
    frontend_url: &str,
    telegram_chat_id: Option<i64>,
    telegram_thread_id: Option<i32>,
) -> Value {
    match provider {
        ChatopsProvider::Discord => format_discord_payload(alert, frontend_url),
        ChatopsProvider::Slack => format_slack_payload(alert, frontend_url),
        ChatopsProvider::Telegram => format_telegram_payload(
            alert,
            telegram_chat_id.unwrap_or_default(),
            telegram_thread_id,
            frontend_url,
        ),
    }
}

/// Build Discord Incoming Webhook payload with embed cards and disabled `@everyone` mentions.
#[must_use]
pub fn format_discord_payload(alert: &ChatopsAlertPayload, frontend_url: &str) -> Value {
    let deep_link = alert.absolute_deep_link(frontend_url);
    let mut fields: Vec<Value> = Vec::with_capacity(alert.facts.len() + 1);
    if let Some(ref event_title) = alert.event_title {
        fields.push(json!({
            "name": "Event",
            "value": sanitize_alert_text(event_title, 140),
            "inline": false
        }));
    }
    for fact in &alert.facts {
        fields.push(json!({
            "name": sanitize_alert_text(&fact.label, 64),
            "value": sanitize_alert_text(&fact.value, 180),
            "inline": true
        }));
    }
    json!({
        "username": "EventHub Alerts",
        "allowed_mentions": { "parse": [] },
        "embeds": [{
            "title": sanitize_alert_text(&alert.title, 200),
            "description": sanitize_alert_text(&alert.summary, 400),
            "url": deep_link,
            "color": alert.severity.discord_color(),
            "fields": fields,
            "footer": {
                "text": format!("EventHub Operations · {} · Zero-PII", alert.trigger_type.as_str())
            },
            "timestamp": alert.occurred_at
        }]
    })
}

/// Build Slack Incoming Webhook Block Kit payload.
#[must_use]
pub fn format_slack_payload(alert: &ChatopsAlertPayload, frontend_url: &str) -> Value {
    let deep_link = alert.absolute_deep_link(frontend_url);
    let title = sanitize_alert_text(&alert.title, 150);
    let summary = sanitize_alert_text(&alert.summary, 400);
    let fallback_text = format!("[{}] {}: {}", alert.severity.label(), title, summary);

    let mut blocks = vec![
        json!({
            "type": "header",
            "text": {
                "type": "plain_text",
                "text": title,
                "emoji": false
            }
        }),
        json!({
            "type": "section",
            "text": {
                "type": "mrkdwn",
                "text": escape_slack_mrkdwn(&summary)
            }
        }),
    ];

    let mut fact_fields: Vec<Value> = Vec::with_capacity(alert.facts.len() + 1);
    if let Some(ref event_title) = alert.event_title {
        fact_fields.push(json!({
            "type": "mrkdwn",
            "text": format!("*Event:*\n{}", escape_slack_mrkdwn(&sanitize_alert_text(event_title, 140)))
        }));
    }
    for fact in &alert.facts {
        fact_fields.push(json!({
            "type": "mrkdwn",
            "text": format!(
                "*{}*\n{}",
                escape_slack_mrkdwn(&sanitize_alert_text(&fact.label, 64)),
                escape_slack_mrkdwn(&sanitize_alert_text(&fact.value, 180))
            )
        }));
    }
    if !fact_fields.is_empty() {
        blocks.push(json!({
            "type": "section",
            "fields": fact_fields
        }));
    }

    blocks.push(json!({
        "type": "context",
        "elements": [{
            "type": "mrkdwn",
            "text": format!(
                "<{deep_link}|Open in EventHub Admin> · `{}` · Zero-PII",
                alert.trigger_type.as_str()
            )
        }]
    }));

    json!({
        "text": fallback_text,
        "blocks": blocks
    })
}

fn escape_slack_mrkdwn(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Escape all Telegram Bot API MarkdownV2 special characters in dynamic text segments.
/// Special chars per Telegram Bot API spec: `_ * [ ] ( ) ~ \` > # + - = | { } . ! \\`
#[must_use]
pub fn escape_telegram_markdown_v2(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        if matches!(
            ch,
            '_' | '*'
                | '['
                | ']'
                | '('
                | ')'
                | '~'
                | '`'
                | '>'
                | '#'
                | '+'
                | '-'
                | '='
                | '|'
                | '{'
                | '}'
                | '.'
                | '!'
                | '\\'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Escape only `)` and `\` inside Telegram MarkdownV2 `[label](url)` link target.
#[must_use]
fn escape_telegram_markdown_v2_url(url: &str) -> String {
    let mut out = String::with_capacity(url.len() + 4);
    for ch in url.chars() {
        if matches!(ch, '\\' | ')') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Build Telegram Bot API `sendMessage` payload (`parse_mode: MarkdownV2`, optional `message_thread_id`).
#[must_use]
pub fn format_telegram_payload(
    alert: &ChatopsAlertPayload,
    chat_id: i64,
    thread_id: Option<i32>,
    frontend_url: &str,
) -> Value {
    let deep_link = alert.absolute_deep_link(frontend_url);
    let mut lines = Vec::with_capacity(alert.facts.len() + 4);
    lines.push(format!(
        "*\\[{}\\] {}*",
        escape_telegram_markdown_v2(alert.severity.label()),
        escape_telegram_markdown_v2(&sanitize_alert_text(&alert.title, 180))
    ));
    lines.push(escape_telegram_markdown_v2(&sanitize_alert_text(
        &alert.summary,
        360,
    )));
    if let Some(ref event_title) = alert.event_title {
        lines.push(format!(
            "*Event:* {}",
            escape_telegram_markdown_v2(&sanitize_alert_text(event_title, 140))
        ));
    }
    for fact in &alert.facts {
        lines.push(format!(
            "*{}*: {}",
            escape_telegram_markdown_v2(&sanitize_alert_text(&fact.label, 64)),
            escape_telegram_markdown_v2(&sanitize_alert_text(&fact.value, 180))
        ));
    }
    lines.push(format!(
        "[Open EventHub Admin]({})",
        escape_telegram_markdown_v2_url(&deep_link)
    ));

    let text = lines.join("\n");
    let mut payload = json!({
        "chat_id": chat_id,
        "text": text,
        "parse_mode": "MarkdownV2",
        "disable_web_page_preview": true
    });
    if let Some(tid) = thread_id {
        payload["message_thread_id"] = json!(tid);
    }
    payload
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_alert(trigger: ChatopsTriggerType) -> ChatopsAlertPayload {
        let pid = Uuid::new_v4();
        ChatopsAlertPayload {
            trigger_type: trigger,
            severity: match trigger {
                ChatopsTriggerType::EmailDeliverySpike => ChatopsSeverity::Critical,
                ChatopsTriggerType::StalledApplications
                | ChatopsTriggerType::HighVolumeSeatRelease => ChatopsSeverity::Warning,
                _ => ChatopsSeverity::Info,
            },
            title: format!("Alert: {}", trigger.as_str()),
            summary: "Operational summary without PII (5 pending / 10 threshold)!".to_string(),
            event_pid: (trigger != ChatopsTriggerType::EmailDeliverySpike).then_some(pid),
            event_title: (trigger != ChatopsTriggerType::EmailDeliverySpike)
                .then_some("AWS Community Day [Da Nang] v2.0!".to_string()),
            deep_link_path: format!("/admin/events/{pid}"),
            facts: vec![
                ChatopsFact {
                    label: "Confirmed / Capacity".to_string(),
                    value: "90 / 100 (90%)".to_string(),
                },
                ChatopsFact {
                    label: "Notes_#1".to_string(),
                    value: "Special chars _*[]()~`>#+-=|{}.!\\".to_string(),
                },
            ],
            occurred_at: "2026-12-05T07:00:00Z".to_string(),
        }
    }

    #[test]
    fn formats_valid_zero_pii_json_for_all_eight_triggers_and_all_providers() {
        let all_triggers = [
            ChatopsTriggerType::SpeakerSubmissionReceived,
            ChatopsTriggerType::PendingRegistrationsThreshold,
            ChatopsTriggerType::PendingCfpThreshold,
            ChatopsTriggerType::StalledApplications,
            ChatopsTriggerType::EventCapacityThreshold,
            ChatopsTriggerType::EmailDeliverySpike,
            ChatopsTriggerType::HighVolumeSeatRelease,
            ChatopsTriggerType::ChatopsTest,
        ];

        for trigger in all_triggers {
            let alert = sample_alert(trigger);
            let discord = format_provider_payload(
                ChatopsProvider::Discord,
                &alert,
                "https://events.example.com/",
                None,
                None,
            );
            assert_eq!(discord["allowed_mentions"]["parse"], json!([]));
            assert!(discord["embeds"][0]["title"].as_str().is_some());

            let slack = format_provider_payload(
                ChatopsProvider::Slack,
                &alert,
                "https://events.example.com",
                None,
                None,
            );
            assert!(slack["blocks"].as_array().is_some_and(|b| b.len() >= 3));

            let tg_with_thread = format_provider_payload(
                ChatopsProvider::Telegram,
                &alert,
                "https://events.example.com",
                Some(-1001234567890),
                Some(42),
            );
            assert_eq!(tg_with_thread["chat_id"], json!(-1001234567890i64));
            assert_eq!(tg_with_thread["message_thread_id"], json!(42));
            assert_eq!(tg_with_thread["parse_mode"], json!("MarkdownV2"));

            let tg_no_thread = format_provider_payload(
                ChatopsProvider::Telegram,
                &alert,
                "https://events.example.com",
                Some(-1001234567890),
                None,
            );
            assert!(tg_no_thread.get("message_thread_id").is_none());

            // Ensure none contain email/token-like leaks.
            for rendered in [&discord, &slack, &tg_with_thread] {
                let s = rendered.to_string();
                assert!(!s.contains('@'), "unexpected `@` in {s}");
            }
        }
    }

    #[test]
    fn escapes_every_telegram_markdown_v2_reserved_char() {
        let escaped = escape_telegram_markdown_v2("_*[]()~`>#+-=|{}.!\\");
        assert_eq!(
            escaped,
            "\\_\\*\\[\\]\\(\\)\\~\\`\\>\\#\\+\\-\\=\\|\\{\\}\\.\\!\\\\"
        );
    }
}
