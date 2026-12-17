//! Per-event attendee networking directory opt-in model (`P2-F02`).

use chrono::{DateTime, FixedOffset, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue::Set, ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, EntityTrait,
    FromQueryResult, QueryFilter, QuerySelect, Statement, Value,
};
use serde_json::Value as JsonValue;
use uuid::Uuid;

pub use super::_entities::event_directory_opt_ins::{
    self, ActiveModel, Column, Entity, Model, Relation,
};
use crate::models::profile_links::ProfilePlatform;
use crate::{
    errors::AppError,
    extractors::listing::{fold_vn_search, ilike_pattern},
    models::{
        tags::normalize_topic_tag_for_field,
        users::{CLOUD_EXPERIENCE_BANDS, OCCUPATION_STATUSES},
    },
};

pub const NETWORKING_NOTE_MAX_LEN: usize = 140;
pub const DEFAULT_DIRECTORY_PAGE_SIZE: u64 = 12;
pub const MAX_DIRECTORY_PAGE_SIZE: u64 = 24;
pub const MAX_DIRECTORY_SEARCH_LEN: usize = 80;

/// Active confirmed participation predicate against `edo.event_id` and `edo.user_id`.
const CONFIRMED_PARTICIPANT_SQL: &str = r#"(
  EXISTS (
    SELECT 1
    FROM event_participations ep
    WHERE ep.event_id = edo.event_id
      AND ep.user_id = edo.user_id
      AND (
        (ep.participation_type = 'attendee' AND ep.status = 'registered')
        OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
      )
  )
  OR EXISTS (
    SELECT 1
    FROM speaker_submission_co_speakers sscs
    INNER JOIN speaker_submissions ss ON ss.id = sscs.submission_id
    INNER JOIN event_participations sp_ep ON sp_ep.id = ss.participation_id
    WHERE sscs.event_id = edo.event_id
      AND sscs.user_id = edo.user_id
      AND sscs.status = 'accepted'
      AND sp_ep.participation_type = 'speaker'
      AND sp_ep.status = 'approved'
  )
)"#;

const IS_SPEAKER_SQL: &str = r#"EXISTS (
  SELECT 1
  FROM event_participations ep
  WHERE ep.event_id = edo.event_id
    AND ep.user_id = edo.user_id
    AND ep.participation_type = 'speaker'
    AND ep.status = 'approved'
)"#;

const IS_CO_SPEAKER_SQL: &str = r#"(
  EXISTS (
    SELECT 1
    FROM event_participations ep
    WHERE ep.event_id = edo.event_id
      AND ep.user_id = edo.user_id
      AND ep.participation_type = 'co_speaker'
      AND ep.status = 'approved'
  )
  OR EXISTS (
    SELECT 1
    FROM speaker_submission_co_speakers sscs
    INNER JOIN speaker_submissions ss ON ss.id = sscs.submission_id
    INNER JOIN event_participations sp_ep ON sp_ep.id = ss.participation_id
    WHERE sscs.event_id = edo.event_id
      AND sscs.user_id = edo.user_id
      AND sscs.status = 'accepted'
      AND sp_ep.participation_type = 'speaker'
      AND sp_ep.status = 'approved'
  )
)"#;

const IS_ATTENDEE_SQL: &str = r#"EXISTS (
  SELECT 1
  FROM event_participations ep
  WHERE ep.event_id = edo.event_id
    AND ep.user_id = edo.user_id
    AND ep.participation_type = 'attendee'
    AND ep.status = 'registered'
)"#;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        let now = Utc::now().fixed_offset();
        if insert {
            if this.pid.is_not_set() {
                this.pid = Set(Uuid::new_v4());
            }
            if this.created_at.is_not_set() {
                this.created_at = Set(now);
            }
            if this.updated_at.is_not_set() {
                this.updated_at = Set(now);
            }
        } else if this.updated_at.is_unchanged() {
            this.updated_at = Set(now);
        }
        Ok(this)
    }
}

