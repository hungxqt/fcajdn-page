//! Live Polls & Mini-Quizzes service (`P2-F01`).
//!
//! Global lock ordering inside mutating transactions:
//! `events` -> `event_polls` -> `event_poll_options` / `event_poll_vote_submissions` ->
//! `event_poll_vote_selections` -> `event_staff_assignments` -> `users` -> `admin_audit_logs`.
//!
//! Note on voting locks: `cast_vote` acquires `FOR UPDATE` on `event_polls` (rather than
//! `FOR SHARE`) so concurrent voters on the same poll never hit a Postgres
//! `SHARE -> EXCLUSIVE` lock-upgrade deadlock when updating `state_version` at transaction end.

use std::{
    collections::{BTreeSet, HashMap},
    str::FromStr,
};

use axum::http::{header::IF_NONE_MATCH, HeaderMap};
use chrono::Utc;
use loco_rs::app::AppContext;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseTransaction,
    DbBackend, EntityTrait, FromQueryResult, IntoActiveModel, QueryFilter, QuerySelect, Statement,
    Value,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole, Role},
    errors::AppError,
    models::{
        _entities::{event_participations, speaker_submissions},
        admin_audit_logs::{AuditPayload, Model as AuditModel},
        event_poll_options::Model as OptionModel,
        event_poll_vote_selections::Model as SelectionModel,
        event_poll_vote_submissions::Model as SubmissionModel,
        event_polls::{
            self, is_quiz_selection_correct, resolve_selection_bounds, validate_poll_description,
            validate_poll_display_order, validate_poll_explanation, validate_poll_options,
            validate_poll_question, Model as PollModel, PollEligibilityMode, PollKind,
            PollResultsVisibility, PollStatus, MAX_POLLS_PER_EVENT,
        },
        event_staff_assignments,
        events::{self, EventStatus},
        users,
    },
    services::{
        begin_locking_tx, event_staff,
        realtime::{self, EventAudience, RealtimeModule},
    },
    views::{
        common::rfc3339,
        event_polls::{
            AdminEventPollOptionView, AdminEventPollView, AdminEventPollsAnalyticsSummaryView,
            AdminEventPollsOverviewView, CastPollVoteResponseView, CreateEventPollParams,
            EventPollsListView, PollIdentifiedVoterView, PollVotersListView,
            PublicEventPollOptionView, PublicEventPollView, UpdateEventPollParams,
        },
    },
};

pub const ACTIVE_POLL_INTERVAL_MS: u32 = 4_000;
pub const IDLE_POLL_INTERVAL_MS: u32 = 20_000;
pub const PRESENTER_POLL_INTERVAL_MS: u32 = 3_000;
pub const MAX_OPEN_POLLS_PER_EVENT: usize = 10;
pub const DEFAULT_VOTERS_PAGE_SIZE: i64 = 50;
pub const MAX_VOTERS_PAGE_SIZE: i64 = 100;

/// Conditional read result supporting `304 Not Modified`.
#[derive(Debug, Clone)]
pub enum PollConditionalFetch<T> {
    NotModified { etag: String },
    Ok { etag: String, payload: T },
}

#[derive(Debug, Clone, Copy, Default)]
struct ViewerEligibilityFlags {
    user_id: i64,
    is_active: bool,
    email_verified: bool,
    is_confirmed: bool,
    is_checked_in: bool,
    is_staff_or_admin: bool,
}

impl ViewerEligibilityFlags {
    #[must_use]
    const fn to_etag_mask(self) -> u8 {
        let mut mask = 0_u8;
        if self.is_active {
            mask |= 1;
        }
        if self.email_verified {
            mask |= 1 << 1;
        }
        if self.is_confirmed {
            mask |= 1 << 2;
        }
        if self.is_checked_in {
            mask |= 1 << 3;
        }
        if self.is_staff_or_admin {
            mask |= 1 << 4;
        }
        mask
    }
}

#[derive(Debug, Clone, FromQueryResult)]
struct ViewerEligibilityRow {
    is_active: bool,
    email_verified: bool,
    is_confirmed: bool,
    is_checked_in: bool,
    is_staff_or_admin: bool,
}

#[derive(Debug, Clone, FromQueryResult)]
struct SubmissionTitleRow {
    id: i64,
    pid: Uuid,
    topic_title: String,
}

#[allow(clippy::cast_precision_loss)]
fn round_pct(numerator: i64, denominator: i64) -> f64 {
    if denominator <= 0 {
        return 0.0;
    }
    let ratio = (numerator as f64 / denominator as f64) * 100.0;
    (ratio * 10.0).round() / 10.0
}

fn strip_weak_prefix(tag: &str) -> &str {
    tag.strip_prefix("W/")
        .or_else(|| tag.strip_prefix("w/"))
        .unwrap_or(tag)
}

/// Match an `If-None-Match` HTTP header against a computed weak ETag.
#[must_use]
pub fn etag_matches_header(if_none_match: &str, current_etag: &str) -> bool {
    let target = strip_weak_prefix(current_etag.trim());
    for candidate in if_none_match.split(',') {
        let trimmed = candidate.trim();
        if trimmed == "*" {
            return true;
        }
        if !trimmed.is_empty() && strip_weak_prefix(trimmed) == target {
            return true;
        }
    }
    false
}

fn request_matches_etag(headers: &HeaderMap, current_etag: &str) -> bool {
    headers
        .get(IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|raw| etag_matches_header(raw, current_etag))
}

#[derive(Debug, Clone)]
pub struct EtagPollTuple<'a> {
    pub id: i64,
    pub state_version: i64,
    pub status: &'a str,
    pub answer_revealed_at_micros: Option<i64>,
    pub viewer_vote_version: i32,
}

/// Deterministic SHA-256 prefix weak ETag over event, viewer identity/eligibility, and poll versions.
#[must_use]
pub fn compute_poll_list_etag(
    event_id: i64,
    event_status: &str,
    viewer_id_or_0: i64,
    viewer_flags_mask: u8,
    viewer_is_organizer: bool,
    tuples: &[EtagPollTuple<'_>],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"fcaj-live-polls-etag-v1:");
    hasher.update(event_id.to_be_bytes());
    hasher.update(event_status.as_bytes());
    hasher.update([0u8]);
    hasher.update(viewer_id_or_0.to_be_bytes());
    hasher.update([viewer_flags_mask, u8::from(viewer_is_organizer)]);
    hasher.update((tuples.len() as u64).to_be_bytes());
    for t in tuples {
        hasher.update(t.id.to_be_bytes());
        hasher.update(t.state_version.to_be_bytes());
        hasher.update(t.status.as_bytes());
        hasher.update([0u8]);
        hasher.update(t.answer_revealed_at_micros.unwrap_or(-1).to_be_bytes());
        hasher.update(t.viewer_vote_version.to_be_bytes());
    }
    let digest = hasher.finalize();
    format!("W/\"{}\"", &hex::encode(digest)[..24])
}

async fn load_viewer_eligibility<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    actor: &Actor,
) -> Result<ViewerEligibilityFlags, AppError> {
    let row = ViewerEligibilityRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT
           u.status = 'active' AS is_active,
           u.email_verified_at IS NOT NULL AS email_verified,
           (
             EXISTS (
               SELECT 1 FROM event_participations ep
                WHERE ep.event_id = $1
                  AND ep.user_id = $2
                  AND ((ep.participation_type = 'attendee' AND ep.status = 'registered')
                    OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved'))
             )
             OR (u.role = 'admin' AND u.status = 'active')
             OR EXISTS (
               SELECT 1 FROM event_staff_assignments esa
                WHERE esa.event_id = $1 AND esa.user_id = $2 AND esa.status = 'active'
             )
           ) AS is_confirmed,
           (
             EXISTS (
               SELECT 1 FROM event_check_ins ci
                WHERE ci.event_id = $1 AND ci.user_id = $2
             )
             OR (u.role = 'admin' AND u.status = 'active')
             OR EXISTS (
               SELECT 1 FROM event_staff_assignments esa
                WHERE esa.event_id = $1 AND esa.user_id = $2 AND esa.status = 'active'
             )
           ) AS is_checked_in,
           (
             (u.role = 'admin' AND u.status = 'active')
             OR EXISTS (
               SELECT 1 FROM event_staff_assignments esa
                WHERE esa.event_id = $1
                  AND esa.user_id = $2
                  AND esa.status = 'active'
                  AND u.email_verified_at IS NOT NULL
             )
           ) AS is_staff_or_admin
         FROM users u
        WHERE u.id = $2",
        vec![event_id.into(), actor.id.into()],
    ))
    .one(db)
    .await?;

    Ok(match row {
        Some(r) => ViewerEligibilityFlags {
            user_id: actor.id,
            is_active: r.is_active,
            email_verified: r.email_verified,
            is_confirmed: r.is_confirmed,
            is_checked_in: r.is_checked_in,
            is_staff_or_admin: r.is_staff_or_admin,
        },
        None => ViewerEligibilityFlags::default(),
    })
}

