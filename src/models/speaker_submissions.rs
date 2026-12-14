//! Speaker submission model (design 6.6). Holds speaker proposal content, bio, tags,
//! and admin review metadata in a 1:1 relationship with an event participation of type `speaker`.

use std::collections::HashSet;

use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, sea_query::Expr, Condition, DatabaseTransaction, QuerySelect,
};
use uuid::Uuid;

pub use super::_entities::speaker_submissions::{self, ActiveModel, Column, Entity, Model};
use crate::{errors::AppError, extractors::listing::parse_vn_search_patterns};

pub const TOPIC_TITLE_MIN_LENGTH: usize = 3;
pub const TOPIC_TITLE_MAX_LENGTH: usize = 200;
pub const TOPIC_DESCRIPTION_MAX_LENGTH: usize = 5000;
pub const SPEAKER_BIO_MAX_LENGTH: usize = 2000;
pub const NOTES_TO_ADMIN_MAX_LENGTH: usize = 2000;
pub const REVIEW_NOTE_MIN_LENGTH: usize = 1;
pub const REVIEW_NOTE_MAX_LENGTH: usize = 1000;
pub const MAX_TAGS_COUNT: usize = 10;
pub const MIN_DURATION_MINUTES: i32 = 5;
pub const MAX_DURATION_MINUTES: i32 = 480;
pub const SESSION_ROOM_MAX_LENGTH: usize = 120;
pub const MAX_DISPLAY_ORDER: i32 = 10_000;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            this.pid = ActiveValue::Set(Uuid::new_v4());
        } else {
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Find submission by public UUID.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// `SELECT ... FOR UPDATE` by public UUID.
    pub async fn find_by_pid_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Find submission by `participation_id`.
    pub async fn find_by_participation_id<C: ConnectionTrait>(
        db: &C,
        participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by `participation_id`.
    pub async fn find_by_participation_id_for_update(
        tx: &DatabaseTransaction,
        participation_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ParticipationId.eq(participation_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Count currently `approved` speaker submissions on `event_id` whose scheduled session window
    /// `[session_starts_at, session_ends_at]` falls outside `[event_starts_at, event_ends_at]`
    /// (`API-32` guard). Unscheduled talks (`session_starts_at IS NULL`) and unapproved/withdrawn
    /// submissions do not count.
    pub async fn count_out_of_bounds_approved_sessions<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        event_starts_at: chrono::DateTime<chrono::Utc>,
        event_ends_at: chrono::DateTime<chrono::Utc>,
    ) -> ModelResult<i64> {
        use super::_entities::event_participations;
        use sea_orm::Condition;

        let count = Entity::find()
            .inner_join(event_participations::Entity)
            .filter(event_participations::Column::EventId.eq(event_id))
            .filter(event_participations::Column::ParticipationType.eq("speaker"))
            .filter(event_participations::Column::Status.eq("approved"))
            .filter(Column::SessionStartsAt.is_not_null())
            .filter(
                Condition::any()
                    .add(Column::SessionStartsAt.lt(event_starts_at.fixed_offset()))
                    .add(Column::SessionEndsAt.gt(event_ends_at.fixed_offset())),
            )
            .count(db)
            .await?;
        Ok(i64::try_from(count).unwrap_or(i64::MAX))
    }

    /// Finding 6 Vietnamese accent-insensitive / case-insensitive `q` filter for admin speaker
    /// queue search (`API-38`): matches `topic_title`, any element of `tags`, applicant
    /// `users.name` / `lower(users.email)`, or `events.title`. Requires `event_participations`,
    /// `events`, and `users` to be joined on the query.
    ///
    /// # Errors
    /// Returns `AppError::ValidationFailed` if `q` folds to fewer than 2 non-combining chars.
    pub fn vn_search_condition(q: &str) -> Result<Condition, AppError> {
        let (folded_pattern, raw_pattern) = parse_vn_search_patterns(q)?;
        Ok(Condition::any()
            .add(Expr::cust_with_values(
                r#"public.f_vn_fold("speaker_submissions"."topic_title") LIKE $1 ESCAPE chr(92)"#,
                [folded_pattern.clone()],
            ))
            .add(Expr::cust_with_values(
                r#"EXISTS (SELECT 1 FROM unnest("speaker_submissions"."tags") AS t(tag) WHERE public.f_vn_fold(t.tag) LIKE $1 ESCAPE chr(92))"#,
                [folded_pattern.clone()],
            ))
            .add(Expr::cust_with_values(
                r#"public.f_vn_fold("users"."name") LIKE $1 ESCAPE chr(92)"#,
                [folded_pattern.clone()],
            ))
            .add(Expr::cust_with_values(
                r#"lower("users"."email") LIKE $1 ESCAPE chr(92)"#,
                [raw_pattern],
            ))
            .add(Expr::cust_with_values(
                r#"public.f_vn_fold("events"."title") LIKE $1 ESCAPE chr(92)"#,
                [folded_pattern],
            )))
    }

    /// Insert a new speaker proposal submission row inside an active transaction (`API-21`).
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_proposal<C: ConnectionTrait>(
        db: &C,
        row: NewSubmissionRow,
    ) -> ModelResult<Self> {
        let sub_model = ActiveModel {
            pid: sea_orm::ActiveValue::Set(Uuid::new_v4()),
            participation_id: sea_orm::ActiveValue::Set(row.participation_id),
            participation_type: sea_orm::ActiveValue::Set("speaker".to_string()),
            topic_title: sea_orm::ActiveValue::Set(row.topic_title),
            topic_description: sea_orm::ActiveValue::Set(row.topic_description),
            speaker_bio: sea_orm::ActiveValue::Set(row.speaker_bio),
            tags: sea_orm::ActiveValue::Set(row.tags),
            estimated_duration_minutes: sea_orm::ActiveValue::Set(row.estimated_duration_minutes),
            notes_to_admin: sea_orm::ActiveValue::Set(row.notes_to_admin),
            submitted_at: sea_orm::ActiveValue::Set(row.submitted_at),
            reviewed_by: sea_orm::ActiveValue::Set(None),
            reviewed_at: sea_orm::ActiveValue::Set(None),
            review_note: sea_orm::ActiveValue::Set(None),
            speaker_share_slides: sea_orm::ActiveValue::Set(row.speaker_share_slides),
            speaker_allow_public_slides: sea_orm::ActiveValue::Set(
                row.speaker_share_slides && row.speaker_allow_public_slides,
            ),
            topic_request_id: sea_orm::ActiveValue::Set(row.topic_request_id),
            ..Default::default()
        };
        Ok(sea_orm::ActiveModelTrait::insert(sub_model, db).await?)
    }
}

/// Validate, trim, and deduplicate proposal topic tags case-insensitively.
///
/// # Errors
/// Returns `AppError::ValidationFailed` if any tag falls outside `2..=50` characters or more
/// than `MAX_TAGS_COUNT` distinct tags remain.
pub fn sanitize_tags(input: Vec<String>) -> Result<Vec<String>, AppError> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for tag in input {
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            continue;
        }
        let len = trimmed.chars().count();
        if !(2..=50).contains(&len) {
            return Err(AppError::validation(
                "tags",
                "invalid_tag_length",
                "Each tag must be between 2 and 50 characters.",
            ));
        }
        if seen.insert(trimmed.to_lowercase()) {
            unique.push(trimmed.to_string());
        }
    }
    if unique.len() > MAX_TAGS_COUNT {
        return Err(AppError::validation(
            "tags",
            "too_many_items",
            "A maximum of 10 tags is allowed.",
        ));
    }
    Ok(unique)
}

