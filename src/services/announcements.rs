//! Organizer event announcements and participant broadcast feed (`API-107..109`, Finding 15).
//!
//! Global lock order (`docs/SYSTEM_DESIGN.md` §5.6):
//! `events FOR UPDATE` -> `users FOR SHARE` (`actor.id`) -> `event_announcements` / `outbox_events`.

use std::str::FromStr;

use loco_rs::{app::AppContext, controller::views::pagination::PagerMeta};
use sea_orm::{ConnectionTrait, DbBackend, Statement};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    extractors::valid_json::{clean_multi_line, clean_single_line},
    models::{
        event_announcements::{
            self, AnnouncementAudience, AnnouncementWithAuthor, RateLimitCheck, BODY_MAX_LEN,
            BODY_MIN_LEN, SUBJECT_MAX_LEN, SUBJECT_MIN_LEN,
        },
        events::{self, EventStatus},
    },
    services::{
        begin_locking_tx, outbox,
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AnnouncementSettings,
    views::{
        announcements::{AdminAnnouncementView, ParticipantAnnouncementView},
        common::ListResponse,
    },
};

fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn pg_stmt(sql: &str, values: Vec<sea_orm::Value>) -> Statement {
    Statement::from_sql_and_values(DbBackend::Postgres, sql, values)
}

fn validate_create_inputs(
    audience_raw: &str,
    subject_raw: &str,
    body_raw: &str,
) -> Result<(AnnouncementAudience, String, String), AppError> {
    let audience = audience_raw.trim().parse::<AnnouncementAudience>().map_err(|()| {
        AppError::validation(
            "audience",
            "invalid_audience",
            "Đối tượng nhận thông báo phải là all_confirmed, confirmed_attendees hoặc approved_speakers.",
        )
    })?;

    let subject = clean_single_line(subject_raw)
        .map_err(|msg| AppError::validation("subject", "invalid_format", msg))?;
    let subject_len = subject.chars().count();
    if !(SUBJECT_MIN_LEN..=SUBJECT_MAX_LEN).contains(&subject_len) {
        return Err(AppError::validation(
            "subject",
            "invalid_length",
            "Tiêu đề thông báo phải có từ 3 đến 160 ký tự.",
        ));
    }

    let body = clean_multi_line(body_raw)
        .map_err(|msg| AppError::validation("body_markdown", "invalid_format", msg))?;
    let body_len = body.chars().count();
    if !(BODY_MIN_LEN..=BODY_MAX_LEN).contains(&body_len) {
        return Err(AppError::validation(
            "body_markdown",
            "invalid_length",
            "Nội dung thông báo phải có từ 10 đến 10.000 ký tự.",
        ));
    }

    Ok((audience, subject, body))
}

/// Lock the acting user row `FOR SHARE` and verify active admin permission.
async fn lock_active_admin_for_share<C: ConnectionTrait>(
    tx: &C,
    actor_id: i64,
) -> Result<(Uuid, String), AppError> {
    let row = tx
        .query_one_raw(pg_stmt(
            "SELECT pid, name, role, status FROM users WHERE id = $1::bigint FOR SHARE",
            vec![actor_id.into()],
        ))
        .await?
        .ok_or(AppError::Forbidden)?;

    let role_str: String = row.try_get("", "role")?;
    let status_str: String = row.try_get("", "status")?;
    let role = Role::from_str(&role_str).map_err(|_| AppError::Forbidden)?;
    let status = AccountStatus::from_str(&status_str).map_err(|_| AppError::Forbidden)?;
    if !policies::can_manage_events(role, status) {
        return Err(AppError::Forbidden);
    }

    let author_pid: Uuid = row.try_get("", "pid")?;
    let author_name: String = row.try_get("", "name")?;
    Ok((author_pid, author_name))
}

