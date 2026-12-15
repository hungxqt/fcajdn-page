//! Event Photo Gallery service: two-phase S3 upload, visibility-aware reads & streaming,
//! curation, reordering, soft retirement, and takedown lifecycle.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    str::FromStr,
    time::{Duration, Instant},
};

use axum::{
    body::Bytes,
    http::{header::IF_NONE_MATCH, HeaderMap},
};
use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    storage::{Storage, StorageError, StorageResult},
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, ConnectionTrait, DatabaseBackend,
    DatabaseTransaction, EntityTrait, FromQueryResult, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, Statement,
};
use tokio::time::timeout;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, EventStaffRole},
    errors::AppError,
    models::{
        _entities::users as users_entity,
        admin_audit_logs::{AuditPayload, Model as AuditLogModel},
        event_participations,
        event_photo_albums::{self, AlbumVisibility},
        event_photo_takedown_requests::{self, TakedownStatus},
        event_photos::{self, PhotoRetiredReason, PhotoStatus},
        event_staff_assignments,
        events::{self, EventStatus},
        users,
    },
    services::{
        avatar_codec::{self, PhotoMultipartPayload},
        begin_locking_tx, begin_locking_tx_bounded, event_staff,
        realtime::{self, EventAudience, RealtimeModule},
        submission_files::{build_raw_s3_operator, classify_storage_error, StorageFailureKind},
    },
    settings::AppSettings,
    views::{
        common::rfc3339,
        event_photos::{
            AdminEventPhotoAlbumView, AdminEventPhotoView, AdminEventPhotosOverviewView,
            AdminPhotoTakedownListView, AdminPhotoTakedownRequestView, EventPhotoAlbumSummaryView,
            EventPhotoGalleryView, EventPhotoItemView, PhotoTakedownRequestView,
        },
    },
};

const MAX_REORDER_ITEMS: usize = 500;
const BEST_EFFORT_ROLLBACK_TIMEOUT: Duration = Duration::from_secs(2);

/// Variant selector for `GET /api/v1/events/{event_id}/photos/{photo_id}/{variant}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoVariant {
    Thumb,
    Full,
}

impl FromStr for PhotoVariant {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "thumb" => Ok(Self::Thumb),
            "full" => Ok(Self::Full),
            _ => Err(AppError::validation(
                "variant",
                "invalid",
                "Photo variant must be 'thumb' or 'full'.",
            )),
        }
    }
}

/// Takedown status filter for `GET /api/v1/admin/events/{event_id}/photo-takedown-requests`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakedownFilterStatus {
    Pending,
    ApprovedRemoved,
    Dismissed,
    All,
}

impl TakedownFilterStatus {
    pub fn parse(raw: Option<&str>) -> Result<Self, AppError> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("pending") => Ok(Self::Pending),
            Some("approved_removed") => Ok(Self::ApprovedRemoved),
            Some("dismissed") => Ok(Self::Dismissed),
            Some("all") => Ok(Self::All),
            Some(_) => Err(AppError::validation(
                "status",
                "invalid",
                "Status filter must be pending, approved_removed, dismissed, or all.",
            )),
        }
    }
}

/// Takedown resolution decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakedownDecision {
    ApproveRemove,
    Dismiss,
}

impl FromStr for TakedownDecision {
    type Err = AppError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim() {
            "approve_remove" => Ok(Self::ApproveRemove),
            "dismiss" => Ok(Self::Dismiss),
            _ => Err(AppError::validation(
                "decision",
                "invalid",
                "Decision must be 'approve_remove' or 'dismiss'.",
            )),
        }
    }
}

/// Upload result distinguishing newly created (`201`) vs idempotent retry (`200`).
#[derive(Debug, Clone)]
pub enum UploadPhotoOutcome {
    Created(AdminEventPhotoView),
    Existing(AdminEventPhotoView),
}

/// Binary streaming result supporting `304 Not Modified` and visibility-scoped cache headers.
#[derive(Debug)]
pub enum StreamPhotoOutcome {
    NotModified {
        etag: String,
        is_public: bool,
    },
    Found {
        bytes: Bytes,
        etag: String,
        is_public: bool,
        download_filename: Option<String>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct UpdateAlbumPatch {
    pub visibility: Option<String>,
    pub cover_photo_id: Option<Option<Uuid>>,
    pub album_note: Option<Option<String>>,
    pub photographer_credit: Option<Option<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct UpdatePhotoPatch {
    pub caption: Option<Option<String>>,
    pub alt_text: Option<Option<String>>,
    pub is_featured: Option<bool>,
}

/// Shared S3/MinIO or Loco fallback storage adapter for `event-photos/*`.
pub(crate) enum PhotoStorage<'a> {
    RawS3(opendal::Operator),
    Loco(&'a Storage),
}

impl<'a> PhotoStorage<'a> {
    pub(crate) fn resolve(ctx: &'a AppContext) -> Result<Self, AppError> {
        match &ctx.config.storage {
            StorageConfig::Aws(cfg) => build_raw_s3_operator(cfg)
                .map(Self::RawS3)
                .map_err(|e| AppError::ServiceUnavailable(format!("storage init failed: {e}"))),
            _ => Ok(Self::Loco(&ctx.storage)),
        }
    }

    pub(crate) async fn put_webp(&self, key: &str, bytes: Vec<u8>) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.write_with(key, bytes).content_type("image/webp").await?;
                Ok(())
            }
            Self::Loco(storage) => storage.upload(Path::new(key), &Bytes::from(bytes)).await,
        }
    }

    pub(crate) async fn get_bytes(&self, key: &str) -> StorageResult<Bytes> {
        match self {
            Self::RawS3(op) => Ok(op.read(key).await?.to_bytes()),
            Self::Loco(storage) => storage
                .download::<Vec<u8>>(Path::new(key))
                .await
                .map(Bytes::from),
        }
    }

    /// Delete one object key; `NotFound` is treated as success for idempotent purge/rollback.
    pub(crate) async fn delete_object(&self, key: &str) -> StorageResult<()> {
        let res = match self {
            Self::RawS3(op) => op.delete(key).await.map_err(StorageError::from),
            Self::Loco(storage) => storage.delete(Path::new(key)).await,
        };
        match res {
            Ok(()) => Ok(()),
            Err(err) if matches!(classify_storage_error(&err), StorageFailureKind::NotFound) => {
                Ok(())
            }
            Err(err) => Err(err),
        }
    }

    /// List all object keys currently under `prefix` for nightly orphan inventory sweeps.
    pub(crate) async fn list_keys_under_prefix(
        &self,
        prefix: &str,
    ) -> Result<Vec<String>, AppError> {
        match self {
            Self::RawS3(op) => {
                let entries =
                    op.list_with(prefix).recursive(true).await.map_err(|e| {
                        AppError::ServiceUnavailable(format!("s3 list failed: {e}"))
                    })?;
                Ok(entries
                    .into_iter()
                    .filter(|e| !e.path().ends_with('/'))
                    .map(|e| e.path().to_string())
                    .collect())
            }
            Self::Loco(_) => Ok(Vec::new()),
        }
    }
}

fn map_photo_storage_error(
    operation: &'static str,
    detail_target: Uuid,
    err: StorageError,
) -> AppError {
    let kind = classify_storage_error(&err);
    let detail = err.to_string();
    match kind {
        StorageFailureKind::PermissionDenied => {
            tracing::error!(operation, target = %detail_target, error = %detail, "photo storage permission denied");
            AppError::StoragePermissionDenied(format!("{operation} forbidden: {detail}"))
        }
        StorageFailureKind::NotFound => AppError::NotFound,
        StorageFailureKind::Transient | StorageFailureKind::Other => {
            tracing::warn!(operation, target = %detail_target, error = %detail, "photo storage transient failure");
            AppError::ServiceUnavailable(format!("{operation} unavailable: {detail}"))
        }
    }
}

async fn run_storage_timed<T, F>(dur: Duration, fut: F) -> Result<T, StorageError>
where
    F: std::future::Future<Output = StorageResult<T>>,
{
    timeout(dur, fut).await.map_err(|_| {
        StorageError::Io(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "storage timeout",
        ))
    })?
}

fn parse_event_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::NotFound)
}

fn parse_photo_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::NotFound)
}

fn parse_request_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw.trim()).map_err(|_| AppError::NotFound)
}