/// Inputs for inserting a new `speaker_submissions` row (`API-21`).
#[derive(Debug, Clone)]
pub struct NewSubmissionRow {
    pub participation_id: i64,
    pub topic_title: String,
    pub topic_description: Option<String>,
    pub speaker_bio: Option<String>,
    pub tags: Vec<String>,
    pub estimated_duration_minutes: Option<i32>,
    pub notes_to_admin: Option<String>,
    pub speaker_share_slides: bool,
    pub speaker_allow_public_slides: bool,
    pub topic_request_id: Option<i64>,
    pub submitted_at: DateTimeWithTimeZone,
}

/// Editable content fields for an existing pending / revision-requested proposal (`API-24`).
#[derive(Debug, Default)]
pub struct ProposalContentPatch {
    pub topic_title: Option<String>,
    pub topic_description: Option<Option<String>>,
    pub speaker_bio: Option<Option<String>>,
    pub tags: Option<Vec<String>>,
    pub estimated_duration_minutes: Option<Option<i32>>,
    pub notes_to_admin: Option<Option<String>>,
    pub speaker_share_slides: Option<bool>,
    pub speaker_allow_public_slides: Option<bool>,
}

/// Admin schedule slot, two-party slide-sharing, and post-event resource moderation (`API-73`).
#[derive(Debug, Clone)]
pub struct ScheduleAndSharingUpdate {
    pub session_starts_at: Option<DateTimeWithTimeZone>,
    pub session_ends_at: Option<DateTimeWithTimeZone>,
    pub session_room: Option<Option<String>>,
    pub display_order: Option<i32>,
    pub admin_share_slides_approved: Option<bool>,
    pub admin_public_slides_approved: Option<bool>,
    pub recording_url: Option<Option<String>>,
    pub repo_url: Option<Option<String>>,
    pub resources_locked_by_admin: Option<bool>,
}