async fn viewer_can_manage_event<C: ConnectionTrait>(
    db: &C,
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
    let Some(user) = users::Entity::find_by_id(actor.id).one(db).await? else {
        return Ok(false);
    };
    let staff_role = event_staff_assignments::Model::verify_active_eligible_role(
        db,
        event_id,
        actor.id,
        EventStaffRole::CoOrganizer,
    )
    .await?;
    Ok(policies::can_manage_event_polls(
        actor,
        user.email_verified_at.is_some(),
        staff_role,
    ))
}

async fn authorize_organizer_in_tx(
    tx: &DatabaseTransaction,
    event_pid: Uuid,
    actor: &Actor,
    actor_token_version: i32,
) -> Result<events::Model, AppError> {
    let event = events::Model::find_by_pid_for_update(tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if actor.role != Role::Admin && event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event_status, actor).await?;
    let locked_users = users::Model::find_by_ids_for_share(tx, &[actor.id]).await?;
    let caller_row = locked_users
        .into_iter()
        .find(|u| u.id == actor.id)
        .ok_or(AppError::Unauthorized)?;
    if caller_row.token_version != actor_token_version {
        return Err(AppError::Unauthorized);
    }
    match caller_row.account_status()? {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
    }
    let fresh_caller = Actor {
        id: caller_row.id,
        pid: caller_row.pid,
        role: caller_row.role()?,
        status: caller_row.account_status()?,
    };
    if !policies::can_manage_event_polls(
        &fresh_caller,
        caller_row.email_verified_at.is_some(),
        staff_role,
    ) {
        return Err(AppError::Forbidden);
    }
    Ok(event)
}

async fn authorize_organizer_readonly<C: ConnectionTrait>(
    db: &C,
    event_pid: Uuid,
    actor: &Actor,
) -> Result<events::Model, AppError> {
    let event = events::Model::find_by_pid(db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    if actor.role != Role::Admin && event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }
    let Some(user_row) = users::Entity::find_by_id(actor.id).one(db).await? else {
        return Err(AppError::Unauthorized);
    };
    match user_row.account_status()? {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
    }
    let staff_role = if actor.role == Role::Admin {
        None
    } else {
        event_staff_assignments::Model::verify_active_eligible_role(
            db,
            event.id,
            actor.id,
            EventStaffRole::CoOrganizer,
        )
        .await?
    };
    if !policies::can_manage_event_polls(actor, user_row.email_verified_at.is_some(), staff_role) {
        return Err(AppError::Forbidden);
    }
    Ok(event)
}

async fn resolve_approved_submission_id<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    submission_pid: Uuid,
) -> Result<i64, AppError> {
    let sub = crate::models::speaker_submissions::Model::find_by_pid(db, submission_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(db)
        .await?
        .ok_or(AppError::NotFound)?;
    if part.event_id != event_id {
        return Err(AppError::NotFound);
    }
    if part.participation_type != "speaker" || part.status != "approved" {
        return Err(AppError::SubmissionNotApproved);
    }
    Ok(sub.id)
}

async fn load_session_briefs<C: ConnectionTrait>(
    db: &C,
    polls: &[PollModel],
) -> Result<HashMap<i64, SubmissionTitleRow>, AppError> {
    let mut sub_ids: Vec<i64> = polls.iter().filter_map(|p| p.submission_id).collect();
    sub_ids.sort_unstable();
    sub_ids.dedup();
    if sub_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows = SubmissionTitleRow::find_by_statement(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "SELECT id, pid, topic_title FROM speaker_submissions WHERE id = ANY($1::bigint[])",
        vec![Value::from(sub_ids)],
    ))
    .all(db)
    .await?;
    let _ = speaker_submissions::Entity;
    Ok(rows.into_iter().map(|r| (r.id, r)).collect())
}

#[must_use]
fn compute_viewer_vote_gate(
    event_status: EventStatus,
    poll_status: PollStatus,
    eligibility_mode: PollEligibilityMode,
    allow_vote_change: bool,
    is_revealed: bool,
    has_voted: bool,
    viewer: Option<ViewerEligibilityFlags>,
) -> (bool, Option<String>) {
    if poll_status != PollStatus::Open || event_status != EventStatus::Published {
        return (false, Some("poll_closed".to_string()));
    }
    let Some(v) = viewer else {
        return (false, Some("sign_in_required".to_string()));
    };
    if !v.is_active || !v.email_verified {
        return (false, Some("email_not_verified".to_string()));
    }
    if has_voted && (!allow_vote_change || is_revealed) {
        return (false, Some("already_voted".to_string()));
    }
    match eligibility_mode {
        PollEligibilityMode::Authenticated => (true, None),
        PollEligibilityMode::ConfirmedParticipants => {
            if v.is_confirmed || v.is_staff_or_admin {
                (true, None)
            } else {
                (false, Some("registration_required".to_string()))
            }
        }
        PollEligibilityMode::CheckedInOnly => {
            if v.is_checked_in || v.is_staff_or_admin {
                (true, None)
            } else {
                (false, Some("check_in_required".to_string()))
            }
        }
    }
}