/// Validate required UUID v4 `Upload-Attempt-ID` header value.
pub fn parse_upload_attempt_id_header(headers: &HeaderMap) -> Result<Uuid, AppError> {
    let raw = headers
        .get("Upload-Attempt-ID")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            AppError::validation(
                "upload_attempt_id",
                "required",
                "The Upload-Attempt-ID header is required.",
            )
        })?;
    let parsed = Uuid::parse_str(raw).map_err(|_| {
        AppError::validation(
            "upload_attempt_id",
            "invalid_uuid",
            "Upload-Attempt-ID must be a valid UUID v4.",
        )
    })?;
    if parsed.get_version() != Some(uuid::Version::Random) {
        return Err(AppError::validation(
            "upload_attempt_id",
            "invalid_uuid_v4",
            "Upload-Attempt-ID must be a UUID v4.",
        ));
    }
    Ok(parsed)
}

fn normalize_optional_text(
    opt: Option<String>,
    field: &'static str,
    max_chars: usize,
    single_line: bool,
) -> Result<Option<String>, AppError> {
    let Some(raw) = opt else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let has_forbidden_ctrl = if single_line {
        trimmed.chars().any(char::is_control)
    } else {
        trimmed
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\r')
    };
    if has_forbidden_ctrl {
        return Err(AppError::validation(
            field,
            "control_characters",
            "Must not contain control characters.",
        ));
    }
    if trimmed.chars().count() > max_chars {
        return Err(AppError::validation(
            field,
            "length",
            "Text exceeds the maximum allowed length.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

fn photo_urls(event_pid: Uuid, photo_pid: Uuid) -> (String, String, String) {
    let base = format!("/api/v1/events/{event_pid}/photos/{photo_pid}");
    (
        format!("{base}/thumb"),
        format!("{base}/full"),
        format!("{base}/full?download=1"),
    )
}

fn short_id(pid: Uuid) -> String {
    pid.simple().to_string().chars().take(8).collect()
}

fn album_summary_view(
    album: Option<&event_photo_albums::Model>,
    cover_photo_pid: Option<Uuid>,
) -> EventPhotoAlbumSummaryView {
    match album {
        Some(a) => EventPhotoAlbumSummaryView {
            visibility: a.visibility.clone(),
            cover_photo_id: cover_photo_pid,
            album_note: a.album_note.clone(),
            photographer_credit: a.photographer_credit.clone(),
            published_at: a.published_at.map(rfc3339),
        },
        None => EventPhotoAlbumSummaryView {
            visibility: AlbumVisibility::Hidden.as_str().to_string(),
            cover_photo_id: None,
            album_note: None,
            photographer_credit: None,
            published_at: None,
        },
    }
}

fn admin_photo_view(
    event_pid: Uuid,
    photo: &event_photos::Model,
    cover_photo_id: Option<i64>,
    pending_takedown_count: u64,
) -> Result<AdminEventPhotoView, AppError> {
    let (thumb_url, full_url, _) = photo_urls(event_pid, photo.pid);
    Ok(AdminEventPhotoView {
        id: photo.pid,
        upload_attempt_id: photo.upload_attempt_id,
        caption: photo.caption.clone(),
        alt_text: photo.alt_text.clone(),
        display_order: photo.display_order,
        is_featured: photo.is_featured,
        is_cover: cover_photo_id == Some(photo.id),
        thumb_url,
        full_url,
        thumb_width: photo.thumb_width.ok_or_else(|| {
            AppError::Internal("active event_photo missing thumb_width".to_string())
        })?,
        thumb_height: photo.thumb_height.ok_or_else(|| {
            AppError::Internal("active event_photo missing thumb_height".to_string())
        })?,
        thumb_size_bytes: photo.thumb_size_bytes.ok_or_else(|| {
            AppError::Internal("active event_photo missing thumb_size_bytes".to_string())
        })?,
        full_width: photo.full_width.ok_or_else(|| {
            AppError::Internal("active event_photo missing full_width".to_string())
        })?,
        full_height: photo.full_height.ok_or_else(|| {
            AppError::Internal("active event_photo missing full_height".to_string())
        })?,
        full_size_bytes: photo.full_size_bytes.ok_or_else(|| {
            AppError::Internal("active event_photo missing full_size_bytes".to_string())
        })?,
        pending_takedown_count,
        created_at: rfc3339(photo.created_at),
        updated_at: rfc3339(photo.updated_at),
    })
}

fn public_photo_item_view(
    event_pid: Uuid,
    photo: &event_photos::Model,
    cover_photo_id: Option<i64>,
) -> Result<EventPhotoItemView, AppError> {
    let (thumb_url, full_url, download_url) = photo_urls(event_pid, photo.pid);
    Ok(EventPhotoItemView {
        id: photo.pid,
        caption: photo.caption.clone(),
        alt_text: photo.alt_text.clone(),
        display_order: photo.display_order,
        is_featured: photo.is_featured,
        is_cover: cover_photo_id == Some(photo.id),
        thumb_url,
        full_url,
        download_url,
        thumb_width: photo.thumb_width.ok_or_else(|| {
            AppError::Internal("active event_photo missing thumb_width".to_string())
        })?,
        thumb_height: photo.thumb_height.ok_or_else(|| {
            AppError::Internal("active event_photo missing thumb_height".to_string())
        })?,
        full_width: photo.full_width.ok_or_else(|| {
            AppError::Internal("active event_photo missing full_width".to_string())
        })?,
        full_height: photo.full_height.ok_or_else(|| {
            AppError::Internal("active event_photo missing full_height".to_string())
        })?,
        created_at: rfc3339(photo.created_at),
    })
}

async fn resolve_cover_photo_pid<C: ConnectionTrait>(
    db: &C,
    album: Option<&event_photo_albums::Model>,
) -> Result<Option<Uuid>, AppError> {
    let Some(cover_id) = album.and_then(|a| a.cover_photo_id) else {
        return Ok(None);
    };
    let found = event_photos::Entity::find_by_id(cover_id).one(db).await?;
    Ok(found
        .filter(|p| p.status == PhotoStatus::Active.as_str())
        .map(|p| p.pid))
}

#[derive(Debug, FromQueryResult)]
struct PhotoPendingCountRow {
    photo_id: i64,
    cnt: i64,
}

async fn pending_counts_by_photo_for_event<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
) -> Result<HashMap<i64, u64>, AppError> {
    let rows = PhotoPendingCountRow::find_by_statement(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        "SELECT photo_id, COUNT(*)::bigint AS cnt
         FROM event_photo_takedown_requests
         WHERE event_id = $1 AND status = 'pending'
         GROUP BY photo_id",
        [event_id.into()],
    ))
    .all(db)
    .await?;
    let mut map = HashMap::with_capacity(rows.len());
    for row in rows {
        map.insert(row.photo_id, u64::try_from(row.cnt).unwrap_or(0));
    }
    Ok(map)
}

async fn is_eligible_event_participant<C: ConnectionTrait>(
    db: &C,
    event_id: i64,
    user_id: i64,
) -> Result<bool, AppError> {
    let count = event_participations::Entity::find()
        .filter(event_participations::Column::EventId.eq(event_id))
        .filter(event_participations::Column::UserId.eq(user_id))
        .filter(
            sea_orm::Condition::any()
                .add(
                    sea_orm::Condition::all()
                        .add(event_participations::Column::ParticipationType.eq("attendee"))
                        .add(event_participations::Column::Status.eq("registered")),
                )
                .add(
                    sea_orm::Condition::all()
                        .add(
                            event_participations::Column::ParticipationType
                                .is_in(["speaker", "co_speaker"]),
                        )
                        .add(event_participations::Column::Status.eq("approved")),
                ),
        )
        .limit(1)
        .count(db)
        .await?;
    Ok(count > 0)
}

struct ViewerGalleryContext {
    album: Option<event_photo_albums::Model>,
    visibility: AlbumVisibility,
    viewer_email_verified: bool,
    staff_role: Option<EventStaffRole>,
    is_eligible_participant: bool,
}

async fn load_viewer_gallery_context<C: ConnectionTrait>(
    db: &C,
    event: &events::Model,
    viewer: Option<&Actor>,
) -> Result<ViewerGalleryContext, AppError> {
    let album = event_photo_albums::Model::find_by_event_id(db, event.id).await?;
    let visibility = match &album {
        Some(a) => a.visibility_enum()?,
        None => AlbumVisibility::Hidden,
    };

    let (viewer_email_verified, staff_role, is_eligible_participant) = match viewer {
        Some(actor) if actor.status == AccountStatus::Active => {
            let user_row = users_entity::Entity::find_by_id(actor.id).one(db).await?;
            let verified = user_row.is_some_and(|u| u.email_verified_at.is_some());
            let staff =
                event_staff_assignments::Model::find_active_role(db, event.id, actor.id).await?;
            let eligible = is_eligible_event_participant(db, event.id, actor.id).await?;
            (verified, staff, eligible)
        }
        _ => (false, None, false),
    };

    Ok(ViewerGalleryContext {
        album,
        visibility,
        viewer_email_verified,
        staff_role,
        is_eligible_participant,
    })
}

fn matches_if_none_match(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(',').map(str::trim))
        .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == etag)
}