impl ActiveModel {
    /// Persist `updated_at = now` on a locked `speaker_submissions` row.
    ///
    /// # Errors
    /// A database error.
    pub async fn touch_updated_at<C: ConnectionTrait>(
        mut self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Clear `admin_share_slides_approved` and `admin_public_slides_approved` when an active slide
    /// deck is replaced or deleted (`ADR-022`).
    ///
    /// # Errors
    /// A database error.
    pub async fn reset_admin_slide_sharing<C: ConnectionTrait>(
        mut self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.admin_share_slides_approved = sea_orm::ActiveValue::Set(false);
        self.admin_public_slides_approved = sea_orm::ActiveValue::Set(false);
        self.touch_updated_at(db, now).await
    }

    /// Update owner-editable proposal content fields and validate/sanitize `tags` (`API-24`).
    ///
    /// # Errors
    /// Returns `AppError::ValidationFailed` for invalid `tags` or `AppError` on database failure.
    pub async fn apply_content_patch<C: ConnectionTrait>(
        mut self,
        db: &C,
        patch: ProposalContentPatch,
        now: DateTimeWithTimeZone,
    ) -> Result<Model, AppError> {
        if let Some(title) = patch.topic_title {
            self.topic_title = sea_orm::ActiveValue::Set(title);
        }
        if let Some(desc) = patch.topic_description {
            self.topic_description = sea_orm::ActiveValue::Set(desc);
        }
        if let Some(bio) = patch.speaker_bio {
            self.speaker_bio = sea_orm::ActiveValue::Set(bio);
        }
        if let Some(tags) = patch.tags {
            let cleaned = sanitize_tags(tags)?;
            self.tags = sea_orm::ActiveValue::Set(cleaned);
        }
        if let Some(dur) = patch.estimated_duration_minutes {
            self.estimated_duration_minutes = sea_orm::ActiveValue::Set(dur);
        }
        if let Some(notes) = patch.notes_to_admin {
            self.notes_to_admin = sea_orm::ActiveValue::Set(notes);
        }
        if let Some(share) = patch.speaker_share_slides {
            self.speaker_share_slides = sea_orm::ActiveValue::Set(share);
            if !share {
                self.speaker_allow_public_slides = sea_orm::ActiveValue::Set(false);
            }
        }
        if let Some(allow_public) = patch.speaker_allow_public_slides {
            self.speaker_allow_public_slides = sea_orm::ActiveValue::Set(allow_public);
        }
        self.touch_updated_at(db, now).await.map_err(Into::into)
    }

    /// Record an admin review outcome (`approve`, `reject`, `revoke`, `request_changes`).
    ///
    /// Preserves the prior `review_note` when `review_note` is `None`.
    ///
    /// # Errors
    /// A database error.
    /// Record admin approval metadata (`reviewed_*`, `reviewed_from_status`, and preserved `approved_*`).
    ///
    /// # Errors
    /// A database error.
    pub async fn record_approval<C: ConnectionTrait>(
        mut self,
        db: &C,
        reviewer_id: i64,
        review_note: Option<String>,
        from_status: &str,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.reviewed_by = sea_orm::ActiveValue::Set(Some(reviewer_id));
        self.reviewed_at = sea_orm::ActiveValue::Set(Some(now));
        if let Some(note) = &review_note {
            self.review_note = sea_orm::ActiveValue::Set(Some(note.clone()));
            self.approval_note = sea_orm::ActiveValue::Set(Some(note.clone()));
        }
        self.approved_by = sea_orm::ActiveValue::Set(Some(reviewer_id));
        self.approved_at = sea_orm::ActiveValue::Set(Some(now));
        self.reviewed_from_status = sea_orm::ActiveValue::Set(Some(from_status.to_string()));
        self.touch_updated_at(db, now).await
    }

    /// Record admin reject / revoke / request-changes metadata while preserving any prior
    /// approval metadata (`approved_by`, `approved_at`, `approval_note`).
    ///
    /// # Errors
    /// A database error.
    pub async fn record_decision<C: ConnectionTrait>(
        mut self,
        db: &C,
        reviewer_id: i64,
        review_note: Option<String>,
        from_status: &str,
        next_revision_count: Option<i32>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.reviewed_by = sea_orm::ActiveValue::Set(Some(reviewer_id));
        self.reviewed_at = sea_orm::ActiveValue::Set(Some(now));
        if let Some(note) = review_note {
            self.review_note = sea_orm::ActiveValue::Set(Some(note));
        }
        self.reviewed_from_status = sea_orm::ActiveValue::Set(Some(from_status.to_string()));
        if let Some(rev) = next_revision_count {
            self.revision_count = sea_orm::ActiveValue::Set(rev);
        }
        self.touch_updated_at(db, now).await
    }

    pub async fn record_review<C: ConnectionTrait>(
        mut self,
        db: &C,
        reviewer_id: i64,
        review_note: Option<String>,
        next_revision_count: Option<i32>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.reviewed_by = sea_orm::ActiveValue::Set(Some(reviewer_id));
        self.reviewed_at = sea_orm::ActiveValue::Set(Some(now));
        if let Some(note) = review_note {
            self.review_note = sea_orm::ActiveValue::Set(Some(note));
        }
        if let Some(rev) = next_revision_count {
            self.revision_count = sea_orm::ActiveValue::Set(rev);
        }
        self.touch_updated_at(db, now).await
    }

    /// Update owner `speaker_share_slides` and optional `speaker_allow_public_slides`
    /// preferences (`API-74`, `P4-F02`).
    ///
    /// Turning `speaker_share_slides` off automatically clears `speaker_allow_public_slides` so the
    /// DB invariant `NOT (speaker_allow_public_slides AND NOT speaker_share_slides)` holds.
    ///
    /// # Errors
    /// A database error.
    pub async fn set_owner_slide_sharing<C: ConnectionTrait>(
        mut self,
        db: &C,
        speaker_share_slides: bool,
        speaker_allow_public_slides: Option<bool>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.speaker_share_slides = sea_orm::ActiveValue::Set(speaker_share_slides);
        if !speaker_share_slides {
            self.speaker_allow_public_slides = sea_orm::ActiveValue::Set(false);
        } else if let Some(allow_public) = speaker_allow_public_slides {
            self.speaker_allow_public_slides = sea_orm::ActiveValue::Set(allow_public);
        }
        self.touch_updated_at(db, now).await
    }

    /// Update owner `recording_url` and `repo_url` links (`API-129`).
    ///
    /// # Errors
    /// A database error.
    pub async fn set_owner_resources<C: ConnectionTrait>(
        mut self,
        db: &C,
        recording_url: Option<Option<String>>,
        repo_url: Option<Option<String>>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        if let Some(val) = recording_url {
            self.recording_url = sea_orm::ActiveValue::Set(val);
        }
        if let Some(val) = repo_url {
            self.repo_url = sea_orm::ActiveValue::Set(val);
        }
        self.touch_updated_at(db, now).await
    }

    /// Persist admin schedule slot, slide-sharing approval, and resource moderation (`API-73`).
    ///
    /// # Errors
    /// A database error.
    pub async fn apply_schedule_and_sharing<C: ConnectionTrait>(
        mut self,
        db: &C,
        update: ScheduleAndSharingUpdate,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.session_starts_at = sea_orm::ActiveValue::Set(update.session_starts_at);
        self.session_ends_at = sea_orm::ActiveValue::Set(update.session_ends_at);
        if let Some(room_opt) = update.session_room {
            self.session_room = sea_orm::ActiveValue::Set(room_opt);
        }
        if let Some(order) = update.display_order {
            self.display_order = sea_orm::ActiveValue::Set(order);
        }
        if let Some(approved) = update.admin_share_slides_approved {
            self.admin_share_slides_approved = sea_orm::ActiveValue::Set(approved);
            if !approved {
                self.admin_public_slides_approved = sea_orm::ActiveValue::Set(false);
            }
        }
        if let Some(public_approved) = update.admin_public_slides_approved {
            self.admin_public_slides_approved = sea_orm::ActiveValue::Set(public_approved);
        }
        if let Some(recording_url) = update.recording_url {
            self.recording_url = sea_orm::ActiveValue::Set(recording_url);
        }
        if let Some(repo_url) = update.repo_url {
            self.repo_url = sea_orm::ActiveValue::Set(repo_url);
        }
        if let Some(locked) = update.resources_locked_by_admin {
            self.resources_locked_by_admin = sea_orm::ActiveValue::Set(locked);
        }
        self.touch_updated_at(db, now).await
    }
}

/// Approved public speaker submission paired with its parent event (`API-110`).
#[derive(Debug, Clone)]
pub struct PortfolioTalkRow {
    pub submission: Model,
    pub event: super::_entities::events::Model,
}

impl Model {
    /// Returns `true` when `user_id` holds at least one `approved` speaker submission on any
    /// non-draft event (`published`, `completed`, or `cancelled`) — gates `API-111`.
    ///
    /// # Errors
    /// A database error.
    pub async fn has_approved_non_draft_speaker_talk<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<bool> {
        use std::collections::HashSet;
        let _ = HashSet::<i64>::new;
        use super::_entities::{event_participations, events};
        use super::events::EventStatus;
        use sea_orm::{JoinType, QuerySelect, RelationTrait};

        let found: Option<i64> = Entity::find()
            .select_only()
            .column(Column::Id)
            .join(
                JoinType::InnerJoin,
                speaker_submissions::Relation::EventParticipations.def(),
            )
            .join(
                JoinType::InnerJoin,
                event_participations::Relation::Events.def(),
            )
            .filter(event_participations::Column::UserId.eq(user_id))
            .filter(event_participations::Column::ParticipationType.eq("speaker"))
            .filter(event_participations::Column::Status.eq("approved"))
            .filter(events::Column::Status.ne(EventStatus::Draft.as_str()))
            .limit(1)
            .into_tuple()
            .one(db)
            .await?;
        Ok(found.is_some())
    }

