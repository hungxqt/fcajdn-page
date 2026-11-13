//! Speaker applications, speaker profiles and admin review (design 7.10, 9.3, 5.6).
//!
//! Lock order: `speaker_applications` -> `users` -> `speaker_profiles`. Every service checks its
//! policy itself, on values read from the locked rows.

use std::collections::HashMap;

use loco_rs::{app::AppContext, model::query::PageResponse};
use sea_orm::{
    sea_query::OnConflict, ActiveModelTrait, ActiveValue::Set, ColumnTrait, EntityTrait,
    IntoActiveModel, QueryFilter, QueryOrder, QuerySelect,
};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::{invalid_sort, PageParams},
    models::{
        _entities::{speaker_applications, speaker_profiles, users},
        speaker_applications::{ApplicationStatus, Column as AppColumn},
        speaker_profiles::Column as ProfileColumn,
    },
    services::{begin_locking_tx, fetch_page},
};

/// Validated, trimmed content of a new application.
#[derive(Debug)]
pub struct NewApplication {
    pub headline: String,
    pub bio: String,
    pub expertise: Vec<String>,
    /// JSON array of `{label, url}`.
    pub links: Value,
    pub motivation: Option<String>,
}

/// Fields of a profile update; `None` leaves the column alone.
#[derive(Debug, Default)]
pub struct ProfilePatch {
    pub headline: Option<String>,
    pub bio: Option<String>,
    pub expertise: Option<Vec<String>>,
    pub links: Option<Value>,
}

impl ProfilePatch {
    const fn is_empty(&self) -> bool {
        self.headline.is_none()
            && self.bio.is_none()
            && self.expertise.is_none()
            && self.links.is_none()
    }
}

/// `sort` of the admin queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplicationSort {
    CreatedAtAsc,
    CreatedAtDesc,
}

impl ApplicationSort {
    /// `created_at` (default) or `-created_at`.
    ///
    /// # Errors
    /// `validation_failed` on `sort` for any other value.
    pub fn parse(value: Option<&str>) -> Result<Self, AppError> {
        match value {
            None | Some("created_at") => Ok(Self::CreatedAtAsc),
            Some("-created_at") => Ok(Self::CreatedAtDesc),
            Some(_) => Err(invalid_sort()),
        }
    }
}

/// `status` filter of the admin queue; `pending` when absent.
///
/// # Errors
/// `validation_failed` on `status` for an unknown value.
pub fn parse_status_filter(value: Option<&str>) -> Result<ApplicationStatus, AppError> {
    match value {
        None | Some("pending") => Ok(ApplicationStatus::Pending),
        Some("approved") => Ok(ApplicationStatus::Approved),
        Some("rejected") => Ok(ApplicationStatus::Rejected),
        Some(_) => Err(AppError::validation(
            "status",
            "invalid_status",
            "Giá trị status không hợp lệ.",
        )),
    }
}

fn now() -> chrono::DateTime<chrono::FixedOffset> {
    chrono::Utc::now().fixed_offset()
}

/// A path id that is not a UUID cannot name anything: `404`, never `400`.
fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

