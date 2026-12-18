//! Admin-entered event agenda (`GET`/`PUT /admin/events/{id}/agenda`, `GET /events/{id}/agenda`).
//!
//! The admin saves the whole list at once: the service replaces every row of the event inside
//! one locking transaction, so readers never see half an agenda.

use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;

use crate::{
    authz::{Actor, EventStaffRole},
    errors::AppError,
    models::{
        event_agenda_items::{
            Model as AgendaItem, NewAgendaItem, DESCRIPTION_MAX, MAX_ITEMS_PER_EVENT, ROOM_MAX,
            SPEAKER_NAME_MAX, TITLE_MAX,
        },
        events::{EventStatus, Model},
    },
    services::{
        begin_locking_tx,
        realtime::{self, EventAudience, RealtimeModule},
    },
};

use super::{
    lifecycle::lock_and_guard,
    parse_pid,
    validation::{transition, FieldErrors},
};

/// One agenda item as the admin sent it (strings already cleaned and trimmed).
#[derive(Debug, Clone)]
pub struct AgendaItemInput {
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub title: String,
    pub description: Option<String>,
    pub speaker_name: Option<String>,
    pub room: Option<String>,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.is_empty())
}

/// Validate every item against the event window and the column limits. Errors are keyed
/// `items.{index}.{field}` so the form can show them next to the right row.
fn validate_items(
    event: &Model,
    items: Vec<AgendaItemInput>,
) -> Result<Vec<NewAgendaItem>, AppError> {
    if items.len() > MAX_ITEMS_PER_EVENT {
        return Err(AppError::validation(
            "items",
            "too_many_items",
            "Agenda tối đa 50 mục.",
        ));
    }
    let event_start = event.starts_at.to_utc();
    let event_end = event.ends_at.to_utc();
    let mut errs = FieldErrors::default();
    let mut out = Vec::with_capacity(items.len());
    for (i, item) in items.into_iter().enumerate() {
        let key = |field: &str| format!("items.{i}.{field}");
        let title_len = item.title.chars().count();
        if title_len == 0 || title_len > TITLE_MAX {
            errs.push(&key("title"), "length", "Tiêu đề phải từ 1 đến 200 ký tự.");
        }
        let description = non_empty(item.description);
        if description
            .as_deref()
            .is_some_and(|d| d.chars().count() > DESCRIPTION_MAX)
        {
            errs.push(&key("description"), "length", "Mô tả tối đa 2000 ký tự.");
        }
        let speaker_name = non_empty(item.speaker_name);
        if speaker_name
            .as_deref()
            .is_some_and(|s| s.chars().count() > SPEAKER_NAME_MAX)
        {
            errs.push(
                &key("speaker_name"),
                "length",
                "Tên diễn giả tối đa 120 ký tự.",
            );
        }
        let room = non_empty(item.room);
        if room
            .as_deref()
            .is_some_and(|r| r.chars().count() > ROOM_MAX)
        {
            errs.push(&key("room"), "length", "Phòng tối đa 120 ký tự.");
        }
        if item.ends_at <= item.starts_at {
            errs.push(
                &key("ends_at"),
                "end_before_start",
                "Thời gian kết thúc phải sau thời gian bắt đầu.",
            );
        } else if item.starts_at < event_start || item.ends_at > event_end {
            errs.push(
                &key("starts_at"),
                "outside_event_window",
                "Khung giờ phải nằm trong thời gian diễn ra sự kiện.",
            );
        }
        out.push(NewAgendaItem {
            starts_at: item.starts_at,
            ends_at: item.ends_at,
            title: item.title,
            description,
            speaker_name,
            room,
        });
    }
    errs.finish()?;
    Ok(out)
}

/// Admin read of an event's agenda (drafts included).
///
/// # Errors
/// `not_found`, `forbidden`, database errors.
pub async fn admin_agenda(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
) -> Result<Vec<AgendaItem>, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let guarded = lock_and_guard(&tx, actor, event_pid).await?;
    let items = AgendaItem::list_for_event(&tx, guarded.event.id).await?;
    tx.commit().await?;
    Ok(items)
}