/// Role filter supported on `GET /api/v1/events/{event_id}/directory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DirectoryRoleFilter {
    #[default]
    All,
    Speaker,
    CoSpeaker,
    Attendee,
}

impl DirectoryRoleFilter {
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("all") => Ok(Self::All),
            Some("speaker") => Ok(Self::Speaker),
            Some("co_speaker") => Ok(Self::CoSpeaker),
            Some("attendee") => Ok(Self::Attendee),
            Some(_) => Err(AppError::validation(
                "role",
                "invalid_role",
                "Role filter must be all, speaker, co_speaker, or attendee.",
            )),
        }
    }
}

/// Validated query filters for directory listing.
#[derive(Debug, Clone, Default)]
pub struct DirectoryQueryFilter {
    pub q_folded_pattern: Option<String>,
    pub role: DirectoryRoleFilter,
    pub experience: Option<String>,
    pub occupation: Option<String>,
    pub tag: Option<String>,
}

impl DirectoryQueryFilter {
    pub fn parse(
        q: Option<&str>,
        role: Option<&str>,
        experience: Option<&str>,
        occupation: Option<&str>,
        tag: Option<&str>,
    ) -> Result<Self, AppError> {
        let q_folded_pattern = parse_search_pattern(q)?;
        let role = DirectoryRoleFilter::parse(role)?;
        let experience = parse_experience_filter(experience)?;
        let occupation = parse_occupation_filter(occupation)?;
        let tag = match tag {
            Some(raw) if !raw.trim().is_empty() => normalize_topic_tag_for_field(raw, "tag")?,
            _ => None,
        };
        Ok(Self {
            q_folded_pattern,
            role,
            experience,
            occupation,
            tag,
        })
    }
}