fn require_reviewer(actor: &Actor) -> Result<(), AppError> {
    if policies::can_review_application(actor) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

// ---------------------------------------------------------------------------------------------
// applicant side
// ---------------------------------------------------------------------------------------------

/// Submit an application (design 9.3). The partial unique index is what guarantees "one pending
/// application per user"; a violation maps to `application_already_pending` through
/// `CONSTRAINT_ERRORS`.
///
/// Lock order note: this takes `users` `FOR SHARE` *before* inserting into
/// `speaker_applications`, the reverse of 5.6's `speaker_applications -> users`. That cannot
/// deadlock: the INSERT can only wait on an uncommitted writer of a conflicting `pending` row;
/// `approve` writes that row only after it holds the user `FOR UPDATE` (incompatible with our
/// `FOR SHARE`, so both cannot be in flight), `reject` takes no user lock, and revoke/suspend lock
/// only `users`. Future transactions must keep to this: never hold a `speaker_applications` row
/// lock while waiting for a `users` lock in a submit-like path.
///
/// # Errors
/// `already_speaker`, `application_already_pending`, `account_suspended`, database errors.
pub async fn submit_application(
    ctx: &AppContext,
    actor: &Actor,
    p: NewApplication,
) -> Result<speaker_applications::Model, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    // Role and status come from the locked row, not from the extractor's `Actor`.
    let user = users::Model::find_by_id_for_share(&tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if user.account_status()? == AccountStatus::Suspended {
        return Err(AppError::AccountSuspended);
    }
    if !policies::can_apply_speaker(user.role()?) {
        return Err(AppError::AlreadySpeaker);
    }
    let application = speaker_applications::ActiveModel {
        user_id: Set(user.id),
        headline: Set(p.headline),
        bio: Set(p.bio),
        expertise: Set(p.expertise),
        links: Set(p.links),
        motivation: Set(p.motivation),
        status: Set(ApplicationStatus::Pending.as_str().to_string()),
        ..Default::default()
    }
    .insert(&tx)
    .await?;
    tx.commit().await?;
    tracing::info!(
        user_pid = %user.pid,
        application_pid = %application.pid,
        "speaker application submitted"
    );
    Ok(application)
}

/// The caller's applications, newest first.
///
/// # Errors
/// Database errors.
pub async fn list_my_applications(
    ctx: &AppContext,
    actor: &Actor,
    page: &PageParams,
) -> Result<PageResponse<speaker_applications::Model>, AppError> {
    let select = speaker_applications::Entity::find()
        .filter(AppColumn::UserId.eq(actor.id))
        .order_by_desc(AppColumn::CreatedAt)
        .order_by_desc(AppColumn::Id);
    fetch_page(&ctx.db, select, page).await
}

/// One of the caller's applications. Someone else's, or a malformed id, is `404` (BOLA).
///
/// # Errors
/// `not_found`, database errors.
pub async fn get_my_application(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
) -> Result<speaker_applications::Model, AppError> {
    let pid = parse_pid(pid)?;
    speaker_applications::Entity::find()
        .filter(AppColumn::Pid.eq(pid))
        .filter(AppColumn::UserId.eq(actor.id))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)
}

// ---------------------------------------------------------------------------------------------
// profiles
// ---------------------------------------------------------------------------------------------

/// The caller's speaker profile.
///
/// # Errors
/// `forbidden` when the caller is not a speaker, `not_found` when a speaker has no profile.
pub async fn get_my_profile(
    ctx: &AppContext,
    actor: &Actor,
) -> Result<speaker_profiles::Model, AppError> {
    if !policies::can_edit_own_speaker_profile(actor.role) {
        return Err(AppError::Forbidden);
    }
    speaker_profiles::Model::find_by_user_id(&ctx.db, actor.id)
        .await?
        .ok_or(AppError::NotFound)
}

