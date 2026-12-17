//! Pure-Rust RFC 5545 / RFC 7986 iCalendar (`VCALENDAR` / `VEVENT`) serializer (`P4-F07`).
//!
//! Enforces:
//! - CRLF (`\r\n`) line endings and UTF-8 character-boundary-safe 75-octet line folding (§3.1).
//! - RFC 5545 §3.3.11 `TEXT` escaping (`\\`, `\;`, `\,`, `\n`) and ASCII control-character
//!   stripping (`0x00..=0x08`, `0x0B..=0x1F`, `0x7F`) to prevent property injection.
//! - Deterministic `DTSTAMP` / `LAST-MODIFIED` derived from authoritative `updated_at` timestamps
//!   so ETag and conditional `If-None-Match` (`304 Not Modified`) remain stable across polls.
//! - Strict `online_url` gating: omitted unless `include_online_url` is `true` AND the event is
//!   not `cancelled`.

use chrono::{DateTime, FixedOffset, Utc};
use sha2::{Digest, Sha256};

use crate::{
    errors::AppError,
    models::{
        events::{EventStatus, LocationType, Model as EventModel},
        speaker_submissions::Model as SpeakerSubmissionModel,
    },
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

/// Entry inside a multi-event `.ics` calendar feed (`Finding 36`).
#[derive(Debug, Clone, Copy)]
pub struct EventFeedEntry<'a> {
    pub event: &'a EventModel,
    pub include_online_url: bool,
}

/// Optional volunteer shift rendered inside a personal calendar feed (`P4-F04` + `P4-F07`).
#[derive(Debug, Clone)]
pub struct VolunteerShiftFeedEntry {
    pub assignment_pid: uuid::Uuid,
    pub event_pid: uuid::Uuid,
    pub event_title: String,
    pub event_starts_at: DateTime<FixedOffset>,
    pub event_ends_at: DateTime<FixedOffset>,
    pub event_status: String,
    pub event_location_type: String,
    pub event_venue_name: Option<String>,
    pub event_venue_address: Option<String>,
    pub role_title: String,
    pub review_note: Option<String>,
    pub updated_at: DateTime<FixedOffset>,
}

/// Input parameters to serialize a scheduled approved talk as a single-session `.ics` file.
#[derive(Debug)]
pub struct SessionIcsInput<'a> {
    pub event: &'a EventModel,
    pub submission: &'a SpeakerSubmissionModel,
    pub speaker_names: &'a [String],
    pub frontend_url: &'a str,
    pub mail_domain: &'a str,
    pub include_online_url: bool,
    pub reminder_minutes: Option<i16>,
    pub organizer_email: Option<&'a str>,
}

/// Configuration for rendering multi-event RFC 5545 / RFC 7986 calendar feeds.
#[derive(Debug, Clone)]
pub struct CalendarFeedOptions<'a> {
    pub calendar_name: &'a str,
    pub frontend_url: &'a str,
    pub mail_domain: &'a str,
    pub organizer_email: Option<&'a str>,
    pub refresh_interval_minutes: u32,
    pub reminder_minutes: Option<i16>,
}

struct IcsRenderCtx {
    frontend: String,
    domain: String,
    organizer_email: String,
    reminder_minutes: Option<i16>,
}

impl IcsRenderCtx {
    fn new(
        frontend_url: &str,
        mail_domain: &str,
        organizer_email: Option<&str>,
        reminder_minutes: Option<i16>,
    ) -> Self {
        let frontend = clean_ics_uri_component(frontend_url)
            .trim_end_matches('/')
            .to_string();
        let domain = clean_ics_uri_component(mail_domain);
        let org = organizer_email
            .map(|raw| extract_organizer_email(raw, &domain))
            .unwrap_or_else(|| format!("no-reply@{domain}"));
        Self {
            frontend,
            domain,
            organizer_email: org,
            reminder_minutes,
        }
    }
}

