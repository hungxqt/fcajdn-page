use std::collections::HashMap;

use chrono::{format::SecondsFormat, DateTime, Utc};
use sea_orm::prelude::DateTimeWithTimeZone;
use serde_json::Value;

use crate::{
    models::{
        _entities::event_intake_questions,
        event_participations::{effective_status_for_participation_at, RosterRow},
        events::EventStatus,
    },
    views::intake_questions::ApplicationAnswerView,
};

const FORMULA_TRIGGERS: [char; 6] = ['=', '+', '-', '@', '\t', '\r'];

fn is_leading_ignorable(c: char) -> bool {
    !matches!(c, '\t' | '\r')
        && (c.is_whitespace()
            || c.is_control()
            || matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}'))
}

fn needs_formula_prefix(raw: &str) -> bool {
    raw.starts_with(FORMULA_TRIGGERS)
        || raw
            .trim_start_matches(is_leading_ignorable)
            .starts_with(FORMULA_TRIGGERS)
}

pub fn format_csv_cell(raw: &str) -> String {
    let prefix_quote = needs_formula_prefix(raw);
    let mut normalized = String::with_capacity(raw.len() + usize::from(prefix_quote));
    if prefix_quote {
        normalized.push('\'');
    }
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\0' => {}
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    let _ = chars.next();
                }
                normalized.push(' ');
            }
            '\n' => normalized.push(' '),
            other => normalized.push(other),
        }
    }
    let must_quote = prefix_quote
        || normalized.contains([',', '"', '\t'])
        || normalized.starts_with(' ')
        || normalized.ends_with(' ');
    if !must_quote {
        return normalized;
    }
    let mut out = String::with_capacity(normalized.len() + 2);
    out.push('"');
    for ch in normalized.chars() {
        if ch == '"' {
            out.push_str("\"\"");
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

fn format_answer_cell(ans: &ApplicationAnswerView) -> String {
    match &ans.value {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("; "),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        _ => String::new(),
    }
}

pub fn render_roster_csv(
    rows: &[RosterRow],
    event_status: EventStatus,
    event_starts_at: DateTimeWithTimeZone,
    now: DateTime<Utc>,
) -> String {
    render_roster_csv_with_intake(
        rows,
        event_status,
        event_starts_at,
        now,
        &[],
        &HashMap::new(),
    )
}

pub fn render_roster_csv_with_intake(
    rows: &[RosterRow],
    event_status: EventStatus,
    event_starts_at: DateTimeWithTimeZone,
    now: DateTime<Utc>,
    active_questions: &[event_intake_questions::Model],
    answers_by_application: &HashMap<i64, Vec<ApplicationAnswerView>>,
) -> String {
    let mut csv = String::from("\u{FEFF}name,email,participation_type,status,effective_status,topic_title,ticket_code,checked_in_at,registered_at");
    if !active_questions.is_empty() {
        let mut seen_labels: HashMap<&str, usize> = HashMap::with_capacity(active_questions.len());
        for q in active_questions {
            let count = seen_labels
                .entry(q.label.as_str())
                .and_modify(|c| *c += 1)
                .or_insert(1);
            let header = if *count == 1 {
                q.label.clone()
            } else {
                format!("{} (#{count})", q.label)
            };
            csv.push(',');
            csv.push_str(&format_csv_cell(&header));
        }
    }
    csv.push_str("\r\n");

    append_roster_csv_rows(
        &mut csv,
        rows,
        event_status,
        event_starts_at,
        now,
        active_questions,
        answers_by_application,
    );
    csv
}

pub(crate) fn append_roster_csv_rows(
    csv: &mut String,
    rows: &[RosterRow],
    event_status: EventStatus,
    event_starts_at: DateTimeWithTimeZone,
    now: DateTime<Utc>,
    active_questions: &[event_intake_questions::Model],
    answers_by_application: &HashMap<i64, Vec<ApplicationAnswerView>>,
) {
    for row in rows {
        let effective = effective_status_for_participation_at(
            &row.participation_type,
            &row.status,
            event_status,
            event_starts_at,
            now,
        );
        let checked_in = row
            .checked_in_at
            .map(|t| t.to_utc().to_rfc3339_opts(SecondsFormat::Secs, true))
            .unwrap_or_default();
        let registered = row
            .registered_at
            .to_utc()
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        csv.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}",
            format_csv_cell(&row.name),
            format_csv_cell(&row.email),
            format_csv_cell(&row.participation_type),
            format_csv_cell(&row.status),
            format_csv_cell(effective),
            format_csv_cell(row.topic_title.as_deref().unwrap_or("")),
            format_csv_cell(row.ticket_code.as_deref().unwrap_or("")),
            format_csv_cell(&checked_in),
            format_csv_cell(&registered),
        ));
        if !active_questions.is_empty() {
            let row_answers = row
                .application_id
                .and_then(|aid| answers_by_application.get(&aid));
            for q in active_questions {
                let raw = row_answers
                    .and_then(|list| list.iter().find(|a| a.question_id == q.pid))
                    .map(format_answer_cell)
                    .unwrap_or_default();
                csv.push(',');
                csv.push_str(&format_csv_cell(&raw));
            }
        }
        csv.push_str("\r\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};
    use uuid::Uuid;

    #[test]
    fn formula_injection_and_rfc4180_cells_are_hardened() {
        assert_eq!(format_csv_cell("=1+1"), "\"'=1+1\"");
        assert_eq!(
            format_csv_cell("  +cmd|' /C calc'!A0"),
            "\"'  +cmd|' /C calc'!A0\""
        );
        assert_eq!(format_csv_cell("\t@SUM(A1:A2)"), "\"'\t@SUM(A1:A2)\"");
        assert_eq!(format_csv_cell("  \tfoo"), "\"'  \tfoo\"");
        assert_eq!(format_csv_cell("  \rfoo"), "\"'   foo\"");
        assert_eq!(format_csv_cell("\u{200B}+evil"), "\"'\u{200B}+evil\"");
        assert_eq!(
            format_csv_cell("Alice\r\n=1+1, \"PhD\""),
            "\"Alice =1+1, \"\"PhD\"\"\""
        );
        assert_eq!(format_csv_cell("Nguyễn Văn Đạt"), "Nguyễn Văn Đạt");
    }

    #[test]
    fn roster_csv_includes_bom_and_effective_status() {
        let starts_at = FixedOffset::east_opt(7 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 20, 19, 0, 0)
            .unwrap();
        let registered_at = Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap().into();
        let rows = vec![RosterRow {
            application_id: None,
            name: "Nguyễn Văn Đạt".to_string(),
            email: "dat@example.test".to_string(),
            participation_type: "attendee".to_string(),
            status: "pending".to_string(),
            topic_title: None,
            ticket_code: None,
            checked_in_at: None,
            registered_at,
        }];
        let now_after = Utc.with_ymd_and_hms(2026, 12, 21, 0, 0, 0).unwrap();
        let csv = render_roster_csv(&rows, EventStatus::Published, starts_at, now_after);
        assert!(csv.as_bytes().starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(csv.contains("attendee,pending,application_expired,,,,2026-12-01T10:00:00Z\r\n"));
    }

    #[test]
    fn roster_csv_with_intake_disambiguates_headers_and_escapes_formulas() {
        let now = Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap();
        let q1_pid = Uuid::new_v4();
        let q2_pid = Uuid::new_v4();
        let q3_pid = Uuid::new_v4();
        let make_q = |id: i64, pid: Uuid, label: &str, ft: &str| event_intake_questions::Model {
            id,
            pid,
            event_id: Some(1),
            event_pid: Uuid::new_v4(),
            label: label.to_string(),
            help_text: None,
            field_type: ft.to_string(),
            options: Vec::new(),
            is_required: false,
            display_order: i16::try_from(id).unwrap(),
            status: "active".to_string(),
            created_at: now.into(),
            updated_at: now.into(),
        };
        let questions = vec![
            make_q(1, q1_pid, "=SUM(A1)", "short_text"),
            make_q(2, q2_pid, "Skills", "multi_select"),
            make_q(3, q3_pid, "Skills", "boolean"),
        ];
        let rows = vec![
            RosterRow {
                application_id: Some(10),
                name: "Alice".to_string(),
                email: "a@example.test".to_string(),
                participation_type: "attendee".to_string(),
                status: "registered".to_string(),
                topic_title: None,
                ticket_code: None,
                checked_in_at: None,
                registered_at: now.into(),
            },
            RosterRow {
                application_id: None,
                name: "Bob".to_string(),
                email: "b@example.test".to_string(),
                participation_type: "speaker".to_string(),
                status: "approved".to_string(),
                topic_title: Some("Talk".to_string()),
                ticket_code: None,
                checked_in_at: None,
                registered_at: now.into(),
            },
        ];
        let mut answers = HashMap::new();
        answers.insert(
            10,
            vec![
                ApplicationAnswerView {
                    question_id: q1_pid,
                    label: "=SUM(A1)".to_string(),
                    field_type: "short_text".to_string(),
                    is_required: false,
                    status: "active".to_string(),
                    value: Value::String("+cmd|' /C'".to_string()),
                },
                ApplicationAnswerView {
                    question_id: q2_pid,
                    label: "Skills".to_string(),
                    field_type: "multi_select".to_string(),
                    is_required: false,
                    status: "active".to_string(),
                    value: serde_json::json!(["Rust", "Docker"]),
                },
                ApplicationAnswerView {
                    question_id: q3_pid,
                    label: "Skills".to_string(),
                    field_type: "boolean".to_string(),
                    is_required: false,
                    status: "active".to_string(),
                    value: Value::Bool(true),
                },
            ],
        );

        let csv = render_roster_csv_with_intake(
            &rows,
            EventStatus::Published,
            now.into(),
            now,
            &questions,
            &answers,
        );
        assert!(csv.contains(",\"'=SUM(A1)\",Skills,Skills (#2)\r\n"));
        assert!(csv.contains(",\"'+cmd|' /C'\",Rust; Docker,true\r\n"));
        assert!(csv.contains(",,,\r\n"));
    }
}