/// Update the caller's profile. Lock order: user (`FOR SHARE`) then profile (`FOR UPDATE`).
///
/// `speaker_profiles` is not in 5.6's list and is always taken after `users`. No other path locks
/// a profile before a user (approve upserts the profile after locking application and user;
/// revoke/suspend lock only `users`), so there is no cycle.
///
/// # Errors
/// `forbidden`, `account_suspended`, `not_found`, database errors.
pub async fn update_my_profile(
    ctx: &AppContext,
    actor: &Actor,
    patch: ProfilePatch,
) -> Result<speaker_profiles::Model, AppError> {
    let tx = begin_locking_tx(&ctx.db).await?;
    let user = users::Model::find_by_id_for_share(&tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if user.account_status()? == AccountStatus::Suspended {
        return Err(AppError::AccountSuspended);
    }
    if !policies::can_edit_own_speaker_profile(user.role()?) {
        return Err(AppError::Forbidden);
    }
    let profile = speaker_profiles::Model::find_by_user_id_for_update(&tx, user.id)
        .await?
        .ok_or(AppError::NotFound)?;
    if patch.is_empty() {
        return Ok(profile);
    }
    let mut am = profile.into_active_model();
    if let Some(v) = patch.headline {
        am.headline = Set(v);
    }
    if let Some(v) = patch.bio {
        am.bio = Set(v);
    }
    if let Some(v) = patch.expertise {
        am.expertise = Set(v);
    }
    if let Some(v) = patch.links {
        am.links = Set(v);
    }
    let updated = am.update(&tx).await?;
    tx.commit().await?;
    Ok(updated)
}

async fn has_non_draft_event<C: sea_orm::ConnectionTrait>(
    db: &C,
    user_id: i64,
) -> Result<bool, AppError> {
    use crate::models::events::{Column, Entity, EventStatus};
    // Existence only: select the id, not the whole row (description is up to 20 000 chars).
    Ok(Entity::find()
        .select_only()
        .column(Column::Id)
        .filter(Column::SpeakerId.eq(user_id))
        .filter(Column::Status.ne(EventStatus::Draft.as_str()))
        .into_tuple::<i64>()
        .one(db)
        .await?
        .is_some())
}

/// Public profile of a speaker.
///
/// # Errors
/// `not_found` unless the user has a profile and either currently has role `speaker` or is the
/// speaker of at least one event that is not a draft (E12).
pub async fn public_profile(
    ctx: &AppContext,
    user_pid: &str,
) -> Result<(users::Model, speaker_profiles::Model), AppError> {
    let pid = parse_pid(user_pid)?;
    let user = users::Entity::find()
        .filter(users::Column::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let profile = speaker_profiles::Model::find_by_user_id(&ctx.db, user.id)
        .await?
        .ok_or(AppError::NotFound)?;
    // E12 / FR-SPK-08: a current speaker, or anyone who is the speaker of a non-draft event.
    if user.role()? != Role::Speaker && !has_non_draft_event(&ctx.db, user.id).await? {
        return Err(AppError::NotFound);
    }
    Ok((user, profile))
}

// ---------------------------------------------------------------------------------------------
// admin review
// ---------------------------------------------------------------------------------------------

/// The review queue with each applicant.
///
/// # Errors
/// `forbidden`, database errors.
pub async fn admin_list_applications(
    ctx: &AppContext,
    actor: &Actor,
    status: ApplicationStatus,
    sort: ApplicationSort,
    page: &PageParams,
) -> Result<PageResponse<ApplicationDetail>, AppError> {
    require_reviewer(actor)?;
    let select = speaker_applications::Entity::find().filter(AppColumn::Status.eq(status.as_str()));
    let select = match sort {
        ApplicationSort::CreatedAtAsc => select
            .order_by_asc(AppColumn::CreatedAt)
            .order_by_asc(AppColumn::Id),
        ApplicationSort::CreatedAtDesc => select
            .order_by_desc(AppColumn::CreatedAt)
            .order_by_desc(AppColumn::Id),
    };
    let rows = fetch_page(&ctx.db, select, page).await?;
    // Applicants and reviewers in one batched query.
    let ids: Vec<i64> = rows
        .page
        .iter()
        .flat_map(|a| std::iter::once(a.user_id).chain(a.reviewed_by))
        .collect();
    let people: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(ids))
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();
    let mut data = Vec::with_capacity(rows.page.len());
    for app in rows.page {
        let applicant = people
            .get(&app.user_id)
            .cloned()
            .ok_or_else(|| AppError::Internal("application without applicant".to_string()))?;
        let reviewer = app.reviewed_by.and_then(|id| people.get(&id).cloned());
        data.push((app, applicant, reviewer));
    }
    Ok(PageResponse {
        page: data,
        meta: rows.meta,
    })
}

/// An application with its applicant and (when reviewed) reviewer.
pub type ApplicationDetail = (
    speaker_applications::Model,
    users::Model,
    Option<users::Model>,
);

/// One application with its applicant and (when reviewed) reviewer.
///
/// # Errors
/// `forbidden`, `not_found`, database errors.
pub async fn admin_get_application(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
) -> Result<ApplicationDetail, AppError> {
    require_reviewer(actor)?;
    let pid = parse_pid(pid)?;
    let app = speaker_applications::Entity::find()
        .filter(AppColumn::Pid.eq(pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    let applicant = users::Entity::find_by_id(app.user_id)
        .one(&ctx.db)
        .await?
        .ok_or_else(|| AppError::Internal("application without applicant".to_string()))?;
    let reviewer = match app.reviewed_by {
        Some(id) => users::Entity::find_by_id(id).one(&ctx.db).await?,
        None => None,
    };
    Ok((app, applicant, reviewer))
}

/// Approve an application (design 9.3): application, applicant role and profile change in one
/// transaction. Approving an approved application is a no-op `200`.
///
/// # Errors
/// `forbidden`, `not_found`, `application_not_pending`, `applicant_not_active`, database errors.
pub async fn approve(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
    note: Option<String>,
) -> Result<speaker_applications::Model, AppError> {
    require_reviewer(actor)?;
    let pid = parse_pid(pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let app = speaker_applications::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    match app.status_enum()? {
        ApplicationStatus::Approved => return Ok(app),
        ApplicationStatus::Rejected => return Err(AppError::ApplicationNotPending),
        ApplicationStatus::Pending => {}
    }
    let applicant = users::Model::find_by_id_for_update(&tx, app.user_id)
        .await?
        .ok_or_else(|| AppError::Internal("application without applicant".to_string()))?;
    if applicant.account_status()? != AccountStatus::Active || applicant.role()? != Role::User {
        return Err(AppError::ApplicantNotActive);
    }

    let stamp = now();
    let (app_id, headline, bio, expertise, links) = (
        app.id,
        app.headline.clone(),
        app.bio.clone(),
        app.expertise.clone(),
        app.links.clone(),
    );
    let mut am = app.into_active_model();
    am.status = Set(ApplicationStatus::Approved.as_str().to_string());
    am.reviewed_by = Set(Some(actor.id));
    am.reviewed_at = Set(Some(stamp));
    am.review_note = Set(note);
    let approved = am.update(&tx).await?;

    // 7.11: the role is read from the database on every request, so no `token_version` change.
    let applicant_id = applicant.id;
    let mut user_am = applicant.into_active_model();
    user_am.role = Set(Role::Speaker.as_str().to_string());
    user_am.updated_at = Set(stamp);
    user_am.update(&tx).await?;

    // `Entity::insert` skips `before_save`, so both timestamps are explicit here.
    let profile = speaker_profiles::ActiveModel {
        user_id: Set(applicant_id),
        headline: Set(headline),
        bio: Set(bio),
        expertise: Set(expertise),
        links: Set(links),
        source_application_id: Set(Some(app_id)),
        created_at: Set(stamp),
        updated_at: Set(stamp),
        ..Default::default()
    };
    speaker_profiles::Entity::insert(profile)
        .on_conflict(
            OnConflict::column(ProfileColumn::UserId)
                .update_columns([
                    ProfileColumn::Headline,
                    ProfileColumn::Bio,
                    ProfileColumn::Expertise,
                    ProfileColumn::Links,
                    ProfileColumn::SourceApplicationId,
                    ProfileColumn::UpdatedAt,
                ])
                .to_owned(),
        )
        .exec(&tx)
        .await?;
    tx.commit().await?;
    tracing::info!(
        actor_pid = %actor.pid,
        application_pid = %approved.pid,
        "speaker application approved"
    );
    Ok(approved)
}

/// Reject an application. Rejecting a rejected application is a no-op `200`. Users are untouched.
///
/// # Errors
/// `forbidden`, `not_found`, `application_not_pending`, database errors.
pub async fn reject(
    ctx: &AppContext,
    actor: &Actor,
    pid: &str,
    note: String,
) -> Result<speaker_applications::Model, AppError> {
    require_reviewer(actor)?;
    let pid = parse_pid(pid)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let app = speaker_applications::Model::find_by_pid_for_update(&tx, pid)
        .await?
        .ok_or(AppError::NotFound)?;
    match app.status_enum()? {
        ApplicationStatus::Rejected => return Ok(app),
        ApplicationStatus::Approved => return Err(AppError::ApplicationNotPending),
        ApplicationStatus::Pending => {}
    }
    let mut am = app.into_active_model();
    am.status = Set(ApplicationStatus::Rejected.as_str().to_string());
    am.reviewed_by = Set(Some(actor.id));
    am.reviewed_at = Set(Some(now()));
    am.review_note = Set(Some(note));
    let rejected = am.update(&tx).await?;
    tx.commit().await?;
    tracing::info!(
        actor_pid = %actor.pid,
        application_pid = %rejected.pid,
        "speaker application rejected"
    );
    Ok(rejected)
}
