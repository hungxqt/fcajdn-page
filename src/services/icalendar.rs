//! Pure-Rust RFC 5545 iCalendar (`VCALENDAR` / `VEVENT`) serializer for `API-76`
//! (`GET /api/v1/events/{event_id}/calendar.ics`).
//!
//! Enforces:
//! - CRLF (`\r\n`) line endings and UTF-8 character-boundary-safe 75-octet line folding (§3.1).
//! - RFC 5545 §3.3.11 `TEXT` escaping (`\\`, `\;`, `\,`, `\n`) and ASCII control-character
//!   stripping (`0x00..=0x08`, `0x0B..=0x1F`, `0x7F`) to prevent property injection.
//! - Strict `online_url` gating: omitted unless `include_online_url` is `true` AND the event is
//!   not `cancelled`.

use chrono::{DateTime, Utc};

use crate::{
    errors::AppError,
    models::events::{EventStatus, LocationType, Model as EventModel},
};

/// Maximum octets per physical iCalendar line, excluding the trailing `\r\n` (RFC 5545 §3.1).
pub const MAX_ICS_LINE_OCTETS: usize = 75;

/// Input parameters to serialize a single event as an RFC 5545 `VCALENDAR` document.
#[derive(Debug)]
pub struct EventIcsInput<'a> {
    pub event: &'a EventModel,
    pub frontend_url: &'a str,
    pub mail_domain: &'a str,
    pub now: DateTime<Utc>,
    /// Pre-evaluated via `policies::can_view_online_url` on an active authenticated viewer.
    /// Even when `true`, `online_url` is never emitted on `cancelled` events.
    pub include_online_url: bool,
}

/// Format a UTC timestamp in RFC 5545 `DATE-TIME` UTC form (`YYYYMMDDTHHMMSSZ`).
#[must_use]
pub fn format_ics_utc(dt: DateTime<Utc>) -> String {
    dt.format("%Y%m%dT%H%M%SZ").to_string()
}

/// Escape an RFC 5545 `TEXT` value (§3.3.11) and strip dangerous ASCII control characters.
#[must_use]
pub fn escape_ics_text(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::with_capacity(normalized.len() + 8);
    for ch in normalized.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            c if matches!(u32::from(c), 0x00..=0x08 | 0x0B..=0x1F | 0x7F) => {}
            c => out.push(c),
        }
    }
    out
}