#[must_use]
pub fn compute_results_visible(
    visibility: PollResultsVisibility,
    poll_status: PollStatus,
    has_voted: bool,
) -> bool {
    match visibility {
        PollResultsVisibility::Live => true,
        PollResultsVisibility::AfterVote => has_voted || poll_status == PollStatus::Closed,
        PollResultsVisibility::AfterClose => poll_status == PollStatus::Closed,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_public_poll_view(
    event_pid: Uuid,
    event_status: EventStatus,
    live_window_open: bool,
    poll: &PollModel,
    options: &[OptionModel],
    option_counts: &HashMap<(i64, i64), i64>,
    total_voters: i64,
    session: Option<&SubmissionTitleRow>,
    viewer: Option<ViewerEligibilityFlags>,
    viewer_sub: Option<&SubmissionModel>,
    my_option_ids: &[i64],
) -> Result<PublicEventPollView, AppError> {
    let poll_kind = poll.kind_enum()?;
    let eligibility_mode = poll.eligibility_enum()?;
    let results_visibility = poll.results_visibility_enum()?;
    let status = poll.status_enum()?;
    let is_revealed = poll.answer_revealed_at.is_some();

    let mut my_selected_option_ids = Vec::new();
    for opt in options {
        if my_option_ids.contains(&opt.id) {
            my_selected_option_ids.push(opt.pid);
        }
    }
    let has_voted = !my_selected_option_ids.is_empty();
    let results_visible = compute_results_visible(results_visibility, status, has_voted);
    let (viewer_can_vote, viewer_ineligible_reason) = if live_window_open {
        compute_viewer_vote_gate(
            event_status,
            status,
            eligibility_mode,
            poll.allow_vote_change,
            is_revealed,
            has_voted,
            viewer,
        )
    } else {
        // Outside the live window `cast_vote` refuses every vote (`live_interaction_closed`).
        (false, Some("poll_closed".to_string()))
    };

    let option_views = options
        .iter()
        .map(|opt| {
            let count = option_counts.get(&(poll.id, opt.id)).copied().unwrap_or(0);
            PublicEventPollOptionView {
                id: opt.pid,
                label: opt.label.clone(),
                display_order: opt.display_order,
                vote_count: results_visible.then_some(count),
                vote_pct: results_visible.then(|| round_pct(count, total_voters)),
                is_correct: is_revealed.then_some(opt.is_correct),
            }
        })
        .collect();

    Ok(PublicEventPollView {
        id: poll.pid,
        event_id: event_pid,
        submission_id: session.map(|s| s.pid),
        session_title: session.map(|s| s.topic_title.clone()),
        question: poll.question.clone(),
        description: poll.description.clone(),
        poll_kind,
        allow_multiple: poll.allow_multiple,
        max_selections: poll.max_selections,
        eligibility_mode,
        is_anonymous: poll.is_anonymous,
        results_visibility,
        allow_vote_change: poll.allow_vote_change,
        status,
        opened_at: poll.opened_at.map(rfc3339),
        closed_at: poll.closed_at.map(rfc3339),
        answer_revealed_at: poll.answer_revealed_at.map(rfc3339),
        explanation: if is_revealed {
            poll.explanation.clone()
        } else {
            None
        },
        viewer_can_vote,
        viewer_ineligible_reason,
        my_selected_option_ids,
        my_vote_is_correct: if is_revealed {
            viewer_sub.and_then(|s| s.is_correct)
        } else {
            None
        },
        results_visible,
        total_voters: results_visible.then_some(total_voters),
        options: option_views,
    })
}

async fn hydrate_admin_polls<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
    polls: Vec<PollModel>,
) -> Result<(Vec<AdminEventPollView>, AdminEventPollsAnalyticsSummaryView), AppError> {
    let poll_ids: Vec<i64> = polls.iter().map(|p| p.id).collect();
    let options = OptionModel::list_for_polls(db, &poll_ids).await?;
    let mut options_by_poll: HashMap<i64, Vec<OptionModel>> = HashMap::new();
    for opt in options {
        options_by_poll.entry(opt.poll_id).or_default().push(opt);
    }
    let stats_map = SubmissionModel::stats_for_polls(db, &poll_ids).await?;
    let option_counts = SelectionModel::count_by_option_for_polls(db, &poll_ids).await?;
    let sessions_map = load_session_briefs(db, &polls).await?;
    let unique_voters_count = SubmissionModel::count_unique_voters_for_event(db, event.id).await?;
    let (confirmed_count, checked_in_count) =
        SubmissionModel::count_confirmed_and_checked_in_for_event(db, event.id).await?;

    let mut open_polls_count = 0_i64;
    let mut closed_polls_count = 0_i64;
    let mut total_polls_count = 0_i64;
    let mut total_vote_submissions = 0_i64;
    let mut poll_views = Vec::with_capacity(polls.len());

    for poll in polls {
        let status = poll.status_enum()?;
        let kind = poll.kind_enum()?;
        let eligibility = poll.eligibility_enum()?;
        let results_visibility = poll.results_visibility_enum()?;

        if status != PollStatus::Archived {
            total_polls_count += 1;
        }
        match status {
            PollStatus::Open => open_polls_count += 1,
            PollStatus::Closed => closed_polls_count += 1,
            PollStatus::Draft | PollStatus::Archived => {}
        }

        let stats = stats_map.get(&poll.id);
        let total_voters = stats.map_or(0, |s| s.total_voters);
        total_vote_submissions += total_voters;

        let denom = match eligibility {
            PollEligibilityMode::CheckedInOnly => checked_in_count,
            PollEligibilityMode::ConfirmedParticipants => confirmed_count,
            PollEligibilityMode::Authenticated => confirmed_count.max(checked_in_count),
        };
        let participation_rate_pct = round_pct(total_voters, denom);

        let (quiz_correct_voters, quiz_accuracy_pct) = if kind == PollKind::Quiz {
            let correct = stats.map_or(0, |s| s.quiz_correct_voters);
            (Some(correct), Some(round_pct(correct, total_voters)))
        } else {
            (None, None)
        };

        let opts = options_by_poll.get(&poll.id).map_or(&[][..], Vec::as_slice);
        let option_views = opts
            .iter()
            .map(|opt| {
                let vote_count = option_counts.get(&(poll.id, opt.id)).copied().unwrap_or(0);
                AdminEventPollOptionView {
                    id: opt.pid,
                    label: opt.label.clone(),
                    display_order: opt.display_order,
                    is_correct: opt.is_correct,
                    vote_count,
                    vote_pct: round_pct(vote_count, total_voters),
                }
            })
            .collect();

        let session = poll.submission_id.and_then(|sid| sessions_map.get(&sid));
        poll_views.push(AdminEventPollView {
            id: poll.pid,
            event_id: event.pid,
            submission_id: session.map(|s| s.pid),
            session_title: session.map(|s| s.topic_title.clone()),
            question: poll.question,
            description: poll.description,
            poll_kind: kind,
            allow_multiple: poll.allow_multiple,
            max_selections: poll.max_selections,
            eligibility_mode: eligibility,
            is_anonymous: poll.is_anonymous,
            results_visibility,
            allow_vote_change: poll.allow_vote_change,
            explanation: poll.explanation,
            status,
            display_order: poll.display_order,
            state_version: poll.state_version,
            opened_at: poll.opened_at.map(rfc3339),
            closed_at: poll.closed_at.map(rfc3339),
            answer_revealed_at: poll.answer_revealed_at.map(rfc3339),
            created_at: rfc3339(poll.created_at),
            updated_at: rfc3339(poll.updated_at),
            total_voters,
            participation_rate_pct,
            quiz_correct_voters,
            quiz_accuracy_pct,
            options: option_views,
        });
    }

    let overall_denom = if confirmed_count > 0 {
        confirmed_count
    } else {
        checked_in_count
    };
    let analytics = AdminEventPollsAnalyticsSummaryView {
        total_polls_count,
        open_polls_count,
        closed_polls_count,
        unique_voters_count,
        total_vote_submissions,
        confirmed_participants_count: confirmed_count,
        checked_in_participants_count: checked_in_count,
        overall_participation_rate_pct: round_pct(unique_voters_count, overall_denom),
    };

    Ok((poll_views, analytics))
}

async fn hydrate_single_admin_poll<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
    poll: PollModel,
) -> Result<AdminEventPollView, AppError> {
    let (mut views, _) = hydrate_admin_polls(db, event, vec![poll]).await?;
    views.pop().ok_or(AppError::PollNotFound)
}

async fn hydrate_single_public_poll<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
    poll: &PollModel,
    viewer: Option<ViewerEligibilityFlags>,
    viewer_sub: Option<&SubmissionModel>,
) -> Result<PublicEventPollView, AppError> {
    let options = OptionModel::list_for_poll(db, poll.id).await?;
    let stats_map = SubmissionModel::stats_for_polls(db, &[poll.id]).await?;
    let total_voters = stats_map.get(&poll.id).map_or(0, |s| s.total_voters);
    let option_counts = SelectionModel::count_by_option_for_polls(db, &[poll.id]).await?;
    let sessions_map = load_session_briefs(db, std::slice::from_ref(poll)).await?;
    let my_option_ids = if let Some(sub) = viewer_sub {
        SelectionModel::list_option_ids_for_submission(db, sub.id).await?
    } else {
        Vec::new()
    };
    build_public_poll_view(
        event.pid,
        event.status_enum()?,
        event.is_live_interaction_open(Utc::now()),
        poll,
        &options,
        &option_counts,
        total_voters,
        poll.submission_id.and_then(|sid| sessions_map.get(&sid)),
        viewer,
        viewer_sub,
        &my_option_ids,
    )
}