    /// Batch-returns the subset of `user_ids` who have at least one `approved` speaker submission
    /// on a `published` or `completed` event (used for `has_portfolio` on `Cancelled` events).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_ids_with_approved_public_talks<C: ConnectionTrait>(
        db: &C,
        user_ids: &[i64],
    ) -> ModelResult<std::collections::HashSet<i64>> {
        if user_ids.is_empty() {
            return Ok(std::collections::HashSet::new());
        }
        use super::_entities::{event_participations, events};
        use super::events::EventStatus;
        use sea_orm::{JoinType, QuerySelect, RelationTrait};

        let ids: Vec<i64> = Entity::find()
            .select_only()
            .column(event_participations::Column::UserId)
            .distinct()
            .join(
                JoinType::InnerJoin,
                speaker_submissions::Relation::EventParticipations.def(),
            )
            .join(
                JoinType::InnerJoin,
                event_participations::Relation::Events.def(),
            )
            .filter(event_participations::Column::UserId.is_in(user_ids.iter().copied()))
            .filter(event_participations::Column::ParticipationType.eq("speaker"))
            .filter(event_participations::Column::Status.eq("approved"))
            .filter(events::Column::Status.is_in([
                EventStatus::Published.as_str(),
                EventStatus::Completed.as_str(),
            ]))
            .into_tuple()
            .all(db)
            .await?;
        let mut set: std::collections::HashSet<i64> = ids.into_iter().collect();
        let co_ids =
            super::speaker_submission_co_speakers::Model::find_ids_with_approved_public_talks(
                db, user_ids,
            )
            .await?;
        set.extend(co_ids);
        Ok(set)
    }

