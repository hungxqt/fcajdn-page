use chrono::{format::SecondsFormat, DateTime, Utc};
use sea_orm::prelude::DateTimeWithTimeZone;

use crate::models::{
    event_participations::{effective_status_for_participation_at, RosterRow},
    events::EventStatus,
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

pub fn render_roster_csv(
    rows: &[RosterRow],
    event_status: EventStatus,
    event_starts_at: DateTimeWithTimeZone,
    now: DateTime<Utc>,
) -> String {
    let mut csv = String::from("\u{FEFF}name,email,participation_type,status,effective_status,topic_title,ticket_code,checked_in_at,registered_at\r\n");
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
            "{},{},{},{},{},{},{},{},{}\r\n",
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
    }
    csv
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};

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
}