/// Conditional read for participants/public (`GET /api/v1/events/{event_id}/polls`).
///
/// # Errors
/// Returns `404` for nonexistent/draft events (for non-organizers) or database errors.
pub async fn list_public_polls(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_pid: Uuid,
    headers: &HeaderMap,
) -> Result<PollConditionalFetch<EventPollsListView>, AppError> {
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    let can_manage = viewer_can_manage_event(&ctx.db, viewer, event.id).await?;
    if event_status == EventStatus::Draft && !can_manage {
        return Err(AppError::NotFound);
    }
    let live_window_open = event.is_live_interaction_open(Utc::now());

    let polls = PollModel::list_participant_visible_for_event(&ctx.db, event.id).await?;
    let poll_ids: Vec<i64> = polls.iter().map(|p| p.id).collect();
    let viewer_flags = if let Some(actor) = viewer {
        Some(load_viewer_eligibility(&ctx.db, event.id, actor).await?)
    } else {
        None
    };

    let viewer_subs: HashMap<i64, SubmissionModel> = if let Some(v) = viewer_flags {
        SubmissionModel::list_for_user_and_polls(&ctx.db, v.user_id, &poll_ids)
            .await?
            .into_iter()
            .map(|s| (s.poll_id, s))
            .collect()
    } else {
        HashMap::new()
    };

    let etag_tuples: Vec<EtagPollTuple<'_>> = polls
        .iter()
        .map(|p| EtagPollTuple {
            id: p.id,
            state_version: p.state_version,
            status: &p.status,
            answer_revealed_at_micros: p.answer_revealed_at.map(|d| d.timestamp_micros()),
            viewer_vote_version: viewer_subs.get(&p.id).map_or(0, |s| s.vote_version),
        })
        .collect();
    // The live window changes who may vote, so it is part of the validator.
    let etag_status = format!(
        "{}:{}",
        event.status,
        if live_window_open { "live" } else { "closed" }
    );
    let etag = compute_poll_list_etag(
        event.id,
        &etag_status,
        viewer_flags.map_or(0, |v| v.user_id),
        viewer_flags.map_or(0, ViewerEligibilityFlags::to_etag_mask),
        can_manage,
        &etag_tuples,
    );

    if request_matches_etag(headers, &etag) {
        return Ok(PollConditionalFetch::NotModified { etag });
    }

    let options = OptionModel::list_for_polls(&ctx.db, &poll_ids).await?;
    let mut options_by_poll: HashMap<i64, Vec<OptionModel>> = HashMap::new();
    for opt in options {
        options_by_poll.entry(opt.poll_id).or_default().push(opt);
    }
    let stats_map = SubmissionModel::stats_for_polls(&ctx.db, &poll_ids).await?;
    let option_counts = SelectionModel::count_by_option_for_polls(&ctx.db, &poll_ids).await?;
    let sessions_map = load_session_briefs(&ctx.db, &polls).await?;

    let sub_ids: Vec<i64> = viewer_subs.values().map(|s| s.id).collect();
    let my_selections_map =
        SelectionModel::map_option_ids_for_submissions(&ctx.db, &sub_ids).await?;

    let mut has_open = false;
    let mut poll_views = Vec::with_capacity(polls.len());
    for poll in &polls {
        if poll.status == PollStatus::Open.as_str() {
            has_open = true;
        }
        let sub = viewer_subs.get(&poll.id);
        let my_option_ids = sub
            .and_then(|s| my_selections_map.get(&s.id))
            .map_or(&[][..], Vec::as_slice);
        let opts = options_by_poll.get(&poll.id).map_or(&[][..], Vec::as_slice);
        let total_voters = stats_map.get(&poll.id).map_or(0, |s| s.total_voters);
        poll_views.push(build_public_poll_view(
            event.pid,
            event_status,
            live_window_open,
            poll,
            opts,
            &option_counts,
            total_voters,
            poll.submission_id.and_then(|sid| sessions_map.get(&sid)),
            viewer_flags,
            sub,
            my_option_ids,
        )?);
    }

    let recommended_poll_interval_ms = if has_open {
        ACTIVE_POLL_INTERVAL_MS
    } else {
        IDLE_POLL_INTERVAL_MS
    };

    Ok(PollConditionalFetch::Ok {
        etag,
        payload: EventPollsListView {
            event_id: event.pid,
            event_title: event.title,
            polls: poll_views,
            recommended_poll_interval_ms,
        },
    })
}

