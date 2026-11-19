//! Speaker submission file model (design 6.7). Tracks presentation file metadata,
//! upload authorization lifecycle, and private object storage keys.

use std::{collections::HashMap, str::FromStr};

use loco_rs::prelude::*;
use sea_orm::{
    prelude::DateTimeWithTimeZone, sea_query::Expr, DatabaseTransaction, DbBackend,
    FromQueryResult, QueryOrder, QuerySelect, Statement,
};
use uuid::Uuid;

pub use super::_entities::speaker_submission_files::{self, ActiveModel, Column, Entity, Model};
use crate::errors::AppError;

pub const MAX_DECLARED_SIZE_BYTES: i64 = 104_857_600; // 100 MB hard cap
pub const MAX_ETAG_CHARS: usize = 128;

/// Normalize an HTTP/S3 object `ETag` into a canonical strong unquoted value suitable for
/// database persistence and equality comparison (`V26`).
#[must_use]
pub fn normalize_etag(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("W/") || trimmed.starts_with("w/") {
        return None;
    }
    let unquoted = trimmed.trim_matches('"').trim();
    if unquoted.is_empty()
        || unquoted.chars().count() > MAX_ETAG_CHARS
        || unquoted.chars().any(char::is_control)
    {
        return None;
    }
    Some(unquoted.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Pdf,
    Pptx,
}

impl FileKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Pptx => "pptx",
        }
    }

    #[must_use]
    pub const fn expected_content_type(self) -> &'static str {
        match self {
            Self::Pdf => "application/pdf",
            Self::Pptx => {
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
            }
        }
    }
}

impl FromStr for FileKind {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pdf" => Ok(Self::Pdf),
            "pptx" => Ok(Self::Pptx),
            other => Err(AppError::Internal(format!("unknown file kind: {other}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Pending,
    Active,
    Superseded,
    Rejected,
    Expired,
    Deleted,
}

impl FileStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Active => "active",
            Self::Superseded => "superseded",
            Self::Rejected => "rejected",
            Self::Expired => "expired",
            Self::Deleted => "deleted",
        }
    }
}

impl FromStr for FileStatus {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "pending" => Ok(Self::Pending),
            "active" => Ok(Self::Active),
            "superseded" => Ok(Self::Superseded),
            "rejected" => Ok(Self::Rejected),
            "expired" => Ok(Self::Expired),
            "deleted" => Ok(Self::Deleted),
            other => Err(AppError::Internal(format!("unknown file status: {other}"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectionReason {
    FileTooLarge,
    FileSizeMismatch,
    FileSignatureMismatch,
    FileMissing,
    FileIntegrityMismatch,
}

impl RejectionReason {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FileTooLarge => "file_too_large",
            Self::FileSizeMismatch => "file_size_mismatch",
            Self::FileSignatureMismatch => "file_signature_mismatch",
            Self::FileMissing => "file_missing",
            Self::FileIntegrityMismatch => "file_integrity_mismatch",
        }
    }
}

impl FromStr for RejectionReason {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "file_too_large" => Ok(Self::FileTooLarge),
            "file_size_mismatch" => Ok(Self::FileSizeMismatch),
            "file_signature_mismatch" => Ok(Self::FileSignatureMismatch),
            "file_missing" => Ok(Self::FileMissing),
            "file_integrity_mismatch" => Ok(Self::FileIntegrityMismatch),
            other => Err(AppError::Internal(format!(
                "unknown rejection reason: {other}"
            ))),
        }
    }
}