async fn build_admin_overview(
    ctx: &AppContext,
    event: &events::Model,
    max_photos: usize,
    uploads_enabled: bool,
) -> Result<AdminEventPhotosOverviewView, AppError> {
    let album = event_photo_albums::Model::find_by_event_id(&ctx.db, event.id).await?;
    let cover_photo_pid = resolve_cover_photo_pid(&ctx.db, album.as_ref()).await?;
    let photos = event_photos::Model::list_all_active_for_event(&ctx.db, event.id).await?;
    let counts_map = pending_counts_by_photo_for_event(&ctx.db, event.id).await?;
    let pending_total: u64 = counts_map.values().copied().sum();
    let active_count = u64::try_from(photos.len()).unwrap_or(0);
    let cover_id = album.as_ref().and_then(|a| a.cover_photo_id);
    let mut items = Vec::with_capacity(photos.len());
    for p in &photos {
        let pending_for_photo = counts_map.get(&p.id).copied().unwrap_or(0);
        items.push(admin_photo_view(event.pid, p, cover_id, pending_for_photo)?);
    }

    Ok(AdminEventPhotosOverviewView {
        event_id: event.pid,
        album: album_summary_view(album.as_ref(), cover_photo_pid),
        items,
        active_count,
        max_photos_per_event: max_photos,
        pending_takedown_count: pending_total,
        can_upload: uploads_enabled && photos.len() < max_photos,
    })
}

async fn require_locked_event_organizer(
    tx: &DatabaseTransaction,
    event_pid: Uuid,
    actor: &Actor,
) -> Result<events::Model, AppError> {
    let event = events::Model::find_by_pid_for_update(tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(tx, event.id, event_status, actor).await?;
    let actor_row = users::Model::find_by_id_for_share(tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !policies::can_manage_event_photos(
        actor,
        actor_row.email_verified_at.is_some(),
        staff_role,
        event_status,
    ) {
        return Err(AppError::Forbidden);
    }
    Ok(event)
}

async fn best_effort_delete_keys(storage: &PhotoStorage<'_>, keys: &[&str]) -> bool {
    let mut all_ok = true;
    for key in keys {
        match run_storage_timed(BEST_EFFORT_ROLLBACK_TIMEOUT, storage.delete_object(key)).await {
            Ok(()) => {}
            Err(err) => {
                all_ok = false;
                tracing::warn!(key, error = %err, "best-effort photo S3 cleanup failed");
            }
        }
    }
    all_ok
}

async fn retire_pending_photo_best_effort(
    ctx: &AppContext,
    event_id: i64,
    photo_pid: Uuid,
    reason: PhotoRetiredReason,
    already_purged: bool,
    purge_grace_seconds: u64,
) {
    let Ok(tx) = begin_locking_tx(&ctx.db).await else {
        return;
    };
    let Ok(Some(photo)) =
        event_photos::Model::find_by_pid_and_event_for_update(&tx, photo_pid, event_id).await
    else {
        let _ = tx.rollback().await;
        return;
    };
    if photo.status != PhotoStatus::Pending.as_str() {
        let _ = tx.rollback().await;
        return;
    }
    let now = Utc::now().fixed_offset();
    let grace = i64::try_from(purge_grace_seconds).unwrap_or(3_600);
    let mut am: event_photos::ActiveModel = photo.into();
    am.status = Set(PhotoStatus::Retired.as_str().to_string());
    am.retired_reason = Set(Some(reason.as_str().to_string()));
    am.retired_at = Set(Some(now));
    am.upload_expires_at = Set(None);
    if already_purged {
        am.purged_at = Set(Some(now));
        am.purge_after = Set(None);
        am.purge_next_attempt_at = Set(None);
    } else {
        let next_at = now + TimeDelta::seconds(grace.min(60));
        am.purge_after = Set(Some(next_at));
        am.purge_next_attempt_at = Set(Some(next_at));
    }
    if am.update(&tx).await.is_ok() {
        let _ = tx.commit().await;
    }
}

/// Public/participant paginated active photo gallery listing (`GET /api/v1/events/{event_id}/photos`).
pub async fn list_public_photos(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_id_raw: &str,
    featured_only: bool,
    page: u64,
    page_size: u64,
) -> Result<EventPhotoGalleryView, AppError> {
    let event_pid = parse_event_pid(event_id_raw)?;
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    let g = load_viewer_gallery_context(&ctx.db, &event, viewer).await?;

    if !policies::can_view_event_photo_album(
        viewer,
        g.viewer_email_verified,
        g.staff_role,
        event_status,
        g.visibility,
        g.is_eligible_participant,
    ) {
        return Err(AppError::NotFound);
    }

    let safe_page = page.clamp(1, 1_000);
    let safe_size = page_size.clamp(1, 60);
    let offset = (safe_page - 1).saturating_mul(safe_size);

    let cover_photo_pid = resolve_cover_photo_pid(&ctx.db, g.album.as_ref()).await?;
    let cover_id = g.album.as_ref().and_then(|a| a.cover_photo_id);
    let (photos, total) = event_photos::Model::list_active_for_event(
        &ctx.db,
        event.id,
        featured_only,
        safe_size,
        offset,
    )
    .await?;

    let mut items = Vec::with_capacity(photos.len());
    for p in &photos {
        items.push(public_photo_item_view(event.pid, p, cover_id)?);
    }

    let can_request_takedown = viewer.is_some_and(|v| {
        policies::can_request_photo_takedown(
            v,
            g.viewer_email_verified,
            g.staff_role,
            event_status,
            g.visibility,
            PhotoStatus::Active,
            g.is_eligible_participant,
        )
    });

    Ok(EventPhotoGalleryView {
        event_id: event.pid,
        album: album_summary_view(g.album.as_ref(), cover_photo_pid),
        can_request_takedown,
        items,
        page: safe_page,
        page_size: safe_size,
        total,
    })
}

/// Stream `thumb` or `full` WebP bytes for an active photo with `ETag`/`304` and cache headers.
pub async fn stream_photo_variant(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    event_id_raw: &str,
    photo_id_raw: &str,
    variant_raw: &str,
    is_download: bool,
    request_headers: &HeaderMap,
) -> Result<StreamPhotoOutcome, AppError> {
    let variant = PhotoVariant::from_str(variant_raw)?;
    let event_pid = parse_event_pid(event_id_raw)?;
    let photo_pid = parse_photo_pid(photo_id_raw)?;

    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    let g = load_viewer_gallery_context(&ctx.db, &event, viewer).await?;

    if !policies::can_view_event_photo_album(
        viewer,
        g.viewer_email_verified,
        g.staff_role,
        event_status,
        g.visibility,
        g.is_eligible_participant,
    ) {
        return Err(AppError::NotFound);
    }

    let photo = event_photos::Model::find_by_pid_and_event(&ctx.db, photo_pid, event.id)
        .await?
        .ok_or(AppError::NotFound)?;
    if photo.status_enum()? != PhotoStatus::Active {
        return Err(AppError::NotFound);
    }

    let (object_key, sha256) = match variant {
        PhotoVariant::Thumb => (
            photo.thumb_object_key.clone(),
            photo.thumb_sha256.clone().ok_or_else(|| {
                AppError::Internal("active event_photo missing thumb_sha256".to_string())
            })?,
        ),
        PhotoVariant::Full => (
            photo.full_object_key.clone(),
            photo.full_sha256.clone().ok_or_else(|| {
                AppError::Internal("active event_photo missing full_sha256".to_string())
            })?,
        ),
    };

    let etag = format!("\"{sha256}\"");
    let is_public = g.visibility == AlbumVisibility::Public;

    if !is_download && matches_if_none_match(request_headers, &etag) {
        return Ok(StreamPhotoOutcome::NotModified { etag, is_public });
    }

    let settings = AppSettings::get(ctx)?;
    let storage = PhotoStorage::resolve(ctx)?;
    let storage_timeout = Duration::from_secs(settings.event_photos.storage_timeout_seconds);
    let bytes = run_storage_timed(storage_timeout, storage.get_bytes(&object_key))
        .await
        .map_err(|err| map_photo_storage_error("photo_get", photo.pid, err))?;

    let download_filename = is_download.then(|| format!("fcaj-photo-{}.webp", short_id(photo.pid)));
    Ok(StreamPhotoOutcome::Found {
        bytes,
        etag,
        is_public,
        download_filename,
    })
}

/// Submit a participant takedown request (`POST /api/v1/events/{event_id}/photos/{photo_id}/takedown-requests`).
pub async fn create_takedown_request(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    photo_id_raw: &str,
    reason_raw: &str,
) -> Result<PhotoTakedownRequestView, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    let reason = normalize_optional_text(Some(reason_raw.to_string()), "reason", 500, false)?
        .ok_or_else(|| {
            AppError::validation(
                "reason",
                "length",
                "Reason must be between 10 and 500 characters.",
            )
        })?;
    if reason.chars().count() < 10 {
        return Err(AppError::validation(
            "reason",
            "length",
            "Reason must be between 10 and 500 characters.",
        ));
    }

    let event_pid = parse_event_pid(event_id_raw)?;
    let photo_pid = parse_photo_pid(photo_id_raw)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;

    // Verify viewer can see the album/photo BEFORE revealing forbidden takedown state.
    let g = load_viewer_gallery_context(&tx, &event, Some(actor)).await?;
    if !policies::can_view_event_photo_album(
        Some(actor),
        g.viewer_email_verified,
        g.staff_role,
        event_status,
        g.visibility,
        g.is_eligible_participant,
    ) {
        return Err(AppError::NotFound);
    }

    let photo = event_photos::Model::find_by_pid_and_event_for_update(&tx, photo_pid, event.id)
        .await?
        .ok_or(AppError::NotFound)?;
    if photo.status_enum()? != PhotoStatus::Active {
        return Err(AppError::NotFound);
    }

    if !policies::can_request_photo_takedown(
        actor,
        g.viewer_email_verified,
        g.staff_role,
        event_status,
        g.visibility,
        PhotoStatus::Active,
        g.is_eligible_participant,
    ) {
        return Err(AppError::Forbidden);
    }

    if event_photo_takedown_requests::Model::find_pending_for_photo_and_user_for_update(
        &tx, photo.id, actor.id,
    )
    .await?
    .is_some()
    {
        return Err(AppError::TakedownAlreadyPending);
    }

    let req_pid = Uuid::new_v4();
    let now = Utc::now().fixed_offset();
    let created = event_photo_takedown_requests::ActiveModel {
        pid: Set(req_pid),
        event_id: Set(event.id),
        photo_id: Set(photo.id),
        requester_user_id: Set(actor.id),
        reason: Set(reason),
        status: Set(TakedownStatus::Pending.as_str().to_string()),
        resolved_by: Set(None),
        resolution_note: Set(None),
        resolved_at: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&tx)
    .await?;

    tx.commit().await?;

    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        event.pid,
        format!("event:{}:photos", event.pid),
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        },
    );

    Ok(PhotoTakedownRequestView {
        id: created.pid,
        event_id: event.pid,
        photo_id: photo.pid,
        reason: created.reason,
        status: created.status,
        created_at: rfc3339(created.created_at),
    })
}