/// Submit or idempotently retry/update a participant vote (`POST /api/v1/events/{event_id}/polls/{poll_id}/vote`).
///
/// # Errors
/// Returns `403` when email is unverified or eligibility is unmet, `404` when missing,
/// `409` when poll is closed or user already voted without `allow_vote_change`, or `400` on invalid options.
pub async fn cast_vote(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    poll_pid: Uuid,
    raw_option_ids: &[Uuid],
) -> Result<(CastPollVoteResponseView, String), AppError> {
    if raw_option_ids.is_empty() {
        return Err(AppError::validation(
            "option_ids",
            "required",
            "Select at least one option to vote.",
        ));
    }

    let mut seen_pids = BTreeSet::new();
    for &id in raw_option_ids {
        if !seen_pids.insert(id) {
            return Err(AppError::validation(
                "option_ids",
                "duplicate",
                "Duplicate option selected.",
            ));
        }
    }

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(event_pid))
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;

    match event.status_enum()? {
        EventStatus::Draft => return Err(AppError::NotFound),
        EventStatus::Cancelled | EventStatus::Completed => return Err(AppError::PollNotOpen),
        EventStatus::Published => {}
    }
    // Votes are a live interaction: an open poll accepts them from check-in until the end.
    event.ensure_live_interaction_open(Utc::now())?;

    let locked_users = users::Model::find_by_ids_for_share(&tx, &[actor.id]).await?;
    let caller = locked_users
        .into_iter()
        .find(|u| u.id == actor.id)
        .ok_or(AppError::Unauthorized)?;
    if caller.token_version != actor_token_version {
        return Err(AppError::Unauthorized);
    }
    match caller.account_status()? {
        AccountStatus::Active => {}
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
    }
    if caller.email_verified_at.is_none() {
        return Err(AppError::PollIneligible {
            reason: "email_not_verified",
        });
    }

    // Load non-locking MVCC eligibility snapshot before locking the poll row so
    // global lock order (`events` -> `event_polls` -> `event_poll_vote_submissions`) holds.
    let viewer_flags = load_viewer_eligibility(&tx, event.id, actor).await?;

    let mut poll = PollModel::find_by_event_and_pid_for_update(&tx, event.id, poll_pid)
        .await?
        .ok_or(AppError::PollNotFound)?;
    if poll.status_enum()? != PollStatus::Open || poll.answer_revealed_at.is_some() {
        return Err(AppError::PollNotOpen);
    }

    match poll.eligibility_enum()? {
        PollEligibilityMode::Authenticated => {}
        PollEligibilityMode::ConfirmedParticipants => {
            if !viewer_flags.is_confirmed && !viewer_flags.is_staff_or_admin {
                return Err(AppError::PollIneligible {
                    reason: "registration_required",
                });
            }
        }
        PollEligibilityMode::CheckedInOnly => {
            if !viewer_flags.is_checked_in && !viewer_flags.is_staff_or_admin {
                return Err(AppError::PollIneligible {
                    reason: "check_in_required",
                });
            }
        }
    }

    let max_selections = usize::try_from(poll.max_selections).unwrap_or(1);
    if !poll.allow_multiple && raw_option_ids.len() != 1 {
        return Err(AppError::validation(
            "option_ids",
            "range",
            "This poll accepts exactly 1 selection.",
        ));
    }
    if poll.allow_multiple && !(1..=max_selections).contains(&raw_option_ids.len()) {
        return Err(AppError::validation(
            "option_ids",
            "range",
            "Selection count exceeds the maximum allowed for this poll.",
        ));
    }

    let options = OptionModel::list_for_poll(&tx, poll.id).await?;
    let by_pid: HashMap<Uuid, &OptionModel> = options.iter().map(|o| (o.pid, o)).collect();
    let mut selected_option_ids = Vec::with_capacity(raw_option_ids.len());
    for pid in raw_option_ids {
        let opt = by_pid.get(pid).ok_or_else(|| {
            AppError::validation(
                "option_ids",
                "invalid_option",
                "Selected option does not belong to this poll.",
            )
        })?;
        selected_option_ids.push(opt.id);
    }
    selected_option_ids.sort_unstable();

    let quiz_is_correct = if poll.kind_enum()? == PollKind::Quiz {
        let correct_ids: Vec<i64> = options
            .iter()
            .filter(|o| o.is_correct)
            .map(|o| o.id)
            .collect();
        Some(is_quiz_selection_correct(
            &correct_ids,
            &selected_option_ids,
        ))
    } else {
        None
    };

    let now = Utc::now().fixed_offset();
    let inserted_sub_id =
        SubmissionModel::try_insert_in_tx(&tx, poll.id, event.id, actor.id, quiz_is_correct, now)
            .await?;

    let (idempotent_replay, vote_updated) = if let Some(sub_id) = inserted_sub_id {
        SelectionModel::replace_selections_in_tx(&tx, sub_id, poll.id, &selected_option_ids)
            .await?;
        PollModel::bump_state_version_in_tx(&tx, poll.id, now).await?;
        poll.state_version += 1;
        (false, false)
    } else {
        let existing_sub = SubmissionModel::find_by_poll_and_user(&tx, poll.id, actor.id)
            .await?
            .ok_or_else(|| AppError::Internal("missing poll submission after conflict".into()))?;
        let existing_option_ids =
            SelectionModel::list_option_ids_for_submission(&tx, existing_sub.id).await?;

        if existing_option_ids == selected_option_ids {
            (true, false)
        } else if !poll.allow_vote_change {
            return Err(AppError::PollAlreadyVoted);
        } else {
            SelectionModel::replace_selections_in_tx(
                &tx,
                existing_sub.id,
                poll.id,
                &selected_option_ids,
            )
            .await?;
            SubmissionModel::update_vote_in_tx(&tx, existing_sub.id, quiz_is_correct, now).await?;
            PollModel::bump_state_version_in_tx(&tx, poll.id, now).await?;
            poll.state_version += 1;
            (false, true)
        }
    };

    let viewer_sub = SubmissionModel::find_by_poll_and_user(&tx, poll.id, actor.id).await?;
    let refreshed_poll =
        hydrate_single_public_poll(&tx, &event, &poll, Some(viewer_flags), viewer_sub.as_ref())
            .await?;

    let list_polls = PollModel::list_participant_visible_for_event(&tx, event.id).await?;
    let list_poll_ids: Vec<i64> = list_polls.iter().map(|p| p.id).collect();
    let list_subs: HashMap<i64, SubmissionModel> =
        SubmissionModel::list_for_user_and_polls(&tx, actor.id, &list_poll_ids)
            .await?
            .into_iter()
            .map(|s| (s.poll_id, s))
            .collect();
    let tuples: Vec<EtagPollTuple<'_>> = list_polls
        .iter()
        .map(|p| EtagPollTuple {
            id: p.id,
            state_version: p.state_version,
            status: &p.status,
            answer_revealed_at_micros: p.answer_revealed_at.map(|d| d.timestamp_micros()),
            viewer_vote_version: list_subs.get(&p.id).map_or(0, |s| s.vote_version),
        })
        .collect();
    let etag = compute_poll_list_etag(
        event.id,
        &event.status,
        viewer_flags.user_id,
        viewer_flags.to_etag_mask(),
        viewer_flags.is_staff_or_admin,
        &tuples,
    );

    tx.commit().await?;

    if !idempotent_replay {
        realtime::publish_event_scoped(
            ctx,
            RealtimeModule::LiveQa,
            event.pid,
            format!("event:{}:polls", event.pid),
            EventAudience::Public,
        );
    }

    Ok((
        CastPollVoteResponseView {
            idempotent_replay,
            vote_updated,
            poll: refreshed_poll,
        },
        etag,
    ))
}

/// Conditional read for organizers and presenter view (`GET /api/v1/admin/events/{event_id}/polls`).
///
/// # Errors
/// Returns `401`/`403`/`404` when caller lacks organizer/admin authorization.
pub async fn list_admin_polls(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
    headers: &HeaderMap,
) -> Result<PollConditionalFetch<AdminEventPollsOverviewView>, AppError> {
    let event = authorize_organizer_readonly(&ctx.db, event_pid, actor).await?;
    let polls = PollModel::list_all_for_event(&ctx.db, event.id).await?;

    let tuples: Vec<EtagPollTuple<'_>> = polls
        .iter()
        .map(|p| EtagPollTuple {
            id: p.id,
            state_version: p.state_version,
            status: &p.status,
            answer_revealed_at_micros: p.answer_revealed_at.map(|d| d.timestamp_micros()),
            viewer_vote_version: 0,
        })
        .collect();
    let etag = compute_poll_list_etag(event.id, &event.status, actor.id, 0, true, &tuples);

    if request_matches_etag(headers, &etag) {
        return Ok(PollConditionalFetch::NotModified { etag });
    }

    let (poll_views, analytics) = hydrate_admin_polls(&ctx.db, &event, polls).await?;
    let recommended_poll_interval_ms = if analytics.open_polls_count > 0 {
        PRESENTER_POLL_INTERVAL_MS
    } else {
        IDLE_POLL_INTERVAL_MS
    };

    Ok(PollConditionalFetch::Ok {
        etag,
        payload: AdminEventPollsOverviewView {
            event_id: event.pid,
            event_title: event.title,
            event_status: event.status,
            recommended_poll_interval_ms,
            analytics,
            polls: poll_views,
        },
    })
}

/// Create a draft poll or mini-quiz (`POST /api/v1/admin/events/{event_id}/polls`).
///
/// # Errors
/// Returns `400` on validation failure, `403` when unauthorized, `409` on cap/state conflict.
pub async fn create_poll(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    params: CreateEventPollParams,
) -> Result<AdminEventPollView, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = authorize_organizer_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    if event.status_enum()? == EventStatus::Cancelled {
        return Err(AppError::InvalidStateTransition {
            from: "cancelled".to_string(),
            to: "poll_draft".to_string(),
        });
    }

    let existing_count = PollModel::count_for_event(&tx, event.id).await?;
    if existing_count >= MAX_POLLS_PER_EVENT {
        return Err(AppError::PollLimitReached {
            limit: MAX_POLLS_PER_EVENT,
        });
    }

    let question = validate_poll_question(&params.question)?;
    let description = validate_poll_description(params.description.as_deref())?;
    let explanation = validate_poll_explanation(params.explanation.as_deref(), params.poll_kind)?;
    let eligibility_mode = params.eligibility_mode.unwrap_or_default();
    let is_anonymous = params.is_anonymous.unwrap_or(true);
    let results_visibility = params.results_visibility.unwrap_or_default();
    let allow_vote_change = params.allow_vote_change.unwrap_or(false);
    let display_order = validate_poll_display_order(params.display_order.unwrap_or(0))?;
    let normalized_options = validate_poll_options(params.poll_kind, &params.options)?;
    let (allow_multiple, max_selections) = resolve_selection_bounds(
        params.poll_kind,
        params.allow_multiple,
        params.max_selections,
        normalized_options.len(),
    )?;

    let submission_id = if let Some(sub_pid) = params.submission_id {
        Some(resolve_approved_submission_id(&tx, event.id, sub_pid).await?)
    } else {
        None
    };

    let now = Utc::now().fixed_offset();
    let created_poll = event_polls::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(event.id),
        submission_id: Set(submission_id),
        created_by: Set(actor.id),
        question: Set(question),
        description: Set(description),
        poll_kind: Set(params.poll_kind.as_str().to_string()),
        allow_multiple: Set(allow_multiple),
        max_selections: Set(max_selections),
        eligibility_mode: Set(eligibility_mode.as_str().to_string()),
        is_anonymous: Set(is_anonymous),
        results_visibility: Set(results_visibility.as_str().to_string()),
        allow_vote_change: Set(allow_vote_change),
        explanation: Set(explanation),
        status: Set(PollStatus::Draft.as_str().to_string()),
        display_order: Set(display_order),
        state_version: Set(1),
        opened_at: Set(None),
        closed_at: Set(None),
        answer_revealed_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    OptionModel::replace_for_draft_poll_in_tx(&tx, created_poll.id, &normalized_options, now)
        .await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        created_poll.pid,
        AuditPayload::PollCreated {
            event_pid: event.pid,
            poll_pid: created_poll.pid,
            poll_kind: created_poll.poll_kind.clone(),
            is_anonymous: created_poll.is_anonymous,
        },
    )
    .await?;

    let view = hydrate_single_admin_poll(&tx, &event, created_poll).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:polls", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// Update a poll (`PATCH /api/v1/admin/events/{event_id}/polls/{poll_id}`).