/// Replace the whole agenda of a draft or published event.
///
/// # Errors
/// `not_found`, `forbidden`, `invalid_state_transition` (cancelled or completed event),
/// `validation_failed`, database errors.
pub async fn replace_agenda(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    items: Vec<AgendaItemInput>,
) -> Result<Vec<AgendaItem>, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let guarded = lock_and_guard(&tx, actor, event_pid).await?;
    if !matches!(guarded.status, EventStatus::Draft | EventStatus::Published) {
        return Err(transition(guarded.status, guarded.status.as_str()));
    }
    let items = validate_items(&guarded.event, items)?;
    let saved = AgendaItem::replace_for_event(&tx, guarded.event.id, items).await?;
    tx.commit().await?;
    let audience = if guarded.status == EventStatus::Draft {
        EventAudience::EventStaff {
            event_pid: guarded.event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        guarded.event.pid,
        format!("event:{}:schedule", guarded.event.pid),
        audience.clone(),
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        guarded.event.pid,
        format!("event:{}:detail", guarded.event.pid),
        audience,
    );
    Ok(saved)
}

/// Public read of an event's agenda. Drafts are `404`, like the public program.
///
/// # Errors
/// `not_found`, database errors.
pub async fn public_agenda(ctx: &AppContext, event_pid: &str) -> Result<Vec<AgendaItem>, AppError> {
    let pid = parse_pid(event_pid)?;
    let event = Model::find_by_pid(&ctx.db, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    if event.status_enum()? == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    Ok(AgendaItem::list_for_event(&ctx.db, event.id).await?)
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;

    fn event() -> Model {
        let start = Utc.with_ymd_and_hms(2026, 12, 4, 2, 0, 0).unwrap();
        Model {
            starts_at: start.fixed_offset(),
            ends_at: (start + Duration::hours(8)).fixed_offset(),
            ..test_event_model()
        }
    }

    fn test_event_model() -> Model {
        let now = Utc::now().fixed_offset();
        Model {
            id: 1,
            pid: uuid::Uuid::nil(),
            title: "Event".into(),
            description: "d".into(),
            starts_at: now,
            ends_at: now,
            timezone: "Asia/Ho_Chi_Minh".into(),
            location_type: "online".into(),
            venue_name: None,
            venue_address: None,
            online_url: None,
            capacity: 10,
            registered_count: 0,
            registration_closes_at: None,
            speaker_id: None,
            created_by: 1,
            status: "draft".into(),
            published_at: None,
            cancelled_at: None,
            cancellation_reason: None,
            completed_at: None,
            created_at: now,
            updated_at: now,
            speaker_applications_enabled: false,
            speaker_application_closes_at: None,
            speaker_materials_closes_at: None,
            max_speakers: None,
            approved_speaker_count: 0,
            schedule_revision: 0,
            venue_capacity_limit: 10,
            banner_version: 0,
            registration_opens_at: None,
            selection_criteria_note: None,
            finalized_at: None,
            finalized_by: None,
            finalize_reminder_sent_at: None,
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
        }
    }

    fn item(start_offset_min: i64, len_min: i64, title: &str) -> AgendaItemInput {
        let start = event().starts_at.to_utc() + Duration::minutes(start_offset_min);
        AgendaItemInput {
            starts_at: start,
            ends_at: start + Duration::minutes(len_min),
            title: title.into(),
            description: Some(String::new()),
            speaker_name: None,
            room: Some("Hall A".into()),
        }
    }

    #[test]
    fn accepts_items_inside_the_event_window_and_drops_empty_optionals() {
        let out = validate_items(
            &event(),
            vec![item(0, 30, "Check-in"), item(30, 15, "Opening")],
        )
        .expect("valid");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].description, None);
        assert_eq!(out[0].room.as_deref(), Some("Hall A"));
    }

    #[test]
    fn rejects_bad_rows_with_indexed_field_keys() {
        let err = validate_items(
            &event(),
            vec![item(0, 30, "Ok"), item(10, -5, ""), item(-60, 30, "Early")],
        )
        .expect_err("invalid");
        let AppError::ValidationFailed(body) = err else {
            panic!("expected validation_failed");
        };
        assert!(body.get("items.1.title").is_some());
        assert!(body.get("items.1.ends_at").is_some());
        assert!(body.get("items.2.starts_at").is_some());
        assert!(body.get("items.0.title").is_none());
    }

    #[test]
    fn rejects_more_than_the_item_limit() {
        let items = (0..=MAX_ITEMS_PER_EVENT)
            .map(|_| item(0, 5, "Slot"))
            .collect();
        assert!(validate_items(&event(), items).is_err());
    }
}