/// Admin/co-organizer overview (`GET /api/v1/admin/events/{event_id}/photos`).
pub async fn list_admin_photos(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
) -> Result<AdminEventPhotosOverviewView, AppError> {
    let event_pid = parse_event_pid(event_id_raw)?;
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    event_staff::require_event_access(
        &ctx.db,
        event.id,
        event.status_enum()?,
        actor,
        EventStaffRole::CoOrganizer,
    )
    .await?;
    let settings = AppSettings::get(ctx)?;
    build_admin_overview(
        ctx,
        &event,
        settings.event_photos.max_photos_per_event,
        settings.event_photos.enabled,
    )
    .await
}

/// Update album visibility, cover photo, note, or credit (`PATCH /api/v1/admin/events/{event_id}/photo-album`).
pub async fn update_album(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    patch: UpdateAlbumPatch,
) -> Result<AdminEventPhotoAlbumView, AppError> {
    let event_pid = parse_event_pid(event_id_raw)?;
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;

    let parsed_vis = patch
        .visibility
        .as_deref()
        .map(AlbumVisibility::from_str)
        .transpose()?;
    let album_note_patch = match patch.album_note {
        None => None,
        Some(inner) => Some(normalize_optional_text(inner, "album_note", 500, false)?),
    };
    let credit_patch = match patch.photographer_credit {
        None => None,
        Some(inner) => Some(normalize_optional_text(
            inner,
            "photographer_credit",
            120,
            true,
        )?),
    };

    let settings = AppSettings::get(ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;

    let album =
        event_photo_albums::Model::lock_or_create_for_update(&tx, event.id, actor.id).await?;
    let next_cover_row: Option<event_photos::Model> = match patch.cover_photo_id {
        Some(Some(cover_pid)) => {
            let found =
                event_photos::Model::find_by_pid_and_event_for_update(&tx, cover_pid, event.id)
                    .await?
                    .filter(|p| p.status == PhotoStatus::Active.as_str())
                    .ok_or_else(|| {
                        AppError::validation(
                            "cover_photo_id",
                            "invalid_cover_photo",
                            "Cover photo must be an active photo belonging to this event.",
                        )
                    })?;
            Some(found)
        }
        _ => None,
    };

    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, event_status, actor).await?;
    let actor_row = users::Model::find_by_id_for_share(&tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !policies::can_manage_event_photos(
        actor,
        actor_row.email_verified_at.is_some(),
        staff_role,
        event_status,
    ) {
        return Err(AppError::Forbidden);
    }

    let now = Utc::now().fixed_offset();
    let final_visibility = parsed_vis.unwrap_or(album.visibility_enum()?);
    let should_publish_now =
        album.published_at.is_none() && final_visibility != AlbumVisibility::Hidden;

    let mut am: event_photo_albums::ActiveModel = album.clone().into();
    if let Some(vis) = parsed_vis {
        am.visibility = Set(vis.as_str().to_string());
    }
    if should_publish_now {
        am.published_at = Set(Some(now));
    }
    if let Some(cover_opt) = patch.cover_photo_id {
        am.cover_photo_id = Set(match cover_opt {
            Some(_) => next_cover_row.as_ref().map(|p| p.id),
            None => None,
        });
    }
    if let Some(note_opt) = album_note_patch {
        am.album_note = Set(note_opt);
    }
    if let Some(credit_opt) = credit_patch {
        am.photographer_credit = Set(credit_opt);
    }
    am.updated_by = Set(Some(actor.id));
    let saved = am.update(&tx).await?;

    AuditLogModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventPhotoAlbumUpdated {
            event_id: event.pid,
            visibility: final_visibility.as_str(),
            has_cover_photo: saved.cover_photo_id.is_some(),
        },
    )
    .await?;

    let cover_pid = resolve_cover_photo_pid(&tx, Some(&saved)).await?;
    let active_count = event_photos::Model::count_active_for_event(&tx, event.id).await?;
    tx.commit().await?;

    let audience = if event_status == EventStatus::Draft {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        event.pid,
        format!("event:{}:photos", event.pid),
        audience.clone(),
    );
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventDetails,
        event.pid,
        format!("event:{}:detail", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    Ok(AdminEventPhotoAlbumView {
        event_id: event.pid,
        album: album_summary_view(Some(&saved), cover_pid),
        active_count,
        max_photos_per_event: settings.event_photos.max_photos_per_event,
        updated_at: rfc3339(saved.updated_at),
    })
}

/// Two-phase photo upload (`POST /api/v1/admin/events/{event_id}/photos`).
pub async fn upload_photo(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    attempt_id: Uuid,
    multipart: PhotoMultipartPayload,
) -> Result<UploadPhotoOutcome, AppError> {
    let settings = AppSettings::get(ctx)?.event_photos.clone();
    if !settings.enabled {
        return Err(AppError::ServiceUnavailable(
            "event photo uploads are disabled".to_string(),
        ));
    }

    let event_pid = parse_event_pid(event_id_raw)?;
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let start = Instant::now();
    let deadline = start + Duration::from_millis(settings.handler_budget_ms);

    // Phase 1: lock event, verify staff permissions, enforce idempotency and quota, reserve pending row.
    let tx1 = begin_locking_tx_bounded(&ctx.db, Duration::from_millis(3_000)).await?;
    let event = require_locked_event_organizer(&tx1, event_pid, actor).await?;

    if let Some(existing) =
        event_photos::Model::find_by_attempt_for_update(&tx1, event.id, attempt_id).await?
    {
        match existing.status_enum()? {
            PhotoStatus::Active => {
                let album = event_photo_albums::Model::find_by_event_id(&tx1, event.id).await?;
                let pending_for_photo = event_photo_takedown_requests::Entity::find()
                    .filter(event_photo_takedown_requests::Column::PhotoId.eq(existing.id))
                    .filter(
                        event_photo_takedown_requests::Column::Status
                            .eq(TakedownStatus::Pending.as_str()),
                    )
                    .count(&tx1)
                    .await?;
                tx1.commit().await?;
                return Ok(UploadPhotoOutcome::Existing(admin_photo_view(
                    event.pid,
                    &existing,
                    album.and_then(|a| a.cover_photo_id),
                    pending_for_photo,
                )?));
            }
            PhotoStatus::Pending => {
                let now = Utc::now().fixed_offset();
                if let Some(exp) = existing.upload_expires_at {
                    if exp > now {
                        tx1.commit().await?;
                        return Err(AppError::AvatarUploadInProgress {
                            attempt_id,
                            upload_expires_at: rfc3339(exp),
                        });
                    }
                }
                let mut am: event_photos::ActiveModel = existing.into();
                am.status = Set(PhotoStatus::Retired.as_str().to_string());
                am.retired_reason = Set(Some(
                    PhotoRetiredReason::PendingExpired.as_str().to_string(),
                ));
                am.retired_at = Set(Some(now));
                am.upload_expires_at = Set(None);
                am.purged_at = Set(Some(now));
                am.update(&tx1).await?;
                tx1.commit().await?;
                return Err(AppError::ServiceUnavailableUploadRetired {
                    attempt_id,
                    detail: "upload attempt expired".to_string(),
                });
            }
            PhotoStatus::Retired => {
                tx1.commit().await?;
                return Err(AppError::ServiceUnavailableUploadRetired {
                    attempt_id,
                    detail: "upload attempt already retired".to_string(),
                });
            }
        }
    }

    let _album =
        event_photo_albums::Model::lock_or_create_for_update(&tx1, event.id, actor.id).await?;
    let now = Utc::now().fixed_offset();
    let reserved =
        event_photos::Model::count_quota_reserved_for_event_in_tx(&tx1, event.id, now).await?;
    if reserved >= settings.max_photos_per_event as u64 {
        return Err(AppError::PhotoQuotaExceeded {
            limit: settings.max_photos_per_event,
        });
    }

    let photo_pid = Uuid::new_v4();
    let (thumb_key, full_key) =
        event_photos::Model::object_keys_for_pids(&settings.object_prefix, event.pid, photo_pid);
    let expires_at =
        now + TimeDelta::seconds(i64::try_from(settings.pending_ttl_seconds).unwrap_or(300));
    let pending_row = event_photos::ActiveModel {
        pid: Set(photo_pid),
        event_id: Set(event.id),
        uploaded_by: Set(actor.id),
        upload_attempt_id: Set(attempt_id),
        status: Set(PhotoStatus::Pending.as_str().to_string()),
        retired_reason: Set(None),
        caption: Set(multipart.caption.clone()),
        alt_text: Set(multipart.alt_text.clone()),
        display_order: Set(0),
        is_featured: Set(multipart.is_featured.unwrap_or(false)),
        thumb_object_key: Set(thumb_key.clone()),
        full_object_key: Set(full_key.clone()),
        upload_expires_at: Set(Some(expires_at)),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&tx1)
    .await?;
    tx1.commit().await?;

    // Phase 2: single decode + EXIF/GPS strip + dual-variant transcode + S3 PUTs outside DB lock.
    let decode_start = Instant::now();
    let [thumb, full] =
        match avatar_codec::normalize_event_photo_variants(multipart.image, &settings, deadline)
            .await
        {
            Ok(v) => v,
            Err(err) => {
                retire_pending_photo_best_effort(
                    ctx,
                    event.id,
                    photo_pid,
                    PhotoRetiredReason::UploadFailed,
                    true,
                    settings.purge_grace_seconds,
                )
                .await;
                return Err(err);
            }
        };
    let decode_ms = decode_start.elapsed().as_millis();

    let storage = match PhotoStorage::resolve(ctx) {
        Ok(s) => s,
        Err(err) => {
            retire_pending_photo_best_effort(
                ctx,
                event.id,
                photo_pid,
                PhotoRetiredReason::UploadFailed,
                true,
                settings.purge_grace_seconds,
            )
            .await;
            return Err(err);
        }
    };

    let storage_start = Instant::now();
    let remaining_for_thumb = deadline
        .saturating_duration_since(Instant::now())
        .min(Duration::from_secs(settings.storage_timeout_seconds));
    if remaining_for_thumb.is_zero() {
        retire_pending_photo_best_effort(
            ctx,
            event.id,
            photo_pid,
            PhotoRetiredReason::UploadFailed,
            true,
            settings.purge_grace_seconds,
        )
        .await;
        return Err(AppError::ServiceUnavailableUploadRetired {
            attempt_id,
            detail: "handler budget exhausted before storage put".to_string(),
        });
    }

    if let Err(err) = run_storage_timed(
        remaining_for_thumb,
        storage.put_webp(&thumb_key, thumb.bytes),
    )
    .await
    {
        let purged = best_effort_delete_keys(&storage, &[&thumb_key]).await;
        retire_pending_photo_best_effort(
            ctx,
            event.id,
            photo_pid,
            PhotoRetiredReason::UploadFailed,
            purged,
            settings.purge_grace_seconds,
        )
        .await;
        return Err(map_photo_storage_error("photo_put_thumb", photo_pid, err));
    }

    let remaining_for_full = deadline
        .saturating_duration_since(Instant::now())
        .min(Duration::from_secs(settings.storage_timeout_seconds));
    if remaining_for_full.is_zero() {
        let purged = best_effort_delete_keys(&storage, &[&thumb_key]).await;
        retire_pending_photo_best_effort(
            ctx,
            event.id,
            photo_pid,
            PhotoRetiredReason::UploadFailed,
            purged,
            settings.purge_grace_seconds,
        )
        .await;
        return Err(AppError::ServiceUnavailableUploadRetired {
            attempt_id,
            detail: "handler budget exhausted before full variant put".to_string(),
        });
    }

    if let Err(err) =
        run_storage_timed(remaining_for_full, storage.put_webp(&full_key, full.bytes)).await
    {
        let purged = best_effort_delete_keys(&storage, &[&thumb_key, &full_key]).await;
        retire_pending_photo_best_effort(
            ctx,
            event.id,
            photo_pid,
            PhotoRetiredReason::UploadFailed,
            purged,
            settings.purge_grace_seconds,
        )
        .await;
        return Err(map_photo_storage_error("photo_put_full", photo_pid, err));
    }
    let storage_ms = storage_start.elapsed().as_millis();

    // Phase 3: acquire event lock + photo lock, activate row, and emit audit entry.
    let lock_budget = deadline
        .saturating_duration_since(Instant::now())
        .clamp(Duration::from_millis(250), Duration::from_millis(3_000));
    let tx2 = match begin_locking_tx_bounded(&ctx.db, lock_budget).await {
        Ok(tx) => tx,
        Err(err) => {
            let purged = best_effort_delete_keys(&storage, &[&thumb_key, &full_key]).await;
            retire_pending_photo_best_effort(
                ctx,
                event.id,
                photo_pid,
                PhotoRetiredReason::UploadFailed,
                purged,
                settings.purge_grace_seconds,
            )
            .await;
            return Err(AppError::ServiceUnavailableUploadRetired {
                attempt_id,
                detail: err.to_string(),
            });
        }
    };

    let Some(locked_event) = events::Model::find_by_pid_for_update(&tx2, event.pid).await? else {
        let _ = tx2.rollback().await;
        let _ = best_effort_delete_keys(&storage, &[&thumb_key, &full_key]).await;
        return Err(AppError::ServiceUnavailableUploadRetired {
            attempt_id,
            detail: "event removed during upload".to_string(),
        });
    };
    let Some(locked_photo) = event_photos::Model::find_by_pid_and_event_for_update(
        &tx2,
        pending_row.pid,
        locked_event.id,
    )
    .await?
    else {
        let _ = tx2.rollback().await;
        let _ = best_effort_delete_keys(&storage, &[&thumb_key, &full_key]).await;
        return Err(AppError::ServiceUnavailableUploadRetired {
            attempt_id,
            detail: "pending photo vanished before commit".to_string(),
        });
    };

    let activate_now = Utc::now().fixed_offset();
    if locked_photo.status_enum()? != PhotoStatus::Pending
        || locked_photo
            .upload_expires_at
            .is_none_or(|exp| exp <= activate_now)
    {
        if locked_photo.status_enum()? == PhotoStatus::Pending {
            let mut am: event_photos::ActiveModel = locked_photo.into();
            am.status = Set(PhotoStatus::Retired.as_str().to_string());
            am.retired_reason = Set(Some(
                PhotoRetiredReason::PendingExpired.as_str().to_string(),
            ));
            am.retired_at = Set(Some(activate_now));
            am.upload_expires_at = Set(None);
            let purged = best_effort_delete_keys(&storage, &[&thumb_key, &full_key]).await;
            if purged {
                am.purged_at = Set(Some(activate_now));
            } else {
                am.purge_after = Set(Some(activate_now));
                am.purge_next_attempt_at = Set(Some(activate_now));
            }
            let _ = am.update(&tx2).await;
            let _ = tx2.commit().await;
        } else {
            let _ = tx2.rollback().await;
            let _ = best_effort_delete_keys(&storage, &[&thumb_key, &full_key]).await;
        }
        return Err(AppError::ServiceUnavailableUploadRetired {
            attempt_id,
            detail: "upload lease expired before commit".to_string(),
        });
    }

    let next_order =
        event_photos::Model::next_display_order_for_event_in_tx(&tx2, locked_event.id).await?;
    let mut am: event_photos::ActiveModel = locked_photo.into();
    am.status = Set(PhotoStatus::Active.as_str().to_string());
    am.display_order = Set(next_order);
    am.thumb_width = Set(Some(i32::try_from(thumb.width).unwrap_or(1)));
    am.thumb_height = Set(Some(i32::try_from(thumb.height).unwrap_or(1)));
    am.thumb_size_bytes = Set(Some(i64::try_from(thumb.size_bytes).unwrap_or(1)));
    am.thumb_sha256 = Set(Some(thumb.sha256));
    am.full_width = Set(Some(i32::try_from(full.width).unwrap_or(1)));
    am.full_height = Set(Some(i32::try_from(full.height).unwrap_or(1)));
    am.full_size_bytes = Set(Some(i64::try_from(full.size_bytes).unwrap_or(1)));
    am.full_sha256 = Set(Some(full.sha256));
    am.upload_expires_at = Set(None);
    let saved = am.update(&tx2).await?;

    AuditLogModel::record_in_tx(
        &tx2,
        actor.id,
        saved.pid,
        AuditPayload::EventPhotoUploaded {
            photo_id: saved.pid,
            event_id: locked_event.pid,
        },
    )
    .await?;

    let album = event_photo_albums::Model::find_by_event_id(&tx2, locked_event.id).await?;
    tx2.commit().await?;

    let audience = if locked_event.status_enum().ok() == Some(EventStatus::Draft) {
        EventAudience::EventStaff {
            event_pid: locked_event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        locked_event.pid,
        format!("event:{}:photos", locked_event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    tracing::info!(
        event_pid = %locked_event.pid,
        photo_pid = %saved.pid,
        thumb_bytes = thumb.size_bytes,
        full_bytes = full.size_bytes,
        decode_ms = decode_ms,
        storage_ms = storage_ms,
        "event photo uploaded"
    );

    Ok(UploadPhotoOutcome::Created(admin_photo_view(
        locked_event.pid,
        &saved,
        album.and_then(|a| a.cover_photo_id),
        0,
    )?))
}

/// Update caption, alt text, or featured flag (`PATCH /api/v1/admin/events/{event_id}/photos/{photo_id}`).
pub async fn update_photo(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    photo_id_raw: &str,
    patch: UpdatePhotoPatch,
) -> Result<AdminEventPhotoView, AppError> {
    let event_pid = parse_event_pid(event_id_raw)?;
    let photo_pid = parse_photo_pid(photo_id_raw)?;
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;

    let caption_patch = match patch.caption {
        None => None,
        Some(inner) => Some(normalize_optional_text(inner, "caption", 300, true)?),
    };
    let alt_patch = match patch.alt_text {
        None => None,
        Some(inner) => Some(normalize_optional_text(inner, "alt_text", 300, true)?),
    };

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = require_locked_event_organizer(&tx, event_pid, actor).await?;
    let album = event_photo_albums::Model::find_by_event_id(&tx, event.id).await?;
    let photo = event_photos::Model::find_by_pid_and_event_for_update(&tx, photo_pid, event.id)
        .await?
        .ok_or(AppError::NotFound)?;
    if photo.status_enum()? != PhotoStatus::Active {
        return Err(AppError::NotFound);
    }

    let mut am: event_photos::ActiveModel = photo.clone().into();
    if let Some(c) = caption_patch {
        am.caption = Set(c);
    }
    if let Some(a) = alt_patch {
        am.alt_text = Set(a);
    }
    if let Some(featured) = patch.is_featured {
        am.is_featured = Set(featured);
    }
    let saved = am.update(&tx).await?;

    AuditLogModel::record_in_tx(
        &tx,
        actor.id,
        saved.pid,
        AuditPayload::EventPhotoUpdated {
            photo_id: saved.pid,
            event_id: event.pid,
            is_featured: saved.is_featured,
            has_caption: saved.caption.is_some(),
            has_alt_text: saved.alt_text.is_some(),
        },
    )
    .await?;

    let pending_count = event_photo_takedown_requests::Entity::find()
        .filter(event_photo_takedown_requests::Column::PhotoId.eq(saved.id))
        .filter(event_photo_takedown_requests::Column::Status.eq(TakedownStatus::Pending.as_str()))
        .count(&tx)
        .await?;
    tx.commit().await?;

    let audience = if event.status_enum().ok() == Some(EventStatus::Draft) {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        event.pid,
        format!("event:{}:photos", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    admin_photo_view(
        event.pid,
        &saved,
        album.and_then(|a| a.cover_photo_id),
        pending_count,
    )
}

/// Reorder active photos (`PUT /api/v1/admin/events/{event_id}/photos/order`).
pub async fn reorder_photos(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    photo_ids: &[Uuid],
) -> Result<AdminEventPhotosOverviewView, AppError> {
    if photo_ids.len() > MAX_REORDER_ITEMS {
        return Err(AppError::validation(
            "photo_ids",
            "length",
            "Too many photo_ids in reorder request.",
        ));
    }
    let mut seen = HashSet::with_capacity(photo_ids.len());
    for pid in photo_ids {
        if !seen.insert(*pid) {
            return Err(AppError::validation(
                "photo_ids",
                "duplicate",
                "Duplicate photo_id in reorder list.",
            ));
        }
    }

    let event_pid = parse_event_pid(event_id_raw)?;
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;

    // Lock active photos in deterministic id ASC order before staff/users per lock order.
    let active_photos =
        event_photos::Model::lock_all_active_for_event_ordered(&tx, event.id).await?;
    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, event_status, actor).await?;
    let actor_row = users::Model::find_by_id_for_share(&tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !policies::can_manage_event_photos(
        actor,
        actor_row.email_verified_at.is_some(),
        staff_role,
        event_status,
    ) {
        return Err(AppError::Forbidden);
    }

    if photo_ids.is_empty() && !active_photos.is_empty() {
        return Err(AppError::validation(
            "photo_ids",
            "empty",
            "photo_ids must not be empty when active photos exist.",
        ));
    }

    let mut by_pid: HashMap<Uuid, event_photos::Model> =
        active_photos.iter().map(|p| (p.pid, p.clone())).collect();
    for pid in photo_ids {
        if !by_pid.contains_key(pid) {
            return Err(AppError::validation(
                "photo_ids",
                "unknown_photo",
                "One or more photo_ids do not match active photos on this event.",
            ));
        }
    }

    // Preserve relative existing order for any photos omitted from a prefix reorder list.
    let mut remaining: Vec<event_photos::Model> = active_photos
        .into_iter()
        .filter(|p| !seen.contains(&p.pid))
        .collect();
    remaining.sort_by_key(|p| (p.display_order, p.id));

    let mut final_sequence = Vec::with_capacity(photo_ids.len() + remaining.len());
    for pid in photo_ids {
        if let Some(p) = by_pid.remove(pid) {
            final_sequence.push(p);
        }
    }
    final_sequence.extend(remaining);

    for (idx, photo) in final_sequence.into_iter().enumerate() {
        let target_order = i32::try_from(idx).unwrap_or(i32::MAX);
        if photo.display_order != target_order {
            let mut am: event_photos::ActiveModel = photo.into();
            am.display_order = Set(target_order);
            am.update(&tx).await?;
        }
    }

    AuditLogModel::record_in_tx(
        &tx,
        actor.id,
        event.pid,
        AuditPayload::EventPhotoReordered {
            event_id: event.pid,
            photo_count: photo_ids.len(),
        },
    )
    .await?;

    tx.commit().await?;

    let audience = if event_status == EventStatus::Draft {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        event.pid,
        format!("event:{}:photos", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    let settings = AppSettings::get(ctx)?;
    build_admin_overview(
        ctx,
        &event,
        settings.event_photos.max_photos_per_event,
        settings.event_photos.enabled,
    )
    .await
}

/// Soft-retire a photo (`DELETE /api/v1/admin/events/{event_id}/photos/{photo_id}`).
pub async fn retire_photo(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    photo_id_raw: &str,
) -> Result<(), AppError> {
    let event_pid = parse_event_pid(event_id_raw)?;
    let photo_pid = parse_photo_pid(photo_id_raw)?;
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let settings = AppSettings::get(ctx)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    let album = event_photo_albums::Model::find_by_event_id_for_update(&tx, event.id).await?;
    let photo = event_photos::Model::find_by_pid_and_event_for_update(&tx, photo_pid, event.id)
        .await?
        .ok_or(AppError::NotFound)?;
    let pending_requests =
        event_photo_takedown_requests::Model::lock_pending_for_photo_ordered(&tx, photo.id).await?;

    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, event_status, actor).await?;
    let actor_row = users::Model::find_by_id_for_share(&tx, actor.id)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if !policies::can_manage_event_photos(
        actor,
        actor_row.email_verified_at.is_some(),
        staff_role,
        event_status,
    ) {
        return Err(AppError::Forbidden);
    }

    if photo.status_enum()? == PhotoStatus::Retired {
        tx.commit().await?;
        return Ok(());
    }

    if let Some(a) = album {
        event_photo_albums::Model::clear_cover_if_matches_in_tx(&tx, a, photo.id, Some(actor.id))
            .await?;
    }

    let now = Utc::now().fixed_offset();
    let grace = i64::try_from(settings.event_photos.purge_grace_seconds).unwrap_or(3_600);
    let purge_at = now + TimeDelta::seconds(grace);
    let was_pending = photo.status_enum()? == PhotoStatus::Pending;

    let mut am: event_photos::ActiveModel = photo.clone().into();
    am.status = Set(PhotoStatus::Retired.as_str().to_string());
    am.retired_reason = Set(Some(
        PhotoRetiredReason::DeletedByOrganizer.as_str().to_string(),
    ));
    am.retired_at = Set(Some(now));
    am.upload_expires_at = Set(None);
    am.purge_after = Set(Some(if was_pending { now } else { purge_at }));
    am.purge_next_attempt_at = Set(Some(if was_pending { now } else { purge_at }));
    am.update(&tx).await?;

    for req in pending_requests {
        let mut ram: event_photo_takedown_requests::ActiveModel = req.into();
        ram.status = Set(TakedownStatus::ApprovedRemoved.as_str().to_string());
        ram.resolved_by = Set(Some(actor.id));
        ram.resolved_at = Set(Some(now));
        ram.resolution_note = Set(Some("Photo removed by organizer.".to_string()));
        ram.update(&tx).await?;
    }

    AuditLogModel::record_in_tx(
        &tx,
        actor.id,
        photo.pid,
        AuditPayload::EventPhotoRetired {
            photo_id: photo.pid,
            event_id: event.pid,
            reason: PhotoRetiredReason::DeletedByOrganizer.as_str(),
        },
    )
    .await?;

    tx.commit().await?;

    let audience = if event_status == EventStatus::Draft {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        event.pid,
        format!("event:{}:photos", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);
    Ok(())
}

/// Paginated takedown list (`GET /api/v1/admin/events/{event_id}/photo-takedown-requests`).
pub async fn list_takedown_requests(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    status_filter: TakedownFilterStatus,
    page: u64,
    page_size: u64,
) -> Result<AdminPhotoTakedownListView, AppError> {
    let event_pid = parse_event_pid(event_id_raw)?;
    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    let event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    event_staff::require_event_access(
        &ctx.db,
        event.id,
        event.status_enum()?,
        actor,
        EventStaffRole::CoOrganizer,
    )
    .await?;

    let safe_page = page.clamp(1, 1_000);
    let safe_size = page_size.clamp(1, 100);
    let offset = (safe_page - 1).saturating_mul(safe_size);

    let mut q = event_photo_takedown_requests::Entity::find()
        .filter(event_photo_takedown_requests::Column::EventId.eq(event.id));
    match status_filter {
        TakedownFilterStatus::Pending => {
            q = q.filter(
                event_photo_takedown_requests::Column::Status.eq(TakedownStatus::Pending.as_str()),
            );
        }
        TakedownFilterStatus::ApprovedRemoved => {
            q = q.filter(
                event_photo_takedown_requests::Column::Status
                    .eq(TakedownStatus::ApprovedRemoved.as_str()),
            );
        }
        TakedownFilterStatus::Dismissed => {
            q = q.filter(
                event_photo_takedown_requests::Column::Status
                    .eq(TakedownStatus::Dismissed.as_str()),
            );
        }
        TakedownFilterStatus::All => {}
    }

    let total = q.clone().count(&ctx.db).await?;
    let pending_count =
        event_photo_takedown_requests::Model::count_pending_for_event(&ctx.db, event.id).await?;
    let rows = q
        .order_by_desc(event_photo_takedown_requests::Column::CreatedAt)
        .order_by_desc(event_photo_takedown_requests::Column::Id)
        .limit(safe_size)
        .offset(offset)
        .all(&ctx.db)
        .await?;

    let photo_ids: Vec<i64> = rows.iter().map(|r| r.photo_id).collect();
    let mut user_ids: Vec<i64> = rows.iter().map(|r| r.requester_user_id).collect();
    user_ids.extend(rows.iter().filter_map(|r| r.resolved_by));
    user_ids.sort_unstable();
    user_ids.dedup();

    let photos_by_id: HashMap<i64, event_photos::Model> = if photo_ids.is_empty() {
        HashMap::new()
    } else {
        event_photos::Entity::find()
            .filter(event_photos::Column::Id.is_in(photo_ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|p| (p.id, p))
            .collect()
    };

    let users_by_id: HashMap<i64, users::Model> = if user_ids.is_empty() {
        HashMap::new()
    } else {
        users_entity::Entity::find()
            .filter(users_entity::Column::Id.is_in(user_ids))
            .all(&ctx.db)
            .await?
            .into_iter()
            .map(|u| (u.id, u))
            .collect()
    };

    let mut items = Vec::with_capacity(rows.len());
    for r in rows {
        let photo = photos_by_id
            .get(&r.photo_id)
            .ok_or_else(|| AppError::Internal("takedown photo FK missing".to_string()))?;
        let requester = users_by_id
            .get(&r.requester_user_id)
            .ok_or_else(|| AppError::Internal("takedown requester FK missing".to_string()))?;
        let resolved_by_user_id = r
            .resolved_by
            .and_then(|uid| users_by_id.get(&uid).map(|u| u.pid));
        let (thumb_url, _, _) = photo_urls(event.pid, photo.pid);
        items.push(AdminPhotoTakedownRequestView {
            id: r.pid,
            event_id: event.pid,
            photo_id: photo.pid,
            photo_thumb_url: thumb_url,
            photo_caption: photo.caption.clone(),
            photo_status: photo.status.clone(),
            requester_user_id: requester.pid,
            requester_name: requester.name.clone(),
            reason: r.reason,
            status: r.status,
            resolution_note: r.resolution_note,
            resolved_by_user_id,
            resolved_at: r.resolved_at.map(rfc3339),
            created_at: rfc3339(r.created_at),
            updated_at: rfc3339(r.updated_at),
        });
    }

    Ok(AdminPhotoTakedownListView {
        items,
        page: safe_page,
        page_size: safe_size,
        total,
        pending_count,
    })
}

/// Resolve one takedown request (`POST /api/v1/admin/events/{event_id}/photo-takedown-requests/{request_id}/resolve`).
pub async fn resolve_takedown_request(
    ctx: &AppContext,
    actor: &Actor,
    event_id_raw: &str,
    request_id_raw: &str,
    decision_raw: &str,
    resolution_note_raw: Option<String>,
) -> Result<AdminPhotoTakedownRequestView, AppError> {
    let event_pid = parse_event_pid(event_id_raw)?;
    let request_pid = parse_request_pid(request_id_raw)?;
    let decision = TakedownDecision::from_str(decision_raw)?;
    let resolution_note =
        normalize_optional_text(resolution_note_raw, "resolution_note", 500, false)?;

    event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;

    // Unlocked lookup of photo_id strictly to honor global lock order:
    // events -> albums -> photos -> takedown_requests -> staff_assignments -> users.
    let pre_event = events::Model::find_by_pid(&ctx.db, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let pre_req = event_photo_takedown_requests::Entity::find()
        .filter(event_photo_takedown_requests::Column::Pid.eq(request_pid))
        .filter(event_photo_takedown_requests::Column::EventId.eq(pre_event.id))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let event = events::Model::find_by_pid_for_update(&tx, event_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let event_status = event.status_enum()?;
    let album = event_photo_albums::Model::find_by_event_id_for_update(&tx, event.id).await?;
    let photo = event_photos::Entity::find_by_id(pre_req.photo_id)
        .filter(event_photos::Column::EventId.eq(event.id))
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::NotFound)?;
    let pending_for_photo =
        event_photo_takedown_requests::Model::lock_pending_for_photo_ordered(&tx, photo.id).await?;
    let target_req = event_photo_takedown_requests::Model::find_by_pid_and_event_for_update(
        &tx,
        request_pid,
        event.id,
    )
    .await?
    .ok_or(AppError::NotFound)?;

    let staff_role =
        event_staff::lock_event_staff_role_in_tx(&tx, event.id, event_status, actor).await?;
    let mut uids = vec![actor.id, target_req.requester_user_id];
    uids.sort_unstable();
    uids.dedup();
    let user_rows = users::Model::find_by_ids_for_share(&tx, &uids).await?;
    let actor_row = user_rows
        .iter()
        .find(|u| u.id == actor.id)
        .ok_or(AppError::Unauthorized)?;
    if !policies::can_manage_event_photos(
        actor,
        actor_row.email_verified_at.is_some(),
        staff_role,
        event_status,
    ) {
        return Err(AppError::Forbidden);
    }

    if target_req.status_enum()? != TakedownStatus::Pending {
        return Err(AppError::TakedownAlreadyResolved);
    }

    let now: DateTime<FixedOffset> = Utc::now().fixed_offset();
    let (updated_target, final_photo) = match decision {
        TakedownDecision::ApproveRemove => {
            if let Some(a) = album {
                event_photo_albums::Model::clear_cover_if_matches_in_tx(
                    &tx,
                    a,
                    photo.id,
                    Some(actor.id),
                )
                .await?;
            }

            let saved_photo = if photo.status_enum()? != PhotoStatus::Retired {
                let mut pam: event_photos::ActiveModel = photo.clone().into();
                pam.status = Set(PhotoStatus::Retired.as_str().to_string());
                pam.retired_reason = Set(Some(
                    PhotoRetiredReason::TakedownApproved.as_str().to_string(),
                ));
                pam.retired_at = Set(Some(now));
                pam.upload_expires_at = Set(None);
                // Accelerated 0s purge grace so next cleanup run removes S3 objects immediately.
                pam.purge_after = Set(Some(now));
                pam.purge_next_attempt_at = Set(Some(now));
                pam.update(&tx).await?
            } else {
                photo.clone()
            };

            let mut saved_target: Option<event_photo_takedown_requests::Model> = None;
            for req in pending_for_photo {
                let is_target = req.id == target_req.id;
                let note = if is_target {
                    resolution_note.clone()
                } else {
                    resolution_note
                        .clone()
                        .or_else(|| Some("Photo removed following takedown approval.".to_string()))
                };
                let mut ram: event_photo_takedown_requests::ActiveModel = req.into();
                ram.status = Set(TakedownStatus::ApprovedRemoved.as_str().to_string());
                ram.resolved_by = Set(Some(actor.id));
                ram.resolved_at = Set(Some(now));
                ram.resolution_note = Set(note);
                let updated = ram.update(&tx).await?;
                if is_target {
                    saved_target = Some(updated);
                }
            }
            let target_saved = saved_target.ok_or_else(|| {
                AppError::Internal("target pending takedown missing from locked set".to_string())
            })?;
            (target_saved, saved_photo)
        }
        TakedownDecision::Dismiss => {
            let mut ram: event_photo_takedown_requests::ActiveModel = target_req.clone().into();
            ram.status = Set(TakedownStatus::Dismissed.as_str().to_string());
            ram.resolved_by = Set(Some(actor.id));
            ram.resolved_at = Set(Some(now));
            ram.resolution_note = Set(resolution_note);
            (ram.update(&tx).await?, photo.clone())
        }
    };

    AuditLogModel::record_in_tx(
        &tx,
        actor.id,
        final_photo.pid,
        AuditPayload::EventPhotoTakedownResolved {
            request_id: updated_target.pid,
            photo_id: final_photo.pid,
            event_id: event.pid,
            decision: match decision {
                TakedownDecision::ApproveRemove => "approve_remove",
                TakedownDecision::Dismiss => "dismiss",
            },
        },
    )
    .await?;

    let requester = user_rows
        .iter()
        .find(|u| u.id == updated_target.requester_user_id)
        .ok_or_else(|| AppError::Internal("takedown requester missing".to_string()))?;
    let actor_pid = actor_row.pid;
    let requester_pid = requester.pid;
    let requester_name = requester.name.clone();
    tx.commit().await?;

    let audience = if event.status_enum().ok() == Some(EventStatus::Draft) {
        EventAudience::EventStaff {
            event_pid: event.pid,
            min_role: EventStaffRole::CoOrganizer,
        }
    } else {
        EventAudience::Public
    };
    realtime::publish_event_scoped(
        ctx,
        RealtimeModule::EventResources,
        event.pid,
        format!("event:{}:photos", event.pid),
        audience,
    );
    realtime::notify_audit_logged(ctx);

    let (thumb_url, _, _) = photo_urls(event.pid, final_photo.pid);
    Ok(AdminPhotoTakedownRequestView {
        id: updated_target.pid,
        event_id: event.pid,
        photo_id: final_photo.pid,
        photo_thumb_url: thumb_url,
        photo_caption: final_photo.caption,
        photo_status: final_photo.status,
        requester_user_id: requester_pid,
        requester_name,
        reason: updated_target.reason,
        status: updated_target.status,
        resolution_note: updated_target.resolution_note,
        resolved_by_user_id: Some(actor_pid),
        resolved_at: updated_target.resolved_at.map(rfc3339),
        created_at: rfc3339(updated_target.created_at),
        updated_at: rfc3339(updated_target.updated_at),
    })
}

/// Best-effort post-commit S3 cleanup for keys collected before `public.f_hard_delete_event(bigint)`.
pub async fn purge_deleted_event_photo_objects(ctx: &AppContext, object_keys: &[String]) {
    if object_keys.is_empty() {
        return;
    }
    let Ok(storage) = PhotoStorage::resolve(ctx) else {
        tracing::warn!(
            count = object_keys.len(),
            "skipping event photo S3 purge after hard delete: storage init failed"
        );
        return;
    };
    let timeout_dur = Duration::from_secs(
        AppSettings::get(ctx)
            .map(|s| s.event_photos.storage_timeout_seconds)
            .unwrap_or(10),
    );
    for key in object_keys {
        if let Err(err) = run_storage_timed(timeout_dur, storage.delete_object(key)).await {
            tracing::warn!(key, error = %err, "event photo S3 purge after event delete failed");
        }
    }
}