///
/// Full edits are permitted only on un-opened drafts with zero votes; opened/closed polls may
/// only adjust `display_order` or (before reveal) quiz `explanation`.
///
/// # Errors
/// Returns `400` on validation errors, `404` when missing, or `409` on immutable/archived polls.
pub async fn update_poll(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    poll_pid: Uuid,
    params: UpdateEventPollParams,
) -> Result<AdminEventPollView, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = authorize_organizer_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let poll = PollModel::find_by_event_and_pid_for_update(&tx, event.id, poll_pid)
        .await?
        .ok_or(AppError::PollNotFound)?;
    let status = poll.status_enum()?;
    if status == PollStatus::Archived {
        return Err(AppError::InvalidStateTransition {
            from: "archived".to_string(),
            to: "updated".to_string(),
        });
    }

    let vote_stats = SubmissionModel::stats_for_polls(&tx, &[poll.id]).await?;
    let vote_count = vote_stats.get(&poll.id).map_or(0, |s| s.total_voters);
    let is_locked = status != PollStatus::Draft || poll.opened_at.is_some() || vote_count > 0;
    let now = Utc::now().fixed_offset();

    let updated_poll = if is_locked {
        let mutates_immutable_fields = params.question.is_some()
            || params.description.is_some()
            || params.submission_id.is_some()
            || params.poll_kind.is_some()
            || params.allow_multiple.is_some()
            || params.max_selections.is_some()
            || params.eligibility_mode.is_some()
            || params.is_anonymous.is_some()
            || params.results_visibility.is_some()
            || params.allow_vote_change.is_some()
            || params.options.is_some();
        if mutates_immutable_fields {
            return Err(AppError::PollAlreadyOpenedImmutable);
        }

        let current_kind = poll.kind_enum()?;
        let new_explanation = match params.explanation {
            Some(opt) => {
                if poll.answer_revealed_at.is_some() {
                    return Err(AppError::PollAlreadyOpenedImmutable);
                }
                validate_poll_explanation(opt.as_deref(), current_kind)?
            }
            None => poll.explanation.clone(),
        };
        let new_display_order = match params.display_order {
            Some(order) => validate_poll_display_order(order)?,
            None => poll.display_order,
        };

        let next_version = poll.state_version + 1;
        let mut am = poll.into_active_model();
        am.display_order = Set(new_display_order);
        am.explanation = Set(new_explanation);
        am.state_version = Set(next_version);
        am.updated_at = Set(now);
        am.update(&tx).await?
    } else {
        let old_kind = poll.kind_enum()?;
        let new_kind = params.poll_kind.unwrap_or(old_kind);
        let existing_options = OptionModel::list_for_poll(&tx, poll.id).await?;

        let option_inputs = match &params.options {
            Some(items) => items.clone(),
            None => existing_options
                .iter()
                .map(|o| event_polls::PollOptionInput {
                    label: o.label.clone(),
                    is_correct: o.is_correct,
                })
                .collect(),
        };
        let normalized_options = validate_poll_options(new_kind, &option_inputs)?;

        let requested_allow_multiple = match params.allow_multiple {
            Some(flag) => Some(flag),
            None if new_kind != old_kind => None,
            None => Some(poll.allow_multiple),
        };
        let requested_max_selections = match params.max_selections {
            Some(opt) => opt,
            None => {
                if requested_allow_multiple == Some(false)
                    || (requested_allow_multiple.is_none() && new_kind != PollKind::MultiChoice)
                {
                    None
                } else {
                    Some(poll.max_selections)
                }
            }
        };
        let (allow_multiple, max_selections) = resolve_selection_bounds(
            new_kind,
            requested_allow_multiple,
            requested_max_selections,
            normalized_options.len(),
        )?;

        let question = match params.question.as_deref() {
            Some(q) => validate_poll_question(q)?,
            None => poll.question.clone(),
        };
        let description = match params.description {
            Some(opt) => validate_poll_description(opt.as_deref())?,
            None => poll.description.clone(),
        };
        let explanation_raw = match params.explanation {
            Some(opt) => opt,
            None => poll.explanation.clone(),
        };
        let explanation = validate_poll_explanation(explanation_raw.as_deref(), new_kind)?;
        let display_order = match params.display_order {
            Some(order) => validate_poll_display_order(order)?,
            None => poll.display_order,
        };
        let submission_id = match params.submission_id {
            Some(Some(sub_pid)) => {
                Some(resolve_approved_submission_id(&tx, event.id, sub_pid).await?)
            }
            Some(None) => None,
            None => poll.submission_id,
        };
        let eligibility_mode = params
            .eligibility_mode
            .map_or(poll.eligibility_enum()?, |v| v);
        let results_visibility = params
            .results_visibility
            .map_or(poll.results_visibility_enum()?, |v| v);
        let is_anonymous = params.is_anonymous.unwrap_or(poll.is_anonymous);
        let allow_vote_change = params.allow_vote_change.unwrap_or(poll.allow_vote_change);

        if params.options.is_some() {
            OptionModel::replace_for_draft_poll_in_tx(&tx, poll.id, &normalized_options, now)
                .await?;
        }

        let next_version = poll.state_version + 1;
        let mut am = poll.into_active_model();
        am.submission_id = Set(submission_id);
        am.question = Set(question);
        am.description = Set(description);
        am.poll_kind = Set(new_kind.as_str().to_string());
        am.allow_multiple = Set(allow_multiple);
        am.max_selections = Set(max_selections);
        am.eligibility_mode = Set(eligibility_mode.as_str().to_string());
        am.is_anonymous = Set(is_anonymous);
        am.results_visibility = Set(results_visibility.as_str().to_string());
        am.allow_vote_change = Set(allow_vote_change);
        am.explanation = Set(explanation);
        am.display_order = Set(display_order);
        am.state_version = Set(next_version);
        am.updated_at = Set(now);
        am.update(&tx).await?
    };

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        updated_poll.pid,
        AuditPayload::PollUpdated {
            event_pid: event.pid,
            poll_pid: updated_poll.pid,
        },
    )
    .await?;

    let is_draft_poll = updated_poll.status == PollStatus::Draft.as_str();
    let view = hydrate_single_admin_poll(&tx, &event, updated_poll).await?;
    tx.commit().await?;
    let audience = if is_draft_poll {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:polls", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// Open a draft or closed (un-revealed) poll for live voting (`POST /api/v1/admin/events/{event_id}/polls/{poll_id}/open`).
///
/// # Errors
/// Returns `409` if event is not `published`, poll is already open/archived/revealed, or open cap reached.
pub async fn open_poll(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    poll_pid: Uuid,
) -> Result<AdminEventPollView, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = authorize_organizer_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let event_status = event.status_enum()?;
    if event_status != EventStatus::Published {
        return Err(AppError::InvalidStateTransition {
            from: event_status.as_str().to_string(),
            to: "open".to_string(),
        });
    }

    let poll = PollModel::find_by_event_and_pid_for_update(&tx, event.id, poll_pid)
        .await?
        .ok_or(AppError::PollNotFound)?;
    let status = poll.status_enum()?;
    if !matches!(status, PollStatus::Draft | PollStatus::Closed) {
        return Err(AppError::InvalidStateTransition {
            from: status.as_str().to_string(),
            to: "open".to_string(),
        });
    }
    if poll.answer_revealed_at.is_some() {
        return Err(AppError::InvalidStateTransition {
            from: "revealed".to_string(),
            to: "open".to_string(),
        });
    }

    let all_polls = PollModel::list_all_for_event(&tx, event.id).await?;
    let open_count = all_polls
        .iter()
        .filter(|p| p.status == PollStatus::Open.as_str())
        .count();
    if open_count >= MAX_OPEN_POLLS_PER_EVENT {
        return Err(AppError::PollLimitReached {
            limit: u64::try_from(MAX_OPEN_POLLS_PER_EVENT).unwrap_or(10),
        });
    }

    let now = Utc::now().fixed_offset();
    let opened_at = poll.opened_at.unwrap_or(now);
    let next_version = poll.state_version + 1;
    let mut am = poll.into_active_model();
    am.status = Set(PollStatus::Open.as_str().to_string());
    am.opened_at = Set(Some(opened_at));
    am.closed_at = Set(None);
    am.state_version = Set(next_version);
    am.updated_at = Set(now);
    let updated = am.update(&tx).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::PollOpened {
            event_pid: event.pid,
            poll_pid: updated.pid,
        },
    )
    .await?;

    let view = hydrate_single_admin_poll(&tx, &event, updated).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:polls", event.pid),
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// Close an open poll (`POST /api/v1/admin/events/{event_id}/polls/{poll_id}/close`).
///
/// # Errors
/// Returns `409` if poll is not currently `open`.
pub async fn close_poll(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    poll_pid: Uuid,
) -> Result<AdminEventPollView, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = authorize_organizer_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let poll = PollModel::find_by_event_and_pid_for_update(&tx, event.id, poll_pid)
        .await?
        .ok_or(AppError::PollNotFound)?;
    let status = poll.status_enum()?;
    if status != PollStatus::Open {
        return Err(AppError::InvalidStateTransition {
            from: status.as_str().to_string(),
            to: "closed".to_string(),
        });
    }

    let now = Utc::now().fixed_offset();
    let next_version = poll.state_version + 1;
    let mut am = poll.into_active_model();
    am.status = Set(PollStatus::Closed.as_str().to_string());
    am.closed_at = Set(Some(now));
    am.state_version = Set(next_version);
    am.updated_at = Set(now);
    let updated = am.update(&tx).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::PollClosed {
            event_pid: event.pid,
            poll_pid: updated.pid,
        },
    )
    .await?;

    let view = hydrate_single_admin_poll(&tx, &event, updated).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:polls", event.pid),
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// Reveal the answer key of a quiz poll (`POST /api/v1/admin/events/{event_id}/polls/{poll_id}/reveal`),
/// atomically closing voting if currently `open` and recomputing submission correctness scores.
///
/// # Errors
/// Returns `409` if the poll is not a quiz, is `draft`/`archived`, or is already revealed.
pub async fn reveal_quiz_answer(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    poll_pid: Uuid,
) -> Result<AdminEventPollView, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = authorize_organizer_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let poll = PollModel::find_by_event_and_pid_for_update(&tx, event.id, poll_pid)
        .await?
        .ok_or(AppError::PollNotFound)?;
    if poll.kind_enum()? != PollKind::Quiz {
        return Err(AppError::PollNotQuiz);
    }
    let status = poll.status_enum()?;
    if !matches!(status, PollStatus::Open | PollStatus::Closed) {
        return Err(AppError::InvalidStateTransition {
            from: status.as_str().to_string(),
            to: "revealed".to_string(),
        });
    }
    if poll.answer_revealed_at.is_some() {
        return Err(AppError::InvalidStateTransition {
            from: "revealed".to_string(),
            to: "revealed".to_string(),
        });
    }

    let now = Utc::now().fixed_offset();
    let closed_at = poll.closed_at.unwrap_or(now);
    let next_version = poll.state_version + 1;
    let poll_id = poll.id;
    let mut am = poll.into_active_model();
    am.status = Set(PollStatus::Closed.as_str().to_string());
    am.closed_at = Set(Some(closed_at));
    am.answer_revealed_at = Set(Some(now));
    am.state_version = Set(next_version);
    am.updated_at = Set(now);
    let updated = am.update(&tx).await?;

    SubmissionModel::recompute_quiz_correctness_in_tx(&tx, poll_id).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::PollAnswerRevealed {
            event_pid: event.pid,
            poll_pid: updated.pid,
        },
    )
    .await?;

    let view = hydrate_single_admin_poll(&tx, &event, updated).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:polls", event.pid),
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// Archive a draft or closed poll (`POST /api/v1/admin/events/{event_id}/polls/{poll_id}/archive`).
///
/// # Errors
/// Returns `409` if the poll is `open` or already `archived`.
pub async fn archive_poll(
    ctx: &AppContext,
    actor: &Actor,
    actor_token_version: i32,
    event_pid: Uuid,
    poll_pid: Uuid,
) -> Result<AdminEventPollView, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = authorize_organizer_in_tx(&tx, event_pid, actor, actor_token_version).await?;
    let poll = PollModel::find_by_event_and_pid_for_update(&tx, event.id, poll_pid)
        .await?
        .ok_or(AppError::PollNotFound)?;
    let status = poll.status_enum()?;
    if !matches!(status, PollStatus::Draft | PollStatus::Closed) {
        return Err(AppError::InvalidStateTransition {
            from: status.as_str().to_string(),
            to: "archived".to_string(),
        });
    }

    let now = Utc::now().fixed_offset();
    let next_version = poll.state_version + 1;
    let mut am = poll.into_active_model();
    am.status = Set(PollStatus::Archived.as_str().to_string());
    am.state_version = Set(next_version);
    am.updated_at = Set(now);
    let updated = am.update(&tx).await?;

    AuditModel::record_in_tx(
        &tx,
        actor.id,
        updated.pid,
        AuditPayload::PollArchived {
            event_pid: event.pid,
            poll_pid: updated.pid,
        },
    )
    .await?;

    let view = hydrate_single_admin_poll(&tx, &event, updated).await?;
    tx.commit().await?;
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::LiveQa,
        event.pid,
        format!("event:{}:polls", event.pid),
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);
    Ok(view)
}