/// Validate and trim an optional single-line networking note (`<= 140` chars, empty becomes `None`).
pub fn normalize_networking_note(raw: Option<String>) -> Result<Option<String>, AppError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    if text.chars().any(char::is_control) {
        return Err(AppError::validation(
            "networking_note",
            "invalid_networking_note",
            "Networking note must not contain line breaks or control characters.",
        ));
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > NETWORKING_NOTE_MAX_LEN {
        return Err(AppError::validation(
            "networking_note",
            "length",
            "Networking note must not exceed 140 characters.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

pub fn parse_search_pattern(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(input) = raw else {
        return Ok(None);
    };
    if input.chars().any(char::is_control) {
        return Err(AppError::validation(
            "q",
            "invalid_search",
            "Search query contains invalid control characters.",
        ));
    }
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_DIRECTORY_SEARCH_LEN {
        return Err(AppError::validation(
            "q",
            "length",
            "Search query must not exceed 80 characters.",
        ));
    }
    let folded = fold_vn_search(trimmed);
    if folded.is_empty() {
        return Ok(None);
    }
    Ok(Some(ilike_pattern(&folded)))
}

pub fn parse_experience_filter(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty() && *s != "all") else {
        return Ok(None);
    };
    if CLOUD_EXPERIENCE_BANDS.contains(&val) {
        Ok(Some(val.to_string()))
    } else {
        Err(AppError::validation(
            "experience",
            "invalid_experience",
            "Cloud experience filter must be lt_1, 1_3, 3_5, gt_5, or all.",
        ))
    }
}

pub fn parse_occupation_filter(raw: Option<&str>) -> Result<Option<String>, AppError> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty() && *s != "all") else {
        return Ok(None);
    };
    if OCCUPATION_STATUSES.contains(&val) {
        Ok(Some(val.to_string()))
    } else {
        Err(AppError::validation(
            "occupation",
            "invalid_occupation",
            "Occupation filter must be student, working, or all.",
        ))
    }
}

/// Strictly allowlisted database row projected for opted-in directory members.
#[derive(Debug, Clone, FromQueryResult)]
pub struct DirectoryMemberRow {
    pub member_pid: Uuid,
    pub name: String,
    pub has_avatar: bool,
    pub avatar_version: i64,
    pub is_speaker: bool,
    pub is_co_speaker: bool,
    pub is_attendee: bool,
    pub headline: Option<String>,
    pub job_title: Option<String>,
    pub company_name: Option<String>,
    pub occupation_status: Option<String>,
    pub cloud_experience_band: Option<String>,
    pub linkedin_url: Option<String>,
    pub github_url: Option<String>,
    pub focus_tags_json: JsonValue,
    pub networking_note: Option<String>,
}

#[derive(Debug, Clone, Default, FromQueryResult)]
pub struct DirectoryFacetSummaryRow {
    pub total_opted_in: i64,
    pub speaker_count: i64,
    pub attendee_count: i64,
    pub student_count: i64,
    pub working_count: i64,
    pub exp_lt_1_count: i64,
    pub exp_1_3_count: i64,
    pub exp_3_5_count: i64,
    pub exp_gt_5_count: i64,
}

#[derive(Debug, Clone, FromQueryResult)]
pub struct DirectoryTagCountRow {
    pub tag: String,
    pub count: i64,
}

#[derive(Debug, FromQueryResult)]
struct ExistsRow {
    exists: bool,
}

#[derive(Debug, FromQueryResult)]
struct CountRow {
    total: i64,
}

#[derive(Debug, FromQueryResult)]
struct RoleBadgesRow {
    is_speaker: bool,
    is_co_speaker: bool,
    is_attendee: bool,
}

#[must_use]
pub fn badges_from_flags(is_speaker: bool, is_co_speaker: bool, is_attendee: bool) -> Vec<String> {
    let mut badges = Vec::with_capacity(3);
    if is_speaker {
        badges.push("speaker".to_string());
    }
    if is_co_speaker {
        badges.push("co_speaker".to_string());
    }
    if is_attendee {
        badges.push("attendee".to_string());
    }
    badges
}

fn push_filter_clauses(
    where_sql: &mut String,
    values: &mut Vec<Value>,
    filter: &DirectoryQueryFilter,
) {
    match filter.role {
        DirectoryRoleFilter::All => {}
        DirectoryRoleFilter::Attendee => {
            where_sql.push_str(" AND ");
            where_sql.push_str(IS_ATTENDEE_SQL);
        }
        DirectoryRoleFilter::Speaker => {
            where_sql.push_str(" AND (");
            where_sql.push_str(IS_SPEAKER_SQL);
            where_sql.push_str(" OR ");
            where_sql.push_str(IS_CO_SPEAKER_SQL);
            where_sql.push(')');
        }
        DirectoryRoleFilter::CoSpeaker => {
            where_sql.push_str(" AND ");
            where_sql.push_str(IS_CO_SPEAKER_SQL);
        }
    }

    if let Some(exp) = &filter.experience {
        values.push(exp.clone().into());
        let idx = values.len();
        where_sql.push_str(&format!(" AND u.cloud_experience_band = ${idx}"));
    }

    if let Some(occ) = &filter.occupation {
        values.push(occ.clone().into());
        let idx = values.len();
        where_sql.push_str(&format!(" AND u.occupation_status = ${idx}"));
    }

    if let Some(tag) = &filter.tag {
        values.push(tag.clone().into());
        let idx = values.len();
        where_sql.push_str(&format!(
            " AND edo.focus_tags @> array_append('{{}}'::text[], ${idx}::text)"
        ));
    }

    if let Some(pat) = &filter.q_folded_pattern {
        values.push(pat.clone().into());
        let idx = values.len();
        // Search ONLY strict non-PII displayed directory fields (`name`, `job_title`,
        // `company_name`, `headline`, `networking_note`, `focus_tags`) to avoid search-oracle PII leaks.
        where_sql.push_str(&format!(
            " AND (
                public.f_vn_fold(u.name) LIKE ${idx} ESCAPE chr(92)
                OR public.f_vn_fold(COALESCE(u.job_title, '')) LIKE ${idx} ESCAPE chr(92)
                OR public.f_vn_fold(COALESCE(u.company_name, '')) LIKE ${idx} ESCAPE chr(92)
                OR public.f_vn_fold(COALESCE(u.headline, '')) LIKE ${idx} ESCAPE chr(92)
                OR public.f_vn_fold(COALESCE(edo.networking_note, '')) LIKE ${idx} ESCAPE chr(92)
                OR EXISTS (
                    SELECT 1
                    FROM unnest(edo.focus_tags) AS t
                    WHERE public.f_vn_fold(t) LIKE ${idx} ESCAPE chr(92)
                )
            )"
        ));
    }
}