    /// Lists all `approved` speaker submissions for `user_id` on `published` or `completed` events,
    /// ordered newest event/session first (`events.starts_at DESC, COALESCE(session_starts_at, events.starts_at) DESC, id DESC`).
    ///
    /// # Errors
    /// A database error.
    pub async fn list_approved_public_portfolio_talks<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> ModelResult<Vec<PortfolioTalkRow>> {
        use std::collections::HashMap;

        use super::_entities::{event_participations, events};
        use super::events::EventStatus;
        use sea_orm::{
            sea_query::{Expr, Func},
            JoinType, Order, QueryOrder, RelationTrait,
        };

        let effective_session_ts = Func::coalesce([
            Expr::col((Entity, Column::SessionStartsAt)),
            Expr::col((events::Entity, events::Column::StartsAt)),
        ]);

        let rows = Entity::find()
            .join(
                JoinType::InnerJoin,
                speaker_submissions::Relation::EventParticipations.def(),
            )
            .join(
                JoinType::InnerJoin,
                event_participations::Relation::Events.def(),
            )
            .select_also(event_participations::Entity)
            .filter(event_participations::Column::UserId.eq(user_id))
            .filter(event_participations::Column::ParticipationType.eq("speaker"))
            .filter(event_participations::Column::Status.eq("approved"))
            .filter(events::Column::Status.is_in([
                EventStatus::Published.as_str(),
                EventStatus::Completed.as_str(),
            ]))
            .order_by_desc(events::Column::StartsAt)
            .order_by(effective_session_ts, Order::Desc)
            .order_by_desc(Column::Id)
            .all(db)
            .await?;

        let event_ids: Vec<i64> = rows
            .iter()
            .filter_map(|(_, p)| p.as_ref().map(|part| part.event_id))
            .collect();
        if event_ids.is_empty() {
            return Ok(Vec::new());
        }

        let events_map: HashMap<i64, events::Model> = events::Entity::find()
            .filter(events::Column::Id.is_in(event_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|e| (e.id, e))
            .collect();

        let mut combined: Vec<PortfolioTalkRow> = rows
            .into_iter()
            .filter_map(|(sub, part)| {
                let part = part?;
                let event = events_map.get(&part.event_id)?.clone();
                Some(PortfolioTalkRow {
                    submission: sub,
                    event,
                })
            })
            .collect();

        let co_talks = super::speaker_submission_co_speakers::Entity::find()
            .filter(super::speaker_submission_co_speakers::Column::UserId.eq(user_id))
            .filter(
                super::speaker_submission_co_speakers::Column::Status
                    .eq(super::speaker_submission_co_speakers::STATUS_ACCEPTED),
            )
            .all(db)
            .await?;
        if !co_talks.is_empty() {
            let co_sub_ids: Vec<i64> = co_talks.iter().map(|c| c.submission_id).collect();
            let co_rows = Entity::find()
                .join(
                    JoinType::InnerJoin,
                    speaker_submissions::Relation::EventParticipations.def(),
                )
                .join(
                    JoinType::InnerJoin,
                    event_participations::Relation::Events.def(),
                )
                .select_also(event_participations::Entity)
                .filter(Column::Id.is_in(co_sub_ids))
                .filter(event_participations::Column::ParticipationType.eq("speaker"))
                .filter(event_participations::Column::Status.eq("approved"))
                .filter(events::Column::Status.is_in([
                    EventStatus::Published.as_str(),
                    EventStatus::Completed.as_str(),
                ]))
                .all(db)
                .await?;
            let co_ev_ids: Vec<i64> = co_rows
                .iter()
                .filter_map(|(_, p)| p.as_ref().map(|part| part.event_id))
                .collect();
            if !co_ev_ids.is_empty() {
                let co_events_map: HashMap<i64, events::Model> = events::Entity::find()
                    .filter(events::Column::Id.is_in(co_ev_ids))
                    .all(db)
                    .await?
                    .into_iter()
                    .map(|e| (e.id, e))
                    .collect();
                let mut seen_sub_ids: std::collections::HashSet<i64> =
                    combined.iter().map(|r| r.submission.id).collect();
                for (sub, part) in co_rows {
                    if let (Some(part), true) = (part, seen_sub_ids.insert(sub.id)) {
                        if let Some(event) = co_events_map.get(&part.event_id) {
                            combined.push(PortfolioTalkRow {
                                submission: sub,
                                event: event.clone(),
                            });
                        }
                    }
                }
            }
            combined.sort_by(|a, b| {
                let a_sess = a.submission.session_starts_at.unwrap_or(a.event.starts_at);
                let b_sess = b.submission.session_starts_at.unwrap_or(b.event.starts_at);
                b.event
                    .starts_at
                    .cmp(&a.event.starts_at)
                    .then_with(|| b_sess.cmp(&a_sess))
                    .then_with(|| b.submission.id.cmp(&a.submission.id))
            });
        }

        Ok(combined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_tags_trims_deduplicates_case_insensitively_and_skips_empty() {
        let cleaned = sanitize_tags(vec![
            "   ".into(),
            " Rust ".into(),
            "rust".into(),
            "Async IO".into(),
            "async io".into(),
            "".into(),
        ])
        .unwrap();
        assert_eq!(cleaned, vec!["Rust", "Async IO"]);
    }

    #[test]
    fn sanitize_tags_rejects_short_long_and_excess_items() {
        let short = sanitize_tags(vec!["x".into()]).unwrap_err();
        assert!(
            matches!(short, AppError::ValidationFailed(v) if v["tags"][0]["code"] == "invalid_tag_length")
        );

        let long = sanitize_tags(vec!["a".repeat(51)]).unwrap_err();
        assert!(
            matches!(long, AppError::ValidationFailed(v) if v["tags"][0]["code"] == "invalid_tag_length")
        );

        assert!(sanitize_tags(vec!["ab".into(), "a".repeat(50)]).is_ok());

        let exact_max: Vec<String> = (0..MAX_TAGS_COUNT).map(|i| format!("tag-{i:02}")).collect();
        assert_eq!(sanitize_tags(exact_max).unwrap().len(), MAX_TAGS_COUNT);

        let too_many: Vec<String> = (0..=MAX_TAGS_COUNT)
            .map(|i| format!("tag-{i:02}"))
            .collect();
        let err = sanitize_tags(too_many).unwrap_err();
        assert!(
            matches!(err, AppError::ValidationFailed(v) if v["tags"][0]["code"] == "too_many_items")
        );
    }
}