/// Paginated non-anonymous voter breakdown (`GET /api/v1/admin/events/{event_id}/polls/{poll_id}/voters`).
///
/// Strictly refuses anonymous polls (`403 poll_anonymous`) even for global admins, omits email
/// addresses, and masks suspended/deactivated accounts as `"Former member"`.
///
/// # Errors
/// Returns `403 poll_anonymous` for anonymous polls or `404` when missing.
pub async fn list_poll_voters(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: Uuid,
    poll_pid: Uuid,
    page: i64,
    per_page: i64,
) -> Result<PollVotersListView, AppError> {
    let event = authorize_organizer_readonly(&ctx.db, event_pid, actor).await?;
    let poll = PollModel::find_by_event_and_pid(&ctx.db, event.id, poll_pid)
        .await?
        .ok_or(AppError::PollNotFound)?;
    if poll.is_anonymous {
        return Err(AppError::PollAnonymous);
    }

    let clamped_page = page.max(1);
    let clamped_per_page = per_page.clamp(1, MAX_VOTERS_PAGE_SIZE);
    let offset = (clamped_page - 1).saturating_mul(clamped_per_page);

    let (rows, total) = SubmissionModel::list_identified_voters_page(
        &ctx.db,
        event.id,
        poll.id,
        clamped_per_page,
        offset,
    )
    .await?;

    let options = OptionModel::list_for_poll(&ctx.db, poll.id).await?;
    let option_pid_by_id: HashMap<i64, Uuid> = options.iter().map(|o| (o.id, o.pid)).collect();
    let submission_ids: Vec<i64> = rows.iter().map(|r| r.submission_id).collect();
    let selections_map =
        SelectionModel::map_option_ids_for_submissions(&ctx.db, &submission_ids).await?;

    let voters = rows
        .into_iter()
        .map(|row| {
            let selected_option_ids = selections_map
                .get(&row.submission_id)
                .map(|ids| {
                    ids.iter()
                        .filter_map(|id| option_pid_by_id.get(id).copied())
                        .collect()
                })
                .unwrap_or_default();
            let display_name = if matches!(
                AccountStatus::from_str(&row.user_status),
                Ok(AccountStatus::Active)
            ) {
                row.user_name
            } else {
                "Former member".to_string()
            };
            PollIdentifiedVoterView {
                user_id: row.user_pid,
                name: display_name,
                participation_role: row.participation_role,
                selected_option_ids,
                voted_at: rfc3339(row.voted_at),
            }
        })
        .collect();

    Ok(PollVotersListView {
        poll_id: poll.pid,
        total,
        page: clamped_page,
        per_page: clamped_per_page,
        voters,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_poll(kind: PollKind, visibility: PollResultsVisibility, revealed: bool) -> PollModel {
        let now = Utc::now().fixed_offset();
        PollModel {
            id: 10,
            pid: Uuid::new_v4(),
            event_id: 1,
            submission_id: None,
            created_by: 1,
            question: "Which architecture pattern?".to_string(),
            description: None,
            poll_kind: kind.as_str().to_string(),
            allow_multiple: false,
            max_selections: 1,
            eligibility_mode: PollEligibilityMode::ConfirmedParticipants
                .as_str()
                .to_string(),
            is_anonymous: true,
            results_visibility: visibility.as_str().to_string(),
            allow_vote_change: false,
            explanation: Some("Postgres row locks suffice.".to_string()),
            status: if revealed { "closed" } else { "open" }.to_string(),
            display_order: 0,
            state_version: 3,
            opened_at: Some(now),
            closed_at: revealed.then_some(now),
            answer_revealed_at: revealed.then_some(now),
            created_at: now,
            updated_at: now,
        }
    }

    fn sample_options() -> Vec<OptionModel> {
        let now = Utc::now().fixed_offset();
        vec![
            OptionModel {
                id: 100,
                pid: Uuid::new_v4(),
                poll_id: 10,
                label: "Correct Choice".to_string(),
                display_order: 0,
                is_correct: true,
                created_at: now,
            },
            OptionModel {
                id: 101,
                pid: Uuid::new_v4(),
                poll_id: 10,
                label: "Distractor".to_string(),
                display_order: 1,
                is_correct: false,
                created_at: now,
            },
        ]
    }

    #[test]
    fn etag_is_deterministic_and_weak_matching_handles_lists_and_wildcard() {
        let t1 = [EtagPollTuple {
            id: 1,
            state_version: 4,
            status: "open",
            answer_revealed_at_micros: None,
            viewer_vote_version: 1,
        }];
        let t2 = [EtagPollTuple {
            id: 1,
            state_version: 5,
            status: "open",
            answer_revealed_at_micros: None,
            viewer_vote_version: 1,
        }];

        let tag_a = compute_poll_list_etag(42, "published", 7, 0b111, false, &t1);
        let tag_a_again = compute_poll_list_etag(42, "published", 7, 0b111, false, &t1);
        let tag_b = compute_poll_list_etag(42, "published", 7, 0b111, false, &t2);
        let tag_guest = compute_poll_list_etag(42, "published", 0, 0, false, &t1);

        assert_eq!(tag_a, tag_a_again);
        assert!(tag_a.starts_with("W/\""));
        assert_ne!(tag_a, tag_b);
        assert_ne!(tag_a, tag_guest);

        assert!(etag_matches_header(&tag_a, &tag_a));
        assert!(etag_matches_header(
            &format!("W/\"other\", {tag_a}"),
            &tag_a
        ));
        assert!(etag_matches_header("*", &tag_a));
        assert!(!etag_matches_header(&tag_b, &tag_a));
    }

    #[test]
    fn answer_key_strictly_redacted_until_revealed() {
        let now = Utc::now().fixed_offset();
        let opts = sample_options();
        let counts = HashMap::from([((10, 100), 4), ((10, 101), 1)]);
        let sub = SubmissionModel {
            id: 99,
            poll_id: 10,
            event_id: 1,
            user_id: 5,
            vote_version: 1,
            is_correct: Some(true),
            created_at: now,
            updated_at: now,
        };

        let unrevealed = sample_poll(PollKind::Quiz, PollResultsVisibility::AfterVote, false);
        let public_hidden = build_public_poll_view(
            Uuid::new_v4(),
            EventStatus::Published,
            true,
            &unrevealed,
            &opts,
            &counts,
            5,
            None,
            None,
            Some(&sub),
            &[100],
        )
        .unwrap();
        assert!(public_hidden.explanation.is_none());
        assert!(public_hidden.my_vote_is_correct.is_none());
        assert!(public_hidden.options.iter().all(|o| o.is_correct.is_none()));
        assert!(public_hidden.results_visible);
        assert_eq!(public_hidden.total_voters, Some(5));

        let revealed = sample_poll(PollKind::Quiz, PollResultsVisibility::AfterClose, true);
        let public_revealed = build_public_poll_view(
            Uuid::new_v4(),
            EventStatus::Published,
            true,
            &revealed,
            &opts,
            &counts,
            5,
            None,
            None,
            Some(&sub),
            &[100],
        )
        .unwrap();
        assert_eq!(
            public_revealed.explanation.as_deref(),
            Some("Postgres row locks suffice.")
        );
        assert_eq!(public_revealed.my_vote_is_correct, Some(true));
        assert_eq!(public_revealed.options[0].is_correct, Some(true));
        assert_eq!(public_revealed.options[1].is_correct, Some(false));
    }

    #[test]
    fn results_visibility_gates_counts_correctly() {
        let opts = sample_options();
        let counts = HashMap::from([((10, 100), 3), ((10, 101), 2)]);

        let after_vote_poll = sample_poll(
            PollKind::SingleChoice,
            PollResultsVisibility::AfterVote,
            false,
        );
        let not_voted_view = build_public_poll_view(
            Uuid::new_v4(),
            EventStatus::Published,
            true,
            &after_vote_poll,
            &opts,
            &counts,
            5,
            None,
            None,
            None,
            &[],
        )
        .unwrap();
        assert!(!not_voted_view.results_visible);
        assert!(not_voted_view.total_voters.is_none());
        assert!(not_voted_view
            .options
            .iter()
            .all(|o| o.vote_count.is_none() && o.vote_pct.is_none()));

        let after_close_poll = sample_poll(
            PollKind::SingleChoice,
            PollResultsVisibility::AfterClose,
            false,
        );
        let voted_still_hidden = build_public_poll_view(
            Uuid::new_v4(),
            EventStatus::Published,
            true,
            &after_close_poll,
            &opts,
            &counts,
            5,
            None,
            None,
            None,
            &[100],
        )
        .unwrap();
        assert!(!voted_still_hidden.results_visible);
        assert!(voted_still_hidden.total_voters.is_none());
    }
}
