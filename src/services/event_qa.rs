//! Live event & session Q&A service (`Finding 32`).

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveValue::Set, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter, QuerySelect,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        _entities::{event_check_ins, event_participations, events, speaker_submissions, users},
        admin_audit_logs::{AuditPayload, Model as AdminAuditModel},
        event_question_upvotes as upvote_model,
        event_questions::{self as qa_model, QuestionStatus, BODY_MAX_LEN, BODY_MIN_LEN},
        event_staff_assignments,
        events::EventStatus,
    },
    services::{
        badges, begin_locking_tx,
        realtime::{self, EventAudience, RealtimeModule},
    },
    settings::AppSettings,
    views::{
        common::rfc3339,
        event_qa::{
            EventQuestionView, QuestionAuthorView, QuestionSessionBriefView,
            QuestionUpvoteResponseView,
        },
    },
};

#[derive(Debug, Clone)]
pub struct CreateQuestionInput {
    pub body: String,
    pub is_anonymous: bool,
    pub submission_id: Option<Uuid>,
}

#[derive(Debug, Clone, Default)]
pub struct ModerateQuestionInput {
    pub is_pinned: Option<bool>,
    pub status: Option<String>,
}

async fn viewer_can_manage_event(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_id: i64,
) -> Result<bool, AppError> {
    let Some(actor) = viewer else {
        return Ok(false);
    };
    if actor.status != AccountStatus::Active {
        return Ok(false);
    }
    if actor.role == Role::Admin {
        return Ok(true);
    }
    let user_row = users::Entity::find_by_id(actor.id).one(&ctx.db).await?;
    if user_row.is_none_or(|u| u.email_verified_at.is_none()) {
        return Ok(false);
    }
    let role = event_staff_assignments::Model::verify_active_eligible_role(
        &ctx.db,
        event_id,
        actor.id,
        EventStaffRole::CoOrganizer,
    )
    .await?;
    Ok(role.is_some())
}