impl Model {
    pub async fn find_by_event_user<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .one(db)
            .await?)
    }

    pub async fn find_by_event_user_for_update(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::UserId.eq(user_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    pub async fn is_confirmed_participant<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<bool, DbErr> {
        let row = ExistsRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT (
               EXISTS (
                 SELECT 1
                 FROM event_participations ep
                 WHERE ep.event_id = $1
                   AND ep.user_id = $2
                   AND (
                     (ep.participation_type = 'attendee' AND ep.status = 'registered')
                     OR (ep.participation_type IN ('speaker', 'co_speaker') AND ep.status = 'approved')
                   )
               )
               OR EXISTS (
                 SELECT 1
                 FROM speaker_submission_co_speakers sscs
                 INNER JOIN speaker_submissions ss ON ss.id = sscs.submission_id
                 INNER JOIN event_participations sp_ep ON sp_ep.id = ss.participation_id
                 WHERE sscs.event_id = $1
                   AND sscs.user_id = $2
                   AND sscs.status = 'accepted'
                   AND sp_ep.participation_type = 'speaker'
                   AND sp_ep.status = 'approved'
               )
             ) AS exists",
            vec![event_id.into(), user_id.into()],
        ))
        .one(db)
        .await?;
        Ok(row.is_some_and(|r| r.exists))
    }

    pub async fn viewer_role_badges<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        user_id: i64,
    ) -> Result<Vec<String>, DbErr> {
        let row = RoleBadgesRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT
               EXISTS (
                 SELECT 1 FROM event_participations ep
                 WHERE ep.event_id = $1 AND ep.user_id = $2
                   AND ep.participation_type = 'speaker' AND ep.status = 'approved'
               ) AS is_speaker,
               (
                 EXISTS (
                   SELECT 1 FROM event_participations ep
                   WHERE ep.event_id = $1 AND ep.user_id = $2
                     AND ep.participation_type = 'co_speaker' AND ep.status = 'approved'
                 )
                 OR EXISTS (
                   SELECT 1
                   FROM speaker_submission_co_speakers sscs
                   INNER JOIN speaker_submissions ss ON ss.id = sscs.submission_id
                   INNER JOIN event_participations sp_ep ON sp_ep.id = ss.participation_id
                   WHERE sscs.event_id = $1 AND sscs.user_id = $2
                     AND sscs.status = 'accepted'
                     AND sp_ep.participation_type = 'speaker'
                     AND sp_ep.status = 'approved'
                 )
               ) AS is_co_speaker,
               EXISTS (
                 SELECT 1 FROM event_participations ep
                 WHERE ep.event_id = $1 AND ep.user_id = $2
                   AND ep.participation_type = 'attendee' AND ep.status = 'registered'
               ) AS is_attendee",
            vec![event_id.into(), user_id.into()],
        ))
        .one(db)
        .await?;
        Ok(match row {
            Some(r) => badges_from_flags(r.is_speaker, r.is_co_speaker, r.is_attendee),
            None => Vec::new(),
        })
    }

    /// Verify a target user is currently opted in, active, and confirmed on `event_id`
    /// (used for scoped avatar authorization).
    pub async fn is_directory_eligible_member<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        target_user_id: i64,
    ) -> Result<bool, DbErr> {
        let sql = format!(
            "SELECT EXISTS (
               SELECT 1
               FROM event_directory_opt_ins edo
               INNER JOIN users u ON u.id = edo.user_id
               WHERE edo.event_id = $1
                 AND edo.user_id = $2
                 AND edo.opted_in = TRUE
                 AND u.status = 'active'
                 AND {CONFIRMED_PARTICIPANT_SQL}
             ) AS exists"
        );
        let row = ExistsRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            vec![event_id.into(), target_user_id.into()],
        ))
        .one(db)
        .await?;
        Ok(row.is_some_and(|r| r.exists))
    }

    /// Paginated opted-in directory query using strict field allowlist.
    pub async fn list_directory_page<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        filter: &DirectoryQueryFilter,
        page: u64,
        per_page: u64,
    ) -> Result<(Vec<DirectoryMemberRow>, u64), AppError> {
        let mut where_sql = format!(
            "edo.event_id = $1 AND edo.opted_in = TRUE AND u.status = 'active' AND {CONFIRMED_PARTICIPANT_SQL}"
        );
        let mut values: Vec<Value> = vec![event_id.into()];
        push_filter_clauses(&mut where_sql, &mut values, filter);

        let count_sql = format!(
            "SELECT COUNT(*)::bigint AS total
             FROM event_directory_opt_ins edo
             INNER JOIN users u ON u.id = edo.user_id
             WHERE {where_sql}"
        );
        let total = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            count_sql,
            values.clone(),
        ))
        .one(db)
        .await?
        .map_or(0_u64, |r| u64::try_from(r.total.max(0)).unwrap_or(0));

        if total == 0 {
            return Ok((Vec::new(), 0));
        }

        let limit_i64 = i64::try_from(per_page.clamp(1, MAX_DIRECTORY_PAGE_SIZE)).unwrap_or(12);
        let offset_u64 = page.saturating_sub(1).saturating_mul(per_page);
        let offset_i64 = i64::try_from(offset_u64).unwrap_or(i64::MAX);
        values.push(limit_i64.into());
        let limit_idx = values.len();
        values.push(offset_i64.into());
        let offset_idx = values.len();

        let data_sql = format!(
            "SELECT
               u.pid AS member_pid,
               u.name AS name,
               (
                 u.avatar_version > 0
                 AND EXISTS (
                   SELECT 1 FROM user_avatars ua
                   WHERE ua.user_id = u.id AND ua.status = 'active'
                 )
               ) AS has_avatar,
               u.avatar_version AS avatar_version,
               {IS_SPEAKER_SQL} AS is_speaker,
               {IS_CO_SPEAKER_SQL} AS is_co_speaker,
               {IS_ATTENDEE_SQL} AS is_attendee,
               NULLIF(btrim(u.headline), '') AS headline,
               NULLIF(btrim(u.job_title), '') AS job_title,
               NULLIF(btrim(u.company_name), '') AS company_name,
               u.occupation_status AS occupation_status,
               u.cloud_experience_band AS cloud_experience_band,
               CASE WHEN edo.show_linkedin THEN u.linkedin_url ELSE NULL END AS linkedin_url,
               CASE WHEN edo.show_github THEN NULLIF(btrim(u.github_url), '') ELSE NULL END AS github_url,
               to_jsonb(edo.focus_tags) AS focus_tags_json,
               edo.networking_note AS networking_note
             FROM event_directory_opt_ins edo
             INNER JOIN users u ON u.id = edo.user_id
             WHERE {where_sql}
             ORDER BY edo.opted_in_at DESC NULLS LAST, edo.id DESC
             LIMIT ${limit_idx}::bigint OFFSET ${offset_idx}::bigint"
        );

        let mut rows = DirectoryMemberRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            data_sql,
            values,
        ))
        .all(db)
        .await?;

        for row in &mut rows {
            row.linkedin_url = ProfilePlatform::LinkedIn.href(row.linkedin_url.as_deref());
        }
        Ok((rows, total))
    }

    /// Event-wide directory facet counts across all currently visible opted-in members.
    pub async fn directory_facets<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(DirectoryFacetSummaryRow, Vec<DirectoryTagCountRow>), AppError> {
        let base_where = format!(
            "edo.event_id = $1 AND edo.opted_in = TRUE AND u.status = 'active' AND {CONFIRMED_PARTICIPANT_SQL}"
        );
        let summary_sql = format!(
            "SELECT
               COUNT(*)::bigint AS total_opted_in,
               COUNT(*) FILTER (WHERE ({IS_SPEAKER_SQL} OR {IS_CO_SPEAKER_SQL}))::bigint AS speaker_count,
               COUNT(*) FILTER (WHERE {IS_ATTENDEE_SQL})::bigint AS attendee_count,
               COUNT(*) FILTER (WHERE u.occupation_status = 'student')::bigint AS student_count,
               COUNT(*) FILTER (WHERE u.occupation_status = 'working')::bigint AS working_count,
               COUNT(*) FILTER (WHERE u.cloud_experience_band = 'lt_1')::bigint AS exp_lt_1_count,
               COUNT(*) FILTER (WHERE u.cloud_experience_band = '1_3')::bigint AS exp_1_3_count,
               COUNT(*) FILTER (WHERE u.cloud_experience_band = '3_5')::bigint AS exp_3_5_count,
               COUNT(*) FILTER (WHERE u.cloud_experience_band = 'gt_5')::bigint AS exp_gt_5_count
             FROM event_directory_opt_ins edo
             INNER JOIN users u ON u.id = edo.user_id
             WHERE {base_where}"
        );
        let summary = DirectoryFacetSummaryRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            summary_sql,
            vec![event_id.into()],
        ))
        .one(db)
        .await?
        .unwrap_or_default();

        let tag_sql = format!(
            "SELECT tag, COUNT(*)::bigint AS count
             FROM (
               SELECT unnest(edo.focus_tags) AS tag
               FROM event_directory_opt_ins edo
               INNER JOIN users u ON u.id = edo.user_id
               WHERE {base_where}
             ) expanded
             GROUP BY tag
             ORDER BY count DESC, tag ASC
             LIMIT 24"
        );
        let tags = DirectoryTagCountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            tag_sql,
            vec![event_id.into()],
        ))
        .all(db)
        .await?;

        Ok((summary, tags))
    }

    /// Race-free upsert-then-lock inside the caller's transaction.
    pub async fn ensure_row_locked_in_tx(
        tx: &DatabaseTransaction,
        event_id: i64,
        user_id: i64,
    ) -> Result<Self, AppError> {
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO event_directory_opt_ins (event_id, user_id)
             VALUES ($1, $2)
             ON CONFLICT (event_id, user_id) DO NOTHING",
            vec![event_id.into(), user_id.into()],
        ))
        .await?;

        Self::find_by_event_user_for_update(tx, event_id, user_id)
            .await?
            .ok_or_else(|| {
                AppError::Internal("event_directory_opt_ins row missing after upsert".into())
            })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn apply_consent_in_tx(
        tx: &DatabaseTransaction,
        row: Self,
        opted_in: bool,
        show_linkedin: bool,
        show_github: bool,
        focus_tags: Vec<String>,
        networking_note: Option<String>,
        now: DateTime<FixedOffset>,
    ) -> ModelResult<Self> {
        let existing_opted_in_at = row.opted_in_at;
        let mut am = row.into_active_model();
        am.opted_in = Set(opted_in);
        am.show_linkedin = Set(show_linkedin);
        am.show_github = Set(show_github);
        am.focus_tags = Set(focus_tags);
        am.networking_note = Set(networking_note);
        if opted_in {
            am.opted_in_at = Set(Some(existing_opted_in_at.unwrap_or(now)));
            am.withdrawn_at = Set(None);
        } else {
            am.withdrawn_at = Set(Some(now));
        }
        am.updated_at = Set(now);
        Ok(sea_orm::ActiveModelTrait::update(am, tx).await?)
    }

    pub async fn withdraw_consent_in_tx(
        tx: &DatabaseTransaction,
        row: Self,
        now: DateTime<FixedOffset>,
    ) -> ModelResult<Self> {
        let mut am = row.into_active_model();
        am.opted_in = Set(false);
        am.withdrawn_at = Set(Some(now));
        am.updated_at = Set(now);
        Ok(sea_orm::ActiveModelTrait::update(am, tx).await?)
    }
}