/// Strip CR, LF, and ASCII control characters from URI / token components (`UID`, `URL`).
fn clean_ics_uri_component(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

/// Fold a single logical iCalendar content line (without `\r\n`) into CRLF-terminated physical
/// lines of at most 75 UTF-8 octets each, splitting strictly on UTF-8 `char` boundaries.
#[must_use]
pub fn fold_ics_line(line: &str) -> String {
    if line.len() <= MAX_ICS_LINE_OCTETS {
        let mut out = String::with_capacity(line.len() + 2);
        out.push_str(line);
        out.push_str("\r\n");
        return out;
    }

    let mut out = String::with_capacity(line.len() + (line.len() / 70 + 1) * 3);
    let mut remaining = line;
    let mut first = true;

    while !remaining.is_empty() {
        // Continuation lines begin with a single space (' ', 1 octet), leaving 74 octets for data.
        let budget = if first {
            MAX_ICS_LINE_OCTETS
        } else {
            MAX_ICS_LINE_OCTETS - 1
        };

        if remaining.len() <= budget {
            if !first {
                out.push(' ');
            }
            out.push_str(remaining);
            out.push_str("\r\n");
            break;
        }

        let mut split_at = budget;
        while split_at > 0 && !remaining.is_char_boundary(split_at) {
            split_at -= 1;
        }
        // Every UTF-8 code point is <= 4 bytes and `budget >= 74`, so `split_at > 0` always holds.
        let (chunk, rest) = remaining.split_at(split_at);
        if !first {
            out.push(' ');
        }
        out.push_str(chunk);
        out.push_str("\r\n");
        remaining = rest;
        first = false;
    }

    out
}

fn join_physical_venue(venue_name: Option<&str>, venue_address: Option<&str>) -> String {
    let name = venue_name.map(str::trim).filter(|s| !s.is_empty());
    let addr = venue_address.map(str::trim).filter(|s| !s.is_empty());
    match (name, addr) {
        (Some(n), Some(a)) => format!("{n}, {a}"),
        (Some(n), None) => n.to_string(),
        (None, Some(a)) => a.to_string(),
        (None, None) => String::new(),
    }
}

/// Build an RFC 5545 `.ics` document for a non-draft event.
///
/// # Errors
/// Returns `AppError::NotFound` if the event is `draft`, or `AppError::Internal` if stored
/// enums (`status` / `location_type`) are corrupt.
pub fn build_event_ics(input: &EventIcsInput<'_>) -> Result<String, AppError> {
    let event = input.event;
    let status = event.status_enum()?;
    if status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let location_type = event.location_type_enum()?;

    let allow_online_url = input.include_online_url && status != EventStatus::Cancelled;
    let authorized_online_url = if allow_online_url {
        event
            .online_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    };

    let ics_status = match status {
        EventStatus::Cancelled => "CANCELLED",
        EventStatus::Published | EventStatus::Completed => "CONFIRMED",
        EventStatus::Draft => unreachable!("checked above"),
    };

    let location_raw = match location_type {
        LocationType::InPerson | LocationType::Hybrid => {
            join_physical_venue(event.venue_name.as_deref(), event.venue_address.as_deref())
        }
        LocationType::Online => authorized_online_url
            .unwrap_or("Trực tuyến (xem liên kết trong ứng dụng)")
            .to_string(),
    };

    let frontend = clean_ics_uri_component(input.frontend_url)
        .trim_end_matches('/')
        .to_string();
    let domain = clean_ics_uri_component(input.mail_domain);
    let event_url = format!("{frontend}/events/{}", event.pid);

    let mut description_raw = String::new();
    description_raw.push_str(event.description.trim());
    description_raw.push_str("\n\nMúi giờ sự kiện: ");
    description_raw.push_str(event.timezone.trim());
    description_raw.push_str("\nTrang sự kiện: ");
    description_raw.push_str(&event_url);
    if let Some(url) = authorized_online_url {
        description_raw.push_str("\nLiên kết trực tuyến: ");
        description_raw.push_str(url);
    }

    let sequence = event.schedule_revision.max(0);

    let logical_lines = [
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//Event Platform//Event Calendar//VI".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "METHOD:PUBLISH".to_string(),
        "BEGIN:VEVENT".to_string(),
        format!("UID:event-{}@{domain}", event.pid),
        format!("DTSTAMP:{}", format_ics_utc(input.now)),
        format!("DTSTART:{}", format_ics_utc(event.starts_at.to_utc())),
        format!("DTEND:{}", format_ics_utc(event.ends_at.to_utc())),
        format!("SEQUENCE:{sequence}"),
        format!("STATUS:{ics_status}"),
        format!("SUMMARY:{}", escape_ics_text(&event.title)),
        format!("LOCATION:{}", escape_ics_text(&location_raw)),
        format!("DESCRIPTION:{}", escape_ics_text(&description_raw)),
        format!("URL:{event_url}"),
        "END:VEVENT".to_string(),
        "END:VCALENDAR".to_string(),
    ];

    let mut out = String::with_capacity(1024);
    for line in &logical_lines {
        out.push_str(&fold_ics_line(line));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use chrono::{FixedOffset, TimeZone};
    use uuid::Uuid;

    use super::*;

    fn sample_event(status: &str, location_type: &str, schedule_revision: i32) -> EventModel {
        let starts = Utc
            .with_ymd_and_hms(2026, 12, 20, 2, 0, 0)
            .unwrap()
            .with_timezone(&FixedOffset::east_opt(0).unwrap());
        let ends = Utc
            .with_ymd_and_hms(2026, 12, 20, 5, 30, 0)
            .unwrap()
            .with_timezone(&FixedOffset::east_opt(0).unwrap());
        EventModel {
            id: 42,
            pid: Uuid::parse_str("a1b2c3d4-e5f6-4a7b-8c9d-0e1f2a3b4c5d").unwrap(),
            title: "Rust & PostgreSQL Sharing".to_string(),
            description: "Chia sẻ kỹ thuật chuyên sâu.".to_string(),
            starts_at: starts,
            ends_at: ends,
            timezone: "Asia/Ho_Chi_Minh".to_string(),
            location_type: location_type.to_string(),
            venue_name: Some("Hội trường tầng 5".to_string()),
            venue_address: Some("123 Nguyễn Văn Linh, Đà Nẵng".to_string()),
            online_url: Some("https://meet.example.test/secret-room-99".to_string()),
            capacity: 100,
            venue_capacity_limit: 100_000,
            registration_opens_at: None,
            selection_criteria_note: None,
            finalized_at: None,
            finalized_by: None,
            finalize_reminder_sent_at: None,
            registered_count: 10,
            general_registered_count: 10,
            extra_registered_count: 0,
            allocated_extra_count: 0,
            registration_closes_at: None,
            cancellation_deadline: None,
            speaker_applications_enabled: true,
            speaker_application_closes_at: None,
            speaker_materials_closes_at: None,
            max_speakers: None,
            approved_speaker_count: 0,
            speaker_id: None,
            created_by: 1,
            status: status.to_string(),
            published_at: Some(starts),
            cancelled_at: None,
            cancellation_reason: None,
            completed_at: None,
            schedule_revision,
            banner_version: 0,
            created_at: starts,
            updated_at: starts,
        }
    }

    /// Unfold CRLF + single-space continuation lines per RFC 5545 §3.1.
    fn unfold_ics(ics: &str) -> Vec<String> {
        assert!(ics.ends_with("\r\n"), "ICS must end with CRLF");
        let without_trailing = &ics[..ics.len() - 2];
        let mut logical: Vec<String> = Vec::new();
        for physical in without_trailing.split("\r\n") {
            assert!(
                !physical.contains(['\r', '\n']),
                "bare CR or LF found inside line: {physical:?}"
            );
            assert!(
                physical.len() <= MAX_ICS_LINE_OCTETS,
                "physical line exceeds 75 UTF-8 octets ({} bytes): {physical:?}",
                physical.len()
            );
            if let Some(rest) = physical.strip_prefix(' ') {
                let last = logical
                    .last_mut()
                    .expect("continuation line without preceding header");
                last.push_str(rest);
            } else {
                logical.push(physical.to_string());
            }
        }
        logical
    }

    #[test]
    fn lines_end_with_crlf_and_never_exceed_75_utf8_bytes_across_vietnamese_multibyte_text() {
        let mut ev = sample_event("published", "hybrid", 3);
        ev.title =
            "Sự kiện chia sẻ kỹ thuật Rust & PostgreSQL chuyên sâu tại Đà Nẵng lần thứ 12 năm 2026"
                .to_string();
        ev.description = "Nội dung chi tiết: tối ưu hóa truy vấn, kiểm soát đồng thời (MVCC), zero-downtime migrations với lock_timeout và NOT VALID constraints trên hệ thống thực tế.".repeat(3);

        let now = Utc.with_ymd_and_hms(2026, 12, 1, 9, 15, 30).unwrap();
        let ics = build_event_ics(&EventIcsInput {
            event: &ev,
            frontend_url: "https://events.example.test/",
            mail_domain: "example.test",
            now,
            include_online_url: false,
        })
        .expect("build ics");

        // Verify valid UTF-8 and <= 75 bytes on every physical line, plus exact round-trip unfold.
        assert!(!ics.contains('\u{FFFD}'));
        let unfolded = unfold_ics(&ics);
        let summary = unfolded
            .iter()
            .find(|l| l.starts_with("SUMMARY:"))
            .expect("SUMMARY line");
        assert_eq!(summary, &format!("SUMMARY:{}", ev.title));
        assert!(unfolded.contains(&"DTSTART:20261220T020000Z".to_string()));
        assert!(unfolded.contains(&"DTEND:20261220T053000Z".to_string()));
        assert!(unfolded.contains(&"DTSTAMP:20261201T091530Z".to_string()));
        assert!(unfolded.contains(&"SEQUENCE:3".to_string()));
        assert!(unfolded.contains(&"STATUS:CONFIRMED".to_string()));
    }

    #[test]
    fn special_characters_and_crlf_cannot_inject_fake_ics_properties() {
        let mut ev = sample_event("published", "in_person", 0);
        ev.online_url = None;
        ev.title = "Talk; Part 1, 2\\3\r\nATTENDEE:mailto:evil@example.test\u{0007}".to_string();
        ev.description = "Line A\nLine B\rLine C; comma, slash\\ \u{001b}[31mred".to_string();
        ev.venue_name = Some("Room A, Floor 2; Building\\1\r\nVALARM:bad".to_string());

        let ics = build_event_ics(&EventIcsInput {
            event: &ev,
            frontend_url: "https://events.example.test",
            mail_domain: "example.test",
            now: Utc::now(),
            include_online_url: false,
        })
        .expect("build ics");

        let unfolded = unfold_ics(&ics);
        assert!(
            !unfolded.iter().any(|l| l.starts_with("ATTENDEE:")),
            "CRLF property injection must be neutralized: {unfolded:?}"
        );
        assert!(
            !unfolded.iter().any(|l| l.starts_with("VALARM:")),
            "CRLF venue injection must be neutralized: {unfolded:?}"
        );
        let summary = unfolded.iter().find(|l| l.starts_with("SUMMARY:")).unwrap();
        assert_eq!(
            summary,
            "SUMMARY:Talk\\; Part 1\\, 2\\\\3\\nATTENDEE:mailto:evil@example.test"
        );
    }

    #[test]
    fn status_and_online_url_gating_respect_authorization_and_cancelled_state() {
        let online_ev = sample_event("published", "online", 1);
        let secret = "https://meet.example.test/secret-room-99";

        // Unauthorized / guest viewer -> online_url omitted from both LOCATION and DESCRIPTION.
        let guest_ics = build_event_ics(&EventIcsInput {
            event: &online_ev,
            frontend_url: "https://events.example.test",
            mail_domain: "example.test",
            now: Utc::now(),
            include_online_url: false,
        })
        .unwrap();
        let guest_lines = unfold_ics(&guest_ics);
        assert!(!guest_lines.iter().any(|l| l.contains(secret)));
        assert!(
            guest_lines.contains(&"LOCATION:Trực tuyến (xem liên kết trong ứng dụng)".to_string())
        );

        // Authorized viewer -> online_url present in LOCATION (for online) and DESCRIPTION, never URL.
        let auth_ics = build_event_ics(&EventIcsInput {
            event: &online_ev,
            frontend_url: "https://events.example.test",
            mail_domain: "example.test",
            now: Utc::now(),
            include_online_url: true,
        })
        .unwrap();
        let auth_lines = unfold_ics(&auth_ics);
        assert!(auth_lines.contains(&format!("LOCATION:{secret}")));
        assert!(auth_lines
            .iter()
            .any(|l| l.starts_with("DESCRIPTION:") && l.contains(secret)));
        assert!(auth_lines.contains(&format!(
            "URL:https://events.example.test/events/{}",
            online_ev.pid
        )));

        // Cancelled event -> STATUS:CANCELLED and online_url omitted even if include_online_url = true!
        let cancelled_ev = sample_event("cancelled", "online", 2);
        let cancelled_ics = build_event_ics(&EventIcsInput {
            event: &cancelled_ev,
            frontend_url: "https://events.example.test",
            mail_domain: "example.test",
            now: Utc::now(),
            include_online_url: true,
        })
        .unwrap();
        let cancelled_lines = unfold_ics(&cancelled_ics);
        assert!(cancelled_lines.contains(&"STATUS:CANCELLED".to_string()));
        assert!(!cancelled_lines.iter().any(|l| l.contains(secret)));

        // Draft event -> NotFound.
        let draft_ev = sample_event("draft", "online", 0);
        assert!(matches!(
            build_event_ics(&EventIcsInput {
                event: &draft_ev,
                frontend_url: "https://events.example.test",
                mail_domain: "example.test",
                now: Utc::now(),
                include_online_url: true,
            }),
            Err(AppError::NotFound)
        ));
    }
}