/// Extract a sanitized bare email address for `ORGANIZER:mailto:...`, falling back
/// to `no-reply@{mail_domain}` if the configured `mail.from` lacks a valid address.
#[must_use]
pub fn extract_organizer_email(mail_from: &str, mail_domain: &str) -> String {
    let trimmed = mail_from.trim();
    let candidate = if let (Some(start), Some(end)) = (trimmed.rfind('<'), trimmed.rfind('>')) {
        if start < end {
            &trimmed[start + 1..end]
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    let cleaned = clean_ics_uri_component(candidate);
    let stripped = cleaned
        .strip_prefix("mailto:")
        .or_else(|| cleaned.strip_prefix("MAILTO:"))
        .unwrap_or(&cleaned);
    if stripped.contains('@') && !stripped.is_empty() {
        stripped.to_string()
    } else {
        format!("no-reply@{}", clean_ics_uri_component(mail_domain))
    }
}

/// Format an RFC 5545 `DURATION` value for `REFRESH-INTERVAL` / `X-PUBLISHED-TTL`.
#[must_use]
pub fn format_ics_refresh_duration(minutes: u32) -> String {
    let mins = minutes.max(1);
    if mins.is_multiple_of(60) {
        format!("PT{}H", mins / 60)
    } else {
        format!("PT{mins}M")
    }
}

/// Compute a strong quoted SHA-256 `ETag` header value for a rendered `.ics` body.
#[must_use]
pub fn compute_ics_etag(ics_body: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(ics_body.as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("\"{digest}\"")
}

fn normalize_etag_token(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed == "*" {
        return Some("*");
    }
    let without_weak = trimmed.strip_prefix("W/").unwrap_or(trimmed).trim();
    without_weak
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
}

/// Evaluate RFC 9110 `If-None-Match` weak/strong match semantics against a current `ETag`.
#[must_use]
pub fn if_none_match_matches(header_value: &str, current_etag: &str) -> bool {
    let Some(target) = normalize_etag_token(current_etag) else {
        return false;
    };
    header_value
        .split(',')
        .filter_map(normalize_etag_token)
        .any(|candidate| candidate == "*" || candidate == target)
}

/// Format a UTC timestamp as an RFC 7231 IMF-fixdate HTTP header value (`Last-Modified`).
#[must_use]
pub fn format_http_date(dt: DateTime<Utc>) -> String {
    dt.format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

fn append_vtimezone_asia_hcm(out: &mut Vec<String>) {
    out.push("BEGIN:VTIMEZONE".to_string());
    out.push("TZID:Asia/Ho_Chi_Minh".to_string());
    out.push("BEGIN:STANDARD".to_string());
    out.push("DTSTART:19700101T000000".to_string());
    out.push("TZOFFSETFROM:+0700".to_string());
    out.push("TZOFFSETTO:+0700".to_string());
    out.push("TZNAME:+07".to_string());
    out.push("END:STANDARD".to_string());
    out.push("END:VTIMEZONE".to_string());
}

fn append_valarm_lines(out: &mut Vec<String>, summary: &str, reminder_minutes: Option<i16>) {
    if let Some(mins) = reminder_minutes.filter(|m| *m > 0) {
        out.push("BEGIN:VALARM".to_string());
        out.push("ACTION:DISPLAY".to_string());
        out.push(format!("DESCRIPTION:{}", escape_ics_text(summary)));
        out.push(format!("TRIGGER:-PT{mins}M"));
        out.push("END:VALARM".to_string());
    }
}

fn format_categories_line(tags: &[String]) -> Option<String> {
    let categories: Vec<String> = tags
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(escape_ics_text)
        .collect();
    if categories.is_empty() {
        None
    } else {
        Some(format!("CATEGORIES:{}", categories.join(",")))
    }
}

fn authorized_online_url(
    event: &EventModel,
    include_online_url: bool,
    status: EventStatus,
) -> Option<&str> {
    if include_online_url && status != EventStatus::Cancelled {
        event
            .online_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    } else {
        None
    }
}

fn push_cancellation_prefix(out: &mut String, event: &EventModel, status: EventStatus) {
    if status == EventStatus::Cancelled {
        if let Some(reason) = event
            .cancellation_reason
            .as_deref()
            .map(str::trim)
            .filter(|r| !r.is_empty())
        {
            out.push_str("Cancelled: ");
            out.push_str(reason);
            out.push_str("\n\n");
        }
    }
}

fn format_event_description(
    event: &EventModel,
    status: EventStatus,
    event_url: &str,
    online_url: Option<&str>,
) -> String {
    let mut description_raw = String::new();
    push_cancellation_prefix(&mut description_raw, event, status);
    description_raw.push_str(event.description.trim());
    description_raw.push_str("\n\nEvent timezone: ");
    description_raw.push_str(event.timezone.trim());
    description_raw.push_str("\nEvent page: ");
    description_raw.push_str(event_url);
    if let Some(url) = online_url {
        description_raw.push_str("\nOnline link: ");
        description_raw.push_str(url);
    }
    description_raw
}

fn resolve_session_location(
    event: &EventModel,
    location_type: LocationType,
    status: EventStatus,
    room: Option<&str>,
    online_url: Option<&str>,
) -> String {
    match location_type {
        LocationType::InPerson | LocationType::Hybrid => {
            let venue =
                join_physical_venue(event.venue_name.as_deref(), event.venue_address.as_deref());
            match room {
                Some(r) if venue != "TBA" => format!("{r} — {venue}"),
                Some(r) => r.to_string(),
                None => venue,
            }
        }
        LocationType::Online => {
            if status == EventStatus::Cancelled {
                "Online (cancelled)".to_string()
            } else {
                match (online_url, room) {
                    (Some(url), _) => url.to_string(),
                    (None, Some(r)) => format!("Online — {r}"),
                    (None, None) => "Online (see the link in the app)".to_string(),
                }
            }
        }
    }
}

fn format_session_description(
    input: &SessionIcsInput<'_>,
    status: EventStatus,
    event_url: &str,
    online_url: Option<&str>,
) -> String {
    let mut description_raw = String::new();
    push_cancellation_prefix(&mut description_raw, input.event, status);
    description_raw.push_str("Event: ");
    description_raw.push_str(input.event.title.trim());
    if !input.speaker_names.is_empty() {
        description_raw.push_str("\nSpeakers: ");
        description_raw.push_str(&input.speaker_names.join(", "));
    }
    if let Some(topic_desc) = input
        .submission
        .topic_description
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        description_raw.push_str("\n\n");
        description_raw.push_str(topic_desc);
    }
    description_raw.push_str("\n\nEvent timezone: ");
    description_raw.push_str(input.event.timezone.trim());
    description_raw.push_str("\nEvent page: ");
    description_raw.push_str(event_url);
    if let Some(url) = online_url {
        description_raw.push_str("\nOnline link: ");
        description_raw.push_str(url);
    }
    description_raw
}

fn fold_logical_lines(logical_lines: &[String], capacity_hint: usize) -> String {
    let mut out = String::with_capacity(capacity_hint);
    for line in logical_lines {
        out.push_str(&fold_ics_line(line));
    }
    out
}

fn append_vevent_lines(
    out: &mut Vec<String>,
    event: &EventModel,
    ctx: &IcsRenderCtx,
    include_online_url: bool,
) -> Result<(), AppError> {
    let status = event.status_enum()?;
    if status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let location_type = event.location_type_enum()?;
    let online_url = authorized_online_url(event, include_online_url, status);

    let ics_status = match status {
        EventStatus::Cancelled => "CANCELLED",
        EventStatus::Published | EventStatus::Completed => "CONFIRMED",
        EventStatus::Draft => unreachable!("checked above"),
    };

    let location_raw = match location_type {
        LocationType::InPerson | LocationType::Hybrid => {
            join_physical_venue(event.venue_name.as_deref(), event.venue_address.as_deref())
        }
        LocationType::Online => {
            if status == EventStatus::Cancelled {
                "Online (cancelled)".to_string()
            } else {
                online_url
                    .unwrap_or("Online (see the link in the app)")
                    .to_string()
            }
        }
    };

    let event_url = format!("{}/events/{}", ctx.frontend, event.pid);
    let description_raw = format_event_description(event, status, &event_url, online_url);

    let updated = format_ics_utc(event.updated_at.with_timezone(&Utc));
    let sequence = event.schedule_revision.max(0);

    out.push("BEGIN:VEVENT".to_string());
    out.push(format!("UID:event-{}@{}", event.pid, ctx.domain));
    out.push(format!("DTSTAMP:{updated}"));
    out.push(format!("LAST-MODIFIED:{updated}"));
    out.push(format!(
        "DTSTART:{}",
        format_ics_utc(event.starts_at.to_utc())
    ));
    out.push(format!("DTEND:{}", format_ics_utc(event.ends_at.to_utc())));
    out.push(format!("SEQUENCE:{sequence}"));
    out.push(format!("STATUS:{ics_status}"));
    out.push(format!("SUMMARY:{}", escape_ics_text(&event.title)));
    out.push(format!("LOCATION:{}", escape_ics_text(&location_raw)));
    out.push(format!("DESCRIPTION:{}", escape_ics_text(&description_raw)));
    if let Some(categories_line) = format_categories_line(&event.topic_tags) {
        out.push(categories_line);
    }
    out.push(format!(
        "ORGANIZER;CN=\"FCAJ Da Nang\":mailto:{}",
        ctx.organizer_email
    ));
    out.push(format!("URL:{event_url}"));
    if status != EventStatus::Cancelled {
        append_valarm_lines(out, &event.title, ctx.reminder_minutes);
    }
    out.push("END:VEVENT".to_string());
    Ok(())
}

fn append_volunteer_vevent_lines(
    out: &mut Vec<String>,
    shift: &VolunteerShiftFeedEntry,
    ctx: &IcsRenderCtx,
) {
    let is_cancelled = shift.event_status == EventStatus::Cancelled.as_str();
    let ics_status = if is_cancelled {
        "CANCELLED"
    } else {
        "CONFIRMED"
    };
    let summary_raw = format!("Volunteer: {} — {}", shift.role_title, shift.event_title);
    let location_raw = match shift.event_location_type.as_str() {
        "in_person" | "hybrid" => join_physical_venue(
            shift.event_venue_name.as_deref(),
            shift.event_venue_address.as_deref(),
        ),
        _ => "Online".to_string(),
    };
    let event_url = format!("{}/events/{}", ctx.frontend, shift.event_pid);
    let mut description_raw = format!(
        "Volunteer role: {}\nEvent: {}",
        shift.role_title, shift.event_title
    );
    if let Some(note) = shift
        .review_note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        description_raw.push_str("\nNote: ");
        description_raw.push_str(note);
    }
    description_raw.push_str("\nEvent page: ");
    description_raw.push_str(&event_url);

    let updated = format_ics_utc(shift.updated_at.with_timezone(&Utc));

    out.push("BEGIN:VEVENT".to_string());
    out.push(format!(
        "UID:volunteer-{}@{}",
        shift.assignment_pid, ctx.domain
    ));
    out.push(format!("DTSTAMP:{updated}"));
    out.push(format!("LAST-MODIFIED:{updated}"));
    out.push(format!(
        "DTSTART:{}",
        format_ics_utc(shift.event_starts_at.to_utc())
    ));
    out.push(format!(
        "DTEND:{}",
        format_ics_utc(shift.event_ends_at.to_utc())
    ));
    out.push("SEQUENCE:0".to_string());
    out.push(format!("STATUS:{ics_status}"));
    out.push(format!("SUMMARY:{}", escape_ics_text(&summary_raw)));
    out.push(format!("LOCATION:{}", escape_ics_text(&location_raw)));
    out.push(format!("DESCRIPTION:{}", escape_ics_text(&description_raw)));
    out.push("CATEGORIES:Volunteer".to_string());
    out.push(format!(
        "ORGANIZER;CN=\"FCAJ Da Nang\":mailto:{}",
        ctx.organizer_email
    ));
    out.push(format!("URL:{event_url}"));
    if !is_cancelled {
        append_valarm_lines(out, &summary_raw, ctx.reminder_minutes);
    }
    out.push("END:VEVENT".to_string());
}

/// Build an RFC 5545 `.ics` document for a non-draft event with optional reminder/organizer.
///
/// # Errors
/// Returns `AppError::NotFound` if the event is `draft`, or `AppError::Internal` if stored
/// enums (`status` / `location_type`) are corrupt.
pub fn build_event_ics_with_options(
    input: &EventIcsInput<'_>,
    reminder_minutes: Option<i16>,
    organizer_email: Option<&str>,
) -> Result<String, AppError> {
    let _ = input.now;
    let ctx = IcsRenderCtx::new(
        input.frontend_url,
        input.mail_domain,
        organizer_email,
        reminder_minutes,
    );

    let mut logical_lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//Event Platform//Event Calendar//VI".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "METHOD:PUBLISH".to_string(),
        "X-WR-TIMEZONE:Asia/Ho_Chi_Minh".to_string(),
    ];
    append_vtimezone_asia_hcm(&mut logical_lines);
    append_vevent_lines(
        &mut logical_lines,
        input.event,
        &ctx,
        input.include_online_url,
    )?;
    logical_lines.push("END:VCALENDAR".to_string());

    Ok(fold_logical_lines(&logical_lines, 1024))
}

/// Build an RFC 5545 `.ics` document for a non-draft event.
///
/// # Errors
/// Returns `AppError::NotFound` if the event is `draft`, or `AppError::Internal` if stored
/// enums (`status` / `location_type`) are corrupt.
pub fn build_event_ics(input: &EventIcsInput<'_>) -> Result<String, AppError> {
    build_event_ics_with_options(input, None, None)
}

/// Build an RFC 5545 `.ics` document for a single scheduled approved talk session (`P4-F07-T05`).
///
/// # Errors
/// Returns `AppError::NotFound` if the parent event is `draft` or the submission lacks valid
/// `session_starts_at` / `session_ends_at` bounds.
pub fn build_session_ics(input: &SessionIcsInput<'_>) -> Result<String, AppError> {
    let status = input.event.status_enum()?;
    if status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let (Some(starts_at), Some(ends_at)) = (
        input.submission.session_starts_at,
        input.submission.session_ends_at,
    ) else {
        return Err(AppError::NotFound);
    };
    if ends_at <= starts_at {
        return Err(AppError::NotFound);
    }

    let ctx = IcsRenderCtx::new(
        input.frontend_url,
        input.mail_domain,
        input.organizer_email,
        input.reminder_minutes,
    );
    let location_type = input.event.location_type_enum()?;
    let online_url = authorized_online_url(input.event, input.include_online_url, status);
    let room = input
        .submission
        .session_room
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let location_raw =
        resolve_session_location(input.event, location_type, status, room, online_url);

    let ics_status = match status {
        EventStatus::Cancelled => "CANCELLED",
        EventStatus::Published | EventStatus::Completed => "CONFIRMED",
        EventStatus::Draft => unreachable!("checked above"),
    };
    let event_url = format!("{}/events/{}", ctx.frontend, input.event.pid);
    let description_raw = format_session_description(input, status, &event_url, online_url);

    let authoritative_updated = if input.submission.updated_at > input.event.updated_at {
        input.submission.updated_at
    } else {
        input.event.updated_at
    };
    let updated = format_ics_utc(authoritative_updated.with_timezone(&Utc));
    let sequence = input.event.schedule_revision.max(0);

    let mut logical_lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//Event Platform//Session Calendar//VI".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "METHOD:PUBLISH".to_string(),
        "X-WR-TIMEZONE:Asia/Ho_Chi_Minh".to_string(),
    ];
    append_vtimezone_asia_hcm(&mut logical_lines);
    logical_lines.push("BEGIN:VEVENT".to_string());
    logical_lines.push(format!(
        "UID:session-{}@{}",
        input.submission.pid, ctx.domain
    ));
    logical_lines.push(format!("DTSTAMP:{updated}"));
    logical_lines.push(format!("LAST-MODIFIED:{updated}"));
    logical_lines.push(format!("DTSTART:{}", format_ics_utc(starts_at.to_utc())));
    logical_lines.push(format!("DTEND:{}", format_ics_utc(ends_at.to_utc())));
    logical_lines.push(format!("SEQUENCE:{sequence}"));
    logical_lines.push(format!("STATUS:{ics_status}"));
    logical_lines.push(format!(
        "SUMMARY:{}",
        escape_ics_text(&input.submission.topic_title)
    ));
    logical_lines.push(format!("LOCATION:{}", escape_ics_text(&location_raw)));
    logical_lines.push(format!("DESCRIPTION:{}", escape_ics_text(&description_raw)));
    if let Some(categories_line) = format_categories_line(&input.submission.tags) {
        logical_lines.push(categories_line);
    }
    logical_lines.push(format!(
        "ORGANIZER;CN=\"FCAJ Da Nang\":mailto:{}",
        ctx.organizer_email
    ));
    logical_lines.push(format!("URL:{event_url}"));
    if status != EventStatus::Cancelled {
        append_valarm_lines(
            &mut logical_lines,
            &input.submission.topic_title,
            ctx.reminder_minutes,
        );
    }
    logical_lines.push("END:VEVENT".to_string());
    logical_lines.push("END:VCALENDAR".to_string());

    Ok(fold_logical_lines(&logical_lines, 1024))
}