async fn hydrate_questions<C: sea_orm::ConnectionTrait>(
    db: &C,
    event_pid: Uuid,
    viewer_id: Option<i64>,
    can_manage: bool,
    rows: Vec<qa_model::Model>,
) -> Result<Vec<EventQuestionView>, AppError> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }

    let mut author_ids: Vec<i64> = rows.iter().map(|q| q.author_user_id).collect();
    author_ids.sort_unstable();
    author_ids.dedup();
    let users_map: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(author_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let mut sub_ids: Vec<i64> = rows.iter().filter_map(|q| q.submission_id).collect();
    sub_ids.sort_unstable();
    sub_ids.dedup();
    let subs_map: HashMap<i64, speaker_submissions::Model> = if sub_ids.is_empty() {
        HashMap::new()
    } else {
        speaker_submissions::Entity::find()
            .filter(speaker_submissions::Column::Id.is_in(sub_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|s| (s.id, s))
            .collect()
    };

    let q_ids: Vec<i64> = rows.iter().map(|q| q.id).collect();
    let upvoted_set = match viewer_id {
        Some(uid) => upvote_model::Model::upvoted_ids_for_user(db, uid, &q_ids).await?,
        None => std::collections::HashSet::new(),
    };

    let mut out = Vec::with_capacity(rows.len());
    for q in rows {
        let is_author = viewer_id == Some(q.author_user_id);
        let author = if q.is_anonymous && !can_manage && !is_author {
            QuestionAuthorView {
                id: None,
                name: "Anonymous".to_string(),
            }
        } else {
            let u = users_map.get(&q.author_user_id);
            QuestionAuthorView {
                id: u.map(|x| x.pid),
                name: u.map_or_else(|| "Member".to_string(), |x| x.name.clone()),
            }
        };
        let session =
            q.submission_id
                .and_then(|sid| subs_map.get(&sid))
                .map(|s| QuestionSessionBriefView {
                    id: s.pid,
                    title: s.topic_title.clone(),
                });
        out.push(EventQuestionView {
            id: q.pid,
            event_id: event_pid,
            session,
            body: q.body,
            is_anonymous: q.is_anonymous,
            status: q.status,
            is_pinned: q.is_pinned,
            upvote_count: q.upvote_count,
            viewer_has_upvoted: upvoted_set.contains(&q.id),
            is_author,
            author,
            answered_at: q.answered_at.map(rfc3339),
            created_at: rfc3339(q.created_at),
            updated_at: rfc3339(q.updated_at),
        });
    }
    Ok(out)
}

/// List Q&A questions for an event (`GET /api/v1/events/{id}/questions`).
pub async fn list_for_event(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid_raw: &str,
    submission_pid: Option<Uuid>,
    include_hidden: bool,
) -> Result<(events::Model, Vec<EventQuestionView>), AppError> {
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let event = crate::models::events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let can_manage = viewer_can_manage_event(ctx, viewer, event.id).await?;
    if event.status_enum()? == EventStatus::Draft && !can_manage {
        return Err(AppError::NotFound);
    }

    let sub_id = if let Some(spid) = submission_pid {
        let sub = crate::models::speaker_submissions::Model::find_by_pid(&ctx.db, spid)
            .await?
            .ok_or(AppError::NotFound)?;
        let part = event_participations::Entity::find_by_id(sub.participation_id)
            .one(&ctx.db)
            .await?
            .ok_or(AppError::NotFound)?;
        if part.event_id != event.id {
            return Err(AppError::NotFound);
        }
        Some(sub.id)
    } else {
        None
    };

    let viewer_id = viewer.map(|a| a.id);
    let rows = qa_model::Model::list_for_event(
        &ctx.db,
        event.id,
        sub_id,
        viewer_id,
        can_manage,
        include_hidden,
    )
    .await?;
    let views = hydrate_questions(&ctx.db, event.pid, viewer_id, can_manage, rows).await?;
    Ok((event, views))
}

/// Submit a Q&A question (`POST /api/v1/events/{id}/questions`).
pub async fn create_question(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    input: CreateQuestionInput,
) -> Result<EventQuestionView, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let body_clean = input.body.trim().to_string();
    let body_len = body_clean.chars().count();
    if !(BODY_MIN_LEN..=BODY_MAX_LEN).contains(&body_len) {
        return Err(AppError::validation(
            "body",
            "length",
            "Question must be between 5 and 1,000 characters.",
        ));
    }

    let settings = AppSettings::get(ctx)?;
    let max_per_user = settings.live_interaction.qa_max_per_event_user;
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = crate::models::events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;

    let caller = users::Entity::find_by_id(actor.id)
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if caller.account_status()? != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if caller.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => return Err(AppError::QaDisabled),
        EventStatus::Published => {}
    }
    if !event.qa_enabled {
        return Err(AppError::QaDisabled);
    }
    // Questions are a live interaction: they open with check-in and close when the event ends.
    event.ensure_live_interaction_open(Utc::now())?;

    if event.qa_require_check_in && actor.role != Role::Admin {
        let checked_in = event_check_ins::Entity::find()
            .filter(event_check_ins::Column::EventId.eq(event.id))
            .filter(event_check_ins::Column::UserId.eq(actor.id))
            .one(&tx)
            .await?
            .is_some();
        let is_speaker_or_co = event_participations::Entity::find()
            .filter(event_participations::Column::EventId.eq(event.id))
            .filter(event_participations::Column::UserId.eq(actor.id))
            .filter(event_participations::Column::Status.eq("approved"))
            .filter(
                event_participations::Column::ParticipationType.is_in(["speaker", "co_speaker"]),
            )
            .one(&tx)
            .await?
            .is_some();
        if !checked_in && !is_speaker_or_co {
            return Err(AppError::QaCheckInRequired);
        }
    }

    let count = qa_model::Model::count_by_user_for_event(&tx, event.id, actor.id).await?;
    if count >= max_per_user {
        return Err(AppError::QuestionLimitReached {
            limit: max_per_user,
        });
    }

    let submission_id = if let Some(spid) = input.submission_id {
        let sub = crate::models::speaker_submissions::Model::find_by_pid(&tx, spid)
            .await?
            .ok_or(AppError::NotFound)?;
        let part = event_participations::Entity::find_by_id(sub.participation_id)
            .one(&tx)
            .await?
            .ok_or(AppError::NotFound)?;
        if part.event_id != event.id || part.status != "approved" {
            return Err(AppError::NotFound);
        }
        Some(sub.id)
    } else {
        None
    };

    let now = Utc::now().fixed_offset();
    let am = qa_model::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        submission_id: Set(submission_id),
        author_user_id: Set(actor.id),
        body: Set(body_clean),
        is_anonymous: Set(input.is_anonymous),
        status: Set(QuestionStatus::Open.as_str().to_string()),
        is_pinned: Set(false),
        upvote_count: Set(0),
        answered_at: Set(None),
        answered_by: Set(None),
        moderated_by: Set(None),
        moderated_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    };
    let created = sea_orm::ActiveModelTrait::insert(am, &tx).await?;
    let audience = if created.status == QuestionStatus::PendingModeration.as_str() {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    tx.commit().await?;

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:qa", event.pid),
        audience,
    );

    badges::try_reconcile_best_effort(&ctx.db, actor.id, Some(event.id)).await;

    let views = hydrate_questions(&ctx.db, event.pid, Some(actor.id), false, vec![created]).await?;
    views.into_iter().next().ok_or(AppError::QuestionNotFound)
}