/// Candidate row claimed for storage object deletion.
#[derive(Debug, Clone, FromQueryResult)]
pub struct PurgeCandidate {
    pub id: i64,
    pub pid: Uuid,
    pub object_key: String,
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        let mut this = self;
        if insert {
            if !this.pid.is_set() {
                this.pid = ActiveValue::Set(Uuid::new_v4());
            }
        } else {
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

impl Model {
    /// Canonical private S3 object key for a file UUID (`submission-files/<pid>`).
    #[must_use]
    pub fn object_key_for_pid(pid: Uuid) -> String {
        format!("submission-files/{pid}")
    }

    pub fn file_kind_enum(&self) -> Result<FileKind, AppError> {
        self.file_kind.parse()
    }

    pub fn file_status_enum(&self) -> Result<FileStatus, AppError> {
        self.status.parse()
    }

    pub fn rejection_reason_enum(&self) -> Result<Option<RejectionReason>, AppError> {
        self.rejection_reason.as_deref().map(str::parse).transpose()
    }

    /// Find file metadata by public UUID.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> ModelResult<Option<Self>> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// Find file metadata scoped to a specific submission (anti-BOLA lookup).
    pub async fn find_by_pid_and_submission<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
        submission_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .filter(Column::SubmissionId.eq(submission_id))
            .one(db)
            .await?)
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

    /// `SELECT ... FOR UPDATE` scoped to a specific submission.
    pub async fn find_by_pid_and_submission_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
        submission_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::Pid.eq(pid))
            .filter(Column::SubmissionId.eq(submission_id))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Find active file for a submission.
    pub async fn find_active_for_submission<C: ConnectionTrait>(
        db: &C,
        submission_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .filter(Column::Status.eq(FileStatus::Active.as_str()))
            .one(db)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` active file for a submission.
    pub async fn find_active_for_submission_for_update(
        tx: &DatabaseTransaction,
        submission_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .filter(Column::Status.eq(FileStatus::Active.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Batch load active files for multiple submissions keyed by `submission_id`.
    pub async fn find_active_map_for_submissions<C: ConnectionTrait>(
        db: &C,
        submission_ids: &[i64],
    ) -> ModelResult<HashMap<i64, Self>> {
        if submission_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = Entity::find()
            .filter(Column::SubmissionId.is_in(submission_ids.iter().copied()))
            .filter(Column::Status.eq(FileStatus::Active.as_str()))
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|m| (m.submission_id, m)).collect())
    }

    /// `SELECT ... FOR UPDATE` pending file for a submission.
    pub async fn find_pending_for_submission_for_update(
        tx: &DatabaseTransaction,
        submission_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::SubmissionId.eq(submission_id))
            .filter(Column::Status.eq(FileStatus::Pending.as_str()))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Acquire the transaction-scoped advisory lock serializing upload-init quota checks
    /// for `(user_id, event_id)` (design 4.5.3 & 5.6, BL-01 / V32).
    ///
    /// Must be called inside `begin_locking_tx` (`lock_timeout = '3s'`) AFTER locking
    /// `events FOR SHARE -> event_participations FOR SHARE -> speaker_submissions FOR UPDATE`
    /// and BEFORE querying or modifying `speaker_submission_files`.
    pub async fn acquire_user_event_upload_quota_lock(
        tx: &DatabaseTransaction,
        user_id: i64,
        event_id: i64,
    ) -> ModelResult<()> {
        let lock_key = format!("submission_file_quota:{user_id}:{event_id}");
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            [lock_key.into()],
        ))
        .await?;
        Ok(())
    }

    /// Count all file upload initializations created by `(user_id, event_id)` since `since`,
    /// spanning all submissions for that user at that event regardless of file or submission
    /// status (design 4.5.3, BL-01 / V31).
    pub async fn count_inits_since_for_user_event(
        tx: &DatabaseTransaction,
        user_id: i64,
        event_id: i64,
        since: DateTimeWithTimeZone,
    ) -> ModelResult<i64> {
        #[derive(Debug, FromQueryResult)]
        struct CountRow {
            count: i64,
        }

        let row = CountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT count(*)::bigint AS count
               FROM speaker_submission_files f
               JOIN speaker_submissions s ON s.id = f.submission_id
               JOIN event_participations p ON p.id = s.participation_id
              WHERE p.user_id = $1
                AND p.event_id = $2
                AND f.created_at >= $3",
            [user_id.into(), event_id.into(), since.into()],
        ))
        .one(tx)
        .await?;
        Ok(row.map_or(0, |r| r.count))
    }

    /// Transition any prior `pending` file on a submission to `deleted`.
    pub async fn supersede_pending_for_submission(
        tx: &DatabaseTransaction,
        submission_id: i64,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<u64> {
        let res = Entity::update_many()
            .col_expr(Column::Status, Expr::value(FileStatus::Deleted.as_str()))
            .col_expr(Column::EndedAt, Expr::value(Some(now)))
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::SubmissionId.eq(submission_id))
            .filter(Column::Status.eq(FileStatus::Pending.as_str()))
            .exec(tx)
            .await?;
        Ok(res.rows_affected)
    }

    /// Cleanup step 1: expire abandoned `pending` uploads past `upload_expires_at + grace`.
    pub async fn expire_abandoned_pending(
        db: &DatabaseConnection,
        grace_seconds: i64,
    ) -> ModelResult<u64> {
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE speaker_submission_files
                    SET status = 'expired',
                        ended_at = now(),
                        updated_at = now()
                  WHERE status = 'pending'
                    AND upload_expires_at + ($1::bigint * interval '1 second') < now()",
                [grace_seconds.into()],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Cleanup step 2: soft-delete `active` files past `ended_file_retention_days` after
    /// rejection, withdrawal, event cancellation, or event completion while the submission is
    /// still `pending` (design 4.5.6, BL-05 / V38; `approved` submissions are retained).
    pub async fn soft_delete_expired_retention(
        db: &DatabaseConnection,
        retention_days: i64,
    ) -> ModelResult<u64> {
        let days = i32::try_from(retention_days).unwrap_or(i32::MAX);
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE speaker_submission_files f
                    SET status = 'deleted',
                        ended_at = now(),
                        updated_at = now()
                   FROM speaker_submissions s
                   JOIN event_participations p ON p.id = s.participation_id
                   JOIN events e ON e.id = p.event_id
                  WHERE f.submission_id = s.id
                    AND f.status = 'active'
                    AND ((p.status = 'rejected'  AND s.reviewed_at  < now() - make_interval(days => $1))
                      OR (p.status = 'withdrawn' AND p.cancelled_at < now() - make_interval(days => $1))
                      OR (e.status = 'cancelled' AND e.cancelled_at < now() - make_interval(days => $1))
                      OR (e.status = 'completed' AND p.status = 'pending' AND e.completed_at < now() - make_interval(days => $1)))",
                [days.into()],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Cleanup step 3a: claim up to `limit` non-active files whose upload URL plus
    /// `grace_seconds` has expired and whose storage object has not yet been purged.
    pub async fn claim_purge_batch(
        tx: &DatabaseTransaction,
        limit: i64,
        grace_seconds: i64,
    ) -> ModelResult<Vec<PurgeCandidate>> {
        Ok(
            PurgeCandidate::find_by_statement(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT id, pid, object_key
               FROM speaker_submission_files
              WHERE status IN ('superseded', 'rejected', 'expired', 'deleted')
                AND object_deleted_at IS NULL
                AND greatest(ended_at, upload_expires_at + ($2::bigint * interval '1 second')) <= now()
              ORDER BY id ASC
              LIMIT $1
              FOR UPDATE SKIP LOCKED",
                [limit.into(), grace_seconds.into()],
            ))
            .all(tx)
            .await?,
        )
    }

    /// Cleanup step 3b: mark object keys as deleted in metadata after storage purge succeeds.
    pub async fn mark_objects_deleted<C: ConnectionTrait>(db: &C, ids: &[i64]) -> ModelResult<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let now = chrono::Utc::now().fixed_offset();
        let res = Entity::update_many()
            .col_expr(Column::ObjectDeletedAt, Expr::value(Some(now)))
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::Id.is_in(ids.iter().copied()))
            .filter(Column::ObjectDeletedAt.is_null())
            .exec(db)
            .await?;
        Ok(res.rows_affected)
    }

    /// Opportunistically persist a legacy active row's storage ETag when `etag IS NULL` (`V26`).
    pub async fn backfill_etag_if_null<C: ConnectionTrait>(
        db: &C,
        id: i64,
        raw_etag: &str,
    ) -> ModelResult<u64> {
        let Some(canonical) = normalize_etag(raw_etag) else {
            return Ok(0);
        };
        let now = chrono::Utc::now().fixed_offset();
        let res = Entity::update_many()
            .col_expr(Column::Etag, Expr::value(Some(canonical)))
            .col_expr(Column::UpdatedAt, Expr::value(now))
            .filter(Column::Id.eq(id))
            .filter(Column::Status.eq(FileStatus::Active.as_str()))
            .filter(Column::Etag.is_null())
            .exec(db)
            .await?;
        Ok(res.rows_affected)
    }

    /// List up to `limit` legacy active files past `upload_expires_at` still missing `etag` (`V26`).
    pub async fn list_active_without_etag_for_backfill<C: ConnectionTrait>(
        db: &C,
        limit: i64,
    ) -> ModelResult<Vec<Self>> {
        let now = chrono::Utc::now().fixed_offset();
        Ok(Entity::find()
            .filter(Column::Status.eq(FileStatus::Active.as_str()))
            .filter(Column::Etag.is_null())
            .filter(Column::UploadExpiresAt.lt(now))
            .order_by_asc(Column::Id)
            .limit(u64::try_from(limit.max(1)).unwrap_or(100))
            .all(db)
            .await?)
    }

    /// Keyset-paginated active files (`id > after_id ORDER BY id ASC`) for integrity audit (`V26`).
    pub async fn list_active_batch_after_id<C: ConnectionTrait>(
        db: &C,
        after_id: i64,
        limit: u64,
    ) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::Status.eq(FileStatus::Active.as_str()))
            .filter(Column::Id.gt(after_id))
            .order_by_asc(Column::Id)
            .limit(limit.max(1))
            .all(db)
            .await?)
    }

    /// Insert a new `pending` presentation file row inside an active transaction (`API-26`).
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_pending<C: ConnectionTrait>(
        db: &C,
        params: NewPendingFileParams,
    ) -> ModelResult<Self> {
        let object_key = Self::object_key_for_pid(params.pid);
        let new_file = ActiveModel {
            pid: sea_orm::ActiveValue::Set(params.pid),
            submission_id: sea_orm::ActiveValue::Set(params.submission_id),
            uploaded_by: sea_orm::ActiveValue::Set(params.uploaded_by),
            object_key: sea_orm::ActiveValue::Set(object_key),
            original_filename: sea_orm::ActiveValue::Set(params.original_filename),
            file_kind: sea_orm::ActiveValue::Set(params.file_kind.as_str().to_string()),
            content_type: sea_orm::ActiveValue::Set(params.content_type),
            declared_size_bytes: sea_orm::ActiveValue::Set(params.declared_size_bytes),
            size_bytes: sea_orm::ActiveValue::Set(None),
            status: sea_orm::ActiveValue::Set(FileStatus::Pending.as_str().to_string()),
            upload_expires_at: sea_orm::ActiveValue::Set(params.upload_expires_at),
            completed_at: sea_orm::ActiveValue::Set(None),
            ended_at: sea_orm::ActiveValue::Set(None),
            rejection_reason: sea_orm::ActiveValue::Set(None),
            object_deleted_at: sea_orm::ActiveValue::Set(None),
            ..Default::default()
        };
        Ok(sea_orm::ActiveModelTrait::insert(new_file, db).await?)
    }
}

/// Parameters required to create a `pending` presentation file upload record (`API-26`).
#[derive(Debug, Clone)]
pub struct NewPendingFileParams {
    pub pid: Uuid,
    pub submission_id: i64,
    pub uploaded_by: i64,
    pub original_filename: String,
    pub file_kind: FileKind,
    pub content_type: String,
    pub declared_size_bytes: i64,
    pub upload_expires_at: DateTimeWithTimeZone,
}

impl ActiveModel {
    async fn finish_with_status<C: ConnectionTrait>(
        mut self,
        db: &C,
        status: FileStatus,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.status = sea_orm::ActiveValue::Set(status.as_str().to_string());
        self.ended_at = sea_orm::ActiveValue::Set(Some(now));
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Transition a `pending` file to `rejected` with an optional observed storage size (`API-27`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_rejected<C: ConnectionTrait>(
        mut self,
        db: &C,
        reason: RejectionReason,
        actual_size: Option<i64>,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.rejection_reason = sea_orm::ActiveValue::Set(Some(reason.as_str().to_string()));
        if let Some(sz) = actual_size {
            self.size_bytes = sea_orm::ActiveValue::Set(Some(sz));
        }
        self.finish_with_status(db, FileStatus::Rejected, now).await
    }

    /// Transition an `active` file to `superseded` when replaced by a newer completed upload (`API-27`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_superseded<C: ConnectionTrait>(
        self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.finish_with_status(db, FileStatus::Superseded, now)
            .await
    }

    /// Promote a verified `pending` file to `active` with verified byte size and strong ETag (`API-27`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_active<C: ConnectionTrait>(
        mut self,
        db: &C,
        size_bytes: i64,
        etag: String,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.status = sea_orm::ActiveValue::Set(FileStatus::Active.as_str().to_string());
        self.size_bytes = sea_orm::ActiveValue::Set(Some(size_bytes));
        self.etag = sea_orm::ActiveValue::Set(Some(etag));
        self.completed_at = sea_orm::ActiveValue::Set(Some(now));
        self.updated_at = sea_orm::ActiveValue::Set(now);
        Ok(sea_orm::ActiveModelTrait::update(self, db).await?)
    }

    /// Soft-delete a `pending` or `active` file (`API-28`).
    ///
    /// # Errors
    /// A database error.
    pub async fn mark_deleted<C: ConnectionTrait>(
        self,
        db: &C,
        now: DateTimeWithTimeZone,
    ) -> ModelResult<Model> {
        self.finish_with_status(db, FileStatus::Deleted, now).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_etag_canonicalizes_strong_and_rejects_weak_or_malformed() {
        assert_eq!(
            normalize_etag(r#""d41d8cd98f00b204e9800998ecf8427e""#).as_deref(),
            Some("d41d8cd98f00b204e9800998ecf8427e")
        );
        assert_eq!(normalize_etag(r#"  "abc-1"  "#).as_deref(), Some("abc-1"));
        assert_eq!(normalize_etag("barehash").as_deref(), Some("barehash"));
        assert_eq!(normalize_etag(r#"W/"weak""#), None);
        assert_eq!(normalize_etag(r#"w/"weak""#), None);
        assert_eq!(normalize_etag(""), None);
        assert_eq!(normalize_etag(r#""""#), None);
        assert_eq!(normalize_etag(&"a".repeat(MAX_ETAG_CHARS + 1)), None);
        assert_eq!(normalize_etag("bad\netag"), None);
    }

    #[test]
    fn rejection_reason_includes_file_integrity_mismatch() {
        let parsed: RejectionReason = "file_integrity_mismatch".parse().unwrap();
        assert_eq!(parsed, RejectionReason::FileIntegrityMismatch);
        assert_eq!(parsed.as_str(), "file_integrity_mismatch");
    }
}