/// Render a subscribable multi-event RFC 5545 / RFC 7986 `VCALENDAR` feed (`P4-F07-T03`).
///
/// # Errors
/// Returns `AppError::Internal` if a non-draft event carries corrupt status or location enums.
pub fn build_events_feed_ics_with_options(
    options: &CalendarFeedOptions<'_>,
    entries: &[EventFeedEntry<'_>],
    volunteer_shifts: &[VolunteerShiftFeedEntry],
) -> Result<String, AppError> {
    let ctx = IcsRenderCtx::new(
        options.frontend_url,
        options.mail_domain,
        options.organizer_email,
        options.reminder_minutes,
    );
    let refresh_duration = format_ics_refresh_duration(options.refresh_interval_minutes);

    let mut logical_lines = vec![
        "BEGIN:VCALENDAR".to_string(),
        "VERSION:2.0".to_string(),
        "PRODID:-//FCAJ Da Nang//Event Calendar Feed//EN".to_string(),
        "CALSCALE:GREGORIAN".to_string(),
        "METHOD:PUBLISH".to_string(),
        format!("X-WR-CALNAME:{}", escape_ics_text(options.calendar_name)),
        "X-WR-TIMEZONE:Asia/Ho_Chi_Minh".to_string(),
        format!("REFRESH-INTERVAL;VALUE=DURATION:{refresh_duration}"),
        format!("X-PUBLISHED-TTL:{refresh_duration}"),
    ];
    append_vtimezone_asia_hcm(&mut logical_lines);
    for entry in entries {
        if entry.event.status == EventStatus::Draft.as_str() {
            continue;
        }
        append_vevent_lines(
            &mut logical_lines,
            entry.event,
            &ctx,
            entry.include_online_url,
        )?;
    }
    for shift in volunteer_shifts {
        append_volunteer_vevent_lines(&mut logical_lines, shift, &ctx);
    }
    logical_lines.push("END:VCALENDAR".to_string());

    Ok(fold_logical_lines(&logical_lines, 2048))
}

/// Render a subscribable multi-event RFC 5545 `VCALENDAR` feed (`Finding 36`).
///
/// # Errors
/// Returns `AppError::Internal` if a non-draft event carries corrupt status or location enums.
pub fn build_events_feed_ics(
    calendar_name: &str,
    entries: &[EventFeedEntry<'_>],
    frontend_url: &str,
    mail_domain: &str,
    now: DateTime<Utc>,
) -> Result<String, AppError> {
    let _ = now;
    build_events_feed_ics_with_options(
        &CalendarFeedOptions {
            calendar_name,
            frontend_url,
            mail_domain,
            organizer_email: None,
            refresh_interval_minutes: 60,
            reminder_minutes: None,
        },
        entries,
        &[],
    )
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
            description: "In-depth technical sharing.".to_string(),
            starts_at: starts,
            ends_at: ends,
            timezone: "Asia/Ho_Chi_Minh".to_string(),
            location_type: location_type.to_string(),
            venue_name: Some("Conference Room, Floor 5".to_string()),
            venue_address: Some("123 Nguyen Van Linh Street, Da Nang".to_string()),
            online_url: Some("https://meet.example.test/secret-room-99".to_string()),
            capacity: 100,
            venue_capacity_limit: 100_000,
            registration_opens_at: None,
            selection_criteria_note: None,
            finalized_at: None,
            finalized_by: None,
            finalize_reminder_sent_at: None,
            registered_count: 10,
            registration_closes_at: None,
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
            recap_markdown: None,
            recording_url: None,
            series_id: None,
            topic_tags: Vec::new(),
            qa_enabled: true,
            qa_require_check_in: false,
            rsvp_reconfirmation_enabled: true,
            rsvp_reconfirmation_lead_hours: 48,
            rsvp_reconfirmation_auto_release_enabled: false,
            rsvp_reconfirmation_deadline_hours: None,
            networking_directory_enabled: true,
            live_engagement_enabled: true,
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
    fn lines_end_with_crlf_and_never_exceed_75_utf8_bytes_with_multibyte_text() {
        let mut ev = sample_event("published", "hybrid", 3);
        ev.title =
            "The 12th in-depth Rust and PostgreSQL technical event in Da Nang, 2026".to_string();
        ev.description = "Details: query optimization, concurrency control (MVCC), and zero-downtime migrations with lock_timeout and NOT VALID constraints in production systems.".repeat(3);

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
        assert_eq!(
            summary,
            &format!("SUMMARY:{}", ev.title.replace(',', "\\,"))
        );
        assert!(unfolded.contains(&"DTSTART:20261220T020000Z".to_string()));
        assert!(unfolded.contains(&"DTEND:20261220T053000Z".to_string()));
        assert!(unfolded.contains(&"DTSTAMP:20261220T020000Z".to_string()));
        assert!(unfolded.contains(&"LAST-MODIFIED:20261220T020000Z".to_string()));
        assert!(unfolded.contains(&"SEQUENCE:3".to_string()));
        assert!(unfolded.contains(&"STATUS:CONFIRMED".to_string()));
        assert!(unfolded.contains(&"TZID:Asia/Ho_Chi_Minh".to_string()));
        assert!(unfolded.contains(&"X-WR-TIMEZONE:Asia/Ho_Chi_Minh".to_string()));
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
        assert!(guest_lines.contains(&"LOCATION:Online (see the link in the app)".to_string()));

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

    #[test]
    #[allow(clippy::too_many_lines)]
    fn deterministic_dtstamp_vtimezone_valarm_cancellation_and_etag() {
        let mut ev = sample_event("published", "hybrid", 1);
        ev.topic_tags = vec!["Rust".to_string(), "AI, Systems".to_string()];

        let ics_a = build_events_feed_ics_with_options(
            &CalendarFeedOptions {
                calendar_name: "FCAJ Test",
                frontend_url: "https://events.example.test",
                mail_domain: "example.test",
                organizer_email: Some("FCAJ Team <team@example.test>"),
                refresh_interval_minutes: 60,
                reminder_minutes: Some(30),
            },
            &[EventFeedEntry {
                event: &ev,
                include_online_url: false,
            }],
            &[],
        )
        .unwrap();
        let ics_b = build_events_feed_ics_with_options(
            &CalendarFeedOptions {
                calendar_name: "FCAJ Test",
                frontend_url: "https://events.example.test",
                mail_domain: "example.test",
                organizer_email: Some("FCAJ Team <team@example.test>"),
                refresh_interval_minutes: 60,
                reminder_minutes: Some(30),
            },
            &[EventFeedEntry {
                event: &ev,
                include_online_url: false,
            }],
            &[],
        )
        .unwrap();
        assert_eq!(ics_a, ics_b, "feed output must be deterministic");
        let etag = compute_ics_etag(&ics_a);
        assert!(if_none_match_matches(&etag, &etag));
        assert!(if_none_match_matches(
            &format!("W/{etag}, \"other\""),
            &etag
        ));
        assert!(!if_none_match_matches("\"different\"", &etag));

        let lines = unfold_ics(&ics_a);
        assert!(lines.contains(&"BEGIN:VTIMEZONE".to_string()));
        assert!(lines.contains(&"TZID:Asia/Ho_Chi_Minh".to_string()));
        assert!(lines.contains(&"REFRESH-INTERVAL;VALUE=DURATION:PT1H".to_string()));
        assert!(lines.contains(&"X-PUBLISHED-TTL:PT1H".to_string()));
        assert!(lines.contains(&"CATEGORIES:Rust,AI\\, Systems".to_string()));
        assert!(
            lines.contains(&"ORGANIZER;CN=\"FCAJ Da Nang\":mailto:team@example.test".to_string())
        );
        assert!(lines.contains(&"BEGIN:VALARM".to_string()));
        assert!(lines.contains(&"TRIGGER:-PT30M".to_string()));

        // Cancelled event emits STATUS:CANCELLED, cancellation reason, and omits VALARM.
        let mut cancelled = sample_event("cancelled", "online", 4);
        cancelled.cancellation_reason = Some("Typhoon safety closure".to_string());
        let cancelled_ics = build_event_ics_with_options(
            &EventIcsInput {
                event: &cancelled,
                frontend_url: "https://events.example.test",
                mail_domain: "example.test",
                now: Utc::now(),
                include_online_url: true,
            },
            Some(15),
            None,
        )
        .unwrap();
        let cancelled_lines = unfold_ics(&cancelled_ics);
        assert!(cancelled_lines.contains(&"STATUS:CANCELLED".to_string()));
        assert!(!cancelled_lines.iter().any(|l| l == "BEGIN:VALARM"));
        assert!(cancelled_lines
            .iter()
            .any(|l| l.starts_with("DESCRIPTION:Cancelled: Typhoon safety closure")));
    }

    #[test]
    fn session_and_volunteer_shift_vevents_render_rfc5545_fields() {
        let ev = sample_event("published", "in_person", 2);
        let submission = SpeakerSubmissionModel {
            id: 10,
            pid: Uuid::parse_str("11111111-2222-4333-8444-555555555555").unwrap(),
            participation_id: 99,
            participation_type: "approved".to_string(),
            topic_title: "Async Rust in Production".to_string(),
            topic_description: Some("Deep dive on tokio runtimes.".to_string()),
            speaker_bio: None,
            tags: vec!["Rust".to_string(), "Tokio".to_string()],
            estimated_duration_minutes: Some(45),
            notes_to_admin: None,
            submitted_at: ev.starts_at,
            reviewed_by: None,
            reviewed_at: None,
            review_note: None,
            created_at: ev.starts_at,
            updated_at: ev.updated_at,
            session_starts_at: Some(ev.starts_at),
            session_ends_at: Some(ev.starts_at + chrono::Duration::minutes(45)),
            session_room: Some("Hall B".to_string()),
            display_order: 1,
            speaker_share_slides: false,
            admin_share_slides_approved: false,
            speaker_allow_public_slides: false,
            admin_public_slides_approved: false,
            revision_count: 1,
            private_notes: None,
            recording_url: None,
            repo_url: None,
            resources_locked_by_admin: false,
            topic_request_id: None,
            approved_by: None,
            approved_at: None,
            approval_note: None,
            reviewed_from_status: None,
        };
        let speakers = vec!["Alice Nguyen".to_string()];
        let session_ics = build_session_ics(&SessionIcsInput {
            event: &ev,
            submission: &submission,
            speaker_names: &speakers,
            frontend_url: "https://events.example.test",
            mail_domain: "example.test",
            include_online_url: false,
            reminder_minutes: Some(15),
            organizer_email: None,
        })
        .unwrap();
        let session_lines = unfold_ics(&session_ics);
        assert!(session_lines.contains(
            &"UID:session-11111111-2222-4333-8444-555555555555@example.test".to_string()
        ));
        assert!(session_lines.contains(&"SUMMARY:Async Rust in Production".to_string()));
        assert!(session_lines.contains(&"CATEGORIES:Rust,Tokio".to_string()));
        assert!(session_lines.contains(&"TRIGGER:-PT15M".to_string()));
        assert!(session_lines
            .iter()
            .any(|l| l.starts_with("LOCATION:Hall B — ")));

        let shift = VolunteerShiftFeedEntry {
            assignment_pid: Uuid::parse_str("22222222-3333-4444-8555-666666666666").unwrap(),
            event_pid: ev.pid,
            event_title: ev.title.clone(),
            event_starts_at: ev.starts_at,
            event_ends_at: ev.ends_at,
            event_status: "published".to_string(),
            event_location_type: "in_person".to_string(),
            event_venue_name: ev.venue_name.clone(),
            event_venue_address: ev.venue_address.clone(),
            role_title: "Check-in Desk".to_string(),
            review_note: Some("Arrive 30 minutes early".to_string()),
            updated_at: ev.updated_at,
        };
        let feed_ics = build_events_feed_ics_with_options(
            &CalendarFeedOptions {
                calendar_name: "Personal",
                frontend_url: "https://events.example.test",
                mail_domain: "example.test",
                organizer_email: None,
                refresh_interval_minutes: 60,
                reminder_minutes: None,
            },
            &[],
            &[shift],
        )
        .unwrap();
        let feed_lines = unfold_ics(&feed_ics);
        assert!(feed_lines.contains(
            &"UID:volunteer-22222222-3333-4444-8555-666666666666@example.test".to_string()
        ));
        assert!(feed_lines.contains(&"CATEGORIES:Volunteer".to_string()));
    }
}