/// Toggle caller's upvote on a Q&A question (`POST /api/v1/events/{id}/questions/{qid}/upvote`).
pub async fn toggle_upvote(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    question_pid_raw: &str,
) -> Result<QuestionUpvoteResponseView, AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }

    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let q_pid = Uuid::parse_str(question_pid_raw.trim()).map_err(|_| AppError::QuestionNotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => return Err(AppError::QaDisabled),
        EventStatus::Published => {}
    }
    if !event.qa_enabled {
        return Err(AppError::QaDisabled);
    }
    event.ensure_live_interaction_open(Utc::now())?;

    let q = qa_model::Model::find_by_pid_for_update(&tx, q_pid)
        .await?
        .ok_or(AppError::QuestionNotFound)?;
    if q.event_id != event.id || q.status == QuestionStatus::Hidden.as_str() {
        return Err(AppError::QuestionNotFound);
    }

    let already = upvote_model::Model::exists_for_user(&tx, q.id, actor.id).await?;
    let (updated, viewer_has_upvoted) = if already {
        upvote_model::Model::delete_in_tx(&tx, q.id, actor.id).await?;
        let u = qa_model::Model::adjust_upvote_count_in_tx(&tx, q, -1).await?;
        (u, false)
    } else {
        upvote_model::Model::insert_in_tx(&tx, q.id, actor.id).await?;
        let u = qa_model::Model::adjust_upvote_count_in_tx(&tx, q, 1).await?;
        (u, true)
    };
    tx.commit().await?;

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:qa", event.pid),
        EventAudience::Public,
    );

    Ok(QuestionUpvoteResponseView {
        id: updated.pid,
        upvote_count: updated.upvote_count,
        viewer_has_upvoted,
    })
}

/// Admin moderation of a Q&A question (`PATCH /api/v1/admin/events/{id}/questions/{qid}`).
pub async fn admin_moderate(
    ctx: &AppContext,
    actor: &Actor,
    event_pid_raw: &str,
    question_pid_raw: &str,
    input: ModerateQuestionInput,
) -> Result<EventQuestionView, AppError> {
    if !policies::can_manage_events(actor.role, actor.status) {
        return Err(AppError::Forbidden);
    }
    let event_pid = Uuid::parse_str(event_pid_raw.trim()).map_err(|_| AppError::NotFound)?;
    let q_pid = Uuid::parse_str(question_pid_raw.trim()).map_err(|_| AppError::QuestionNotFound)?;

    let next_status = input
        .status
        .as_deref()
        .map(str::parse::<QuestionStatus>)
        .transpose()?;
    if matches!(next_status, Some(QuestionStatus::PendingModeration)) {
        return Err(AppError::validation(
            "status",
            "invalid_status",
            "Question status must be open, answered, or hidden.",
        ));
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = crate::models::events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let q = qa_model::Model::find_by_pid_for_update(&tx, q_pid)
        .await?
        .ok_or(AppError::QuestionNotFound)?;
    if q.event_id != event.id {
        return Err(AppError::QuestionNotFound);
    }

    let q_pid_val = q.pid;
    let previous_status = q.status.clone();
    let previous_answered_by = q.answered_by;
    let now = Utc::now().fixed_offset();
    let mut operation: &'static str = "moderated";
    let mut am = q.into_active_model();

    if let Some(pinned) = input.is_pinned {
        am.is_pinned = Set(pinned);
        operation = if pinned { "pinned" } else { "unpinned" };
    }
    if let Some(status) = next_status {
        am.status = Set(status.as_str().to_string());
        match status {
            QuestionStatus::Answered => {
                am.answered_at = Set(Some(now));
                am.answered_by = Set(Some(actor.id));
                operation = "answered";
            }
            QuestionStatus::Open => {
                am.answered_at = Set(None);
                am.answered_by = Set(None);
                operation = "reopened";
            }
            QuestionStatus::Hidden => {
                am.answered_at = Set(None);
                am.answered_by = Set(None);
                operation = "hidden";
            }
            QuestionStatus::PendingModeration => {}
        }
    }
    am.moderated_by = Set(Some(actor.id));
    am.moderated_at = Set(Some(now));
    am.updated_at = Set(now);
    let updated = sea_orm::ActiveModelTrait::update(am, &tx).await?;

    AdminAuditModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::QaModerated {
            question_pid: q_pid_val,
            operation,
        },
    )
    .await?;
    // Points for answered questions on completed events (ADR-057). A repeated `answered` sets
    // `answered_by` again, which can make the question self-verified.
    let contribution_changes = if event.status == "completed"
        && (updated.status != previous_status || updated.answered_by != previous_answered_by)
    {
        crate::services::contributions::hooks::on_question_changed(
            &tx,
            event.id,
            updated.author_user_id,
        )
        .await?
    } else {
        crate::services::contributions::ContributionChangeSet::default()
    };
    tx.commit().await?;
    crate::services::contributions::realtime::publish_changes(ctx, &contribution_changes);

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:qa", event.pid),
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);

    let views = hydrate_questions(&ctx.db, event.pid, Some(actor.id), true, vec![updated]).await?;
    views.into_iter().next().ok_or(AppError::QuestionNotFound)
}