/// `POST /api/v1/admin/events/{event_id}/announcements` (`API-107`).
pub async fn create(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_str: &str,
    audience_raw: &str,
    subject_raw: &str,
    body_raw: &str,
    send_email: bool,
) -> Result<AdminAnnouncementView, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let (audience, subject, body_markdown) =
        validate_create_inputs(audience_raw, subject_raw, body_raw)?;
    let event_pid = parse_pid(event_pid_str)?;
    let settings = AnnouncementSettings::from_ctx(ctx);

    let tx = begin_locking_tx(&ctx.db).await?;

    // Strict global lock order: events FOR UPDATE -> users FOR SHARE (actor.id) -> leaf inserts.
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let (author_pid, author_name) = lock_active_admin_for_share(&tx, actor.id).await?;

    if !settings.enabled {
        return Err(AppError::AnnouncementUnavailable {
            reason: "feature_disabled",
        });
    }

    match event.status_enum()? {
        EventStatus::Published | EventStatus::Completed => {}
        EventStatus::Cancelled => {
            return Err(AppError::AnnouncementUnavailable {
                reason: "event_cancelled",
            });
        }
        EventStatus::Draft => {
            return Err(AppError::AnnouncementUnavailable {
                reason: "event_not_published",
            });
        }
    }

    match event_announcements::Model::check_rate_limit_in_tx(&tx, event.id, &settings).await? {
        RateLimitCheck::Allowed => {}
        RateLimitCheck::WindowCapExceeded {
            retry_after_seconds,
        } => {
            return Err(AppError::AnnouncementRateLimited {
                reason: "window_cap",
                limit: settings.max_per_event_24h,
                window_seconds: 86_400,
                retry_after_seconds,
            });
        }
        RateLimitCheck::CooldownExceeded {
            retry_after_seconds,
        } => {
            return Err(AppError::AnnouncementRateLimited {
                reason: "cooldown",
                limit: settings.max_per_event_24h,
                window_seconds: settings.min_interval_seconds,
                retry_after_seconds,
            });
        }
    }

    let (ann, outbox_id_opt) = event_announcements::Model::insert_with_outbox_in_tx(
        &tx,
        event.id,
        actor.id,
        audience,
        &subject,
        &body_markdown,
        send_email,
    )
    .await?;

    tx.commit().await?;

    if let Some(outbox_id) = outbox_id_opt {
        outbox::enqueue_after_commit(ctx, outbox_id).await;
    }

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::Announcements,
        event.pid,
        format!("event:{}:announcements", event.pid),
        EventAudience::EventParticipants {
            event_pid: event.pid,
        },
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:detail", event.pid),
        EventAudience::EventParticipants {
            event_pid: event.pid,
        },
    );

    let counts = if ann.email_dispatched {
        let map = event_announcements::Model::status_counts_for_announcements(
            &ctx.db,
            event.id,
            &[ann.id],
        )
        .await?;
        map.get(&ann.id).copied()
    } else {
        None
    };

    Ok(AdminAnnouncementView::from_row(
        event.pid,
        AnnouncementWithAuthor {
            announcement: ann,
            author_pid,
            author_name,
        },
        counts,
    ))
}

/// `GET /api/v1/admin/events/{event_id}/announcements` (`API-108`).
pub async fn admin_list(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_str: &str,
    page: u64,
    page_size: u64,
) -> Result<ListResponse<AdminAnnouncementView>, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let event_pid = parse_pid(event_pid_str)?;
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let paged =
        event_announcements::Model::list_for_event_page(&ctx.db, event.id, None, page, page_size)
            .await?;

    let dispatched_ids: Vec<i64> = paged
        .items
        .iter()
        .filter(|row| row.announcement.email_dispatched)
        .map(|row| row.announcement.id)
        .collect();
    let counts_map = event_announcements::Model::status_counts_for_announcements(
        &ctx.db,
        event.id,
        &dispatched_ids,
    )
    .await?;

    let data = paged
        .items
        .into_iter()
        .map(|row| {
            let counts = counts_map.get(&row.announcement.id).copied();
            AdminAnnouncementView::from_row(event.pid, row, counts)
        })
        .collect();

    let total_pages = if paged.total_items == 0 {
        0
    } else {
        paged.total_items.div_ceil(paged.page_size)
    };

    Ok(ListResponse {
        data,
        meta: PagerMeta {
            page: paged.page,
            page_size: paged.page_size,
            total_pages,
            total_items: paged.total_items,
        },
    })
}

/// `GET /api/v1/events/{event_id}/announcements` (`API-109`).
pub async fn participant_list(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_str: &str,
    page: u64,
    page_size: u64,
) -> Result<ListResponse<ParticipantAnnouncementView>, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::AnnouncementIneligible);
    }
    let event_pid = parse_pid(event_pid_str)?;
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;

    if event_status == EventStatus::Draft && actor.role != Role::Admin {
        return Err(AppError::NotFound);
    }

    let part_row = ctx
        .db
        .query_one_raw(pg_stmt(
            r"SELECT participation_type, status
FROM event_participations
WHERE event_id = $1::bigint AND user_id = $2::bigint
LIMIT 1",
            vec![event.id.into(), actor.id.into()],
        ))
        .await?;

    let viewer_participation = part_row
        .map(|r| {
            Ok::<_, sea_orm::DbErr>((
                r.try_get::<String>("", "participation_type")?,
                r.try_get::<String>("", "status")?,
            ))
        })
        .transpose()?;

    let Some(allowed_audiences) = policies::viewer_announcement_audiences(
        actor,
        event_status,
        viewer_participation
            .as_ref()
            .map(|(t, s)| (t.as_str(), s.as_str())),
    ) else {
        return Err(AppError::AnnouncementIneligible);
    };

    let paged = event_announcements::Model::list_for_event_page(
        &ctx.db,
        event.id,
        Some(allowed_audiences),
        page,
        page_size,
    )
    .await?;

    let data = paged
        .items
        .into_iter()
        .map(|row| ParticipantAnnouncementView::from_row(event.pid, row))
        .collect();

    let total_pages = if paged.total_items == 0 {
        0
    } else {
        paged.total_items.div_ceil(paged.page_size)
    };

    Ok(ListResponse {
        data,
        meta: PagerMeta {
            page: paged.page,
            page_size: paged.page_size,
            total_pages,
            total_items: paged.total_items,
        },
    })
}
