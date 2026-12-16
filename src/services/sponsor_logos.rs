//! Sponsor logo upload, deletion, optimistic concurrency, and cached binary delivery (`P3-F01`).
//!
//! Global lock order (§4):
//! 1. `sponsors FOR UPDATE`
//! 2. `users FOR SHARE` (actor verification)
//! 3. `sponsor_logos FOR UPDATE` (ascending `id`)
//! 4. `admin_audit_logs` insert (`record_in_tx`)

use std::{
    path::Path,
    time::{Duration, Instant},
};

use axum::body::Bytes;
use axum::extract::Request;
use chrono::{DateTime, Utc};
use loco_rs::{
    app::AppContext,
    config::StorageConfig,
    storage::{Storage, StorageError, StorageResult},
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, DatabaseTransaction, EntityTrait,
    IntoActiveModel, QueryFilter, QuerySelect,
};
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::{db_constraint, AppError},
    models::{
        admin_audit_logs::{AuditPayload, Model as AdminAuditLog},
        sponsor_logos::{
            self, build_object_key, format_binary_etag, parse_if_match_logo_version,
            SponsorLogoRetiredReason, SponsorLogoStatus, SPONSOR_LOGO_CONTENT_TYPE,
        },
        sponsors::{self, SponsorStatus},
        users,
    },
    services::{
        avatar_codec::{normalize_image, read_single_avatar_part, ImageDecodeSpec},
        begin_locking_tx,
        realtime::{self, EventAudience, RealtimeModule},
        submission_files::{classify_storage_error, StorageFailureKind},
    },
    settings::AppSettings,
};

pub enum FetchLogoResult {
    NotModified {
        etag: String,
    },
    Ok {
        bytes: Bytes,
        etag: String,
        content_type: &'static str,
    },
}

enum SponsorLogoStorage<'a> {
    RawS3(opendal::Operator),
    Loco(&'a Storage),
}

fn non_empty(value: &Option<String>) -> Option<String> {
    value
        .as_ref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

pub(crate) fn build_raw_s3_operator(
    cfg: &loco_rs::config::AwsStorageConfig,
) -> StorageResult<opendal::Operator> {
    let mut s3 = opendal::services::S3::default()
        .bucket(&cfg.bucket)
        .region(&cfg.region);
    if let Some(endpoint) = non_empty(&cfg.endpoint) {
        s3 = s3.endpoint(&endpoint);
    }
    if let (Some(ak), Some(sk)) = (
        non_empty(&cfg.access_key_id),
        non_empty(&cfg.secret_access_key),
    ) {
        s3 = s3.access_key_id(&ak).secret_access_key(&sk);
        if let Some(token) = non_empty(&cfg.session_token) {
            s3 = s3.session_token(&token);
        }
    }
    Ok(opendal::Operator::new(s3)?)
}

fn resolve_logo_storage(ctx: &AppContext) -> StorageResult<SponsorLogoStorage<'_>> {
    match &ctx.config.storage {
        StorageConfig::Aws(cfg) => Ok(SponsorLogoStorage::RawS3(build_raw_s3_operator(cfg)?)),
        _ => Ok(SponsorLogoStorage::Loco(&ctx.storage)),
    }
}

impl SponsorLogoStorage<'_> {
    async fn put_webp(&self, key: &str, bytes: Vec<u8>) -> StorageResult<()> {
        match self {
            Self::RawS3(op) => {
                op.write_with(key, bytes)
                    .content_type(SPONSOR_LOGO_CONTENT_TYPE)
                    .await?;
                Ok(())
            }
            Self::Loco(storage) => {
                let data = Bytes::from(bytes);
                storage.upload(Path::new(key), &data).await?;
                Ok(())
            }
        }
    }

    async fn get_bytes(&self, key: &str) -> StorageResult<Bytes> {
        match self {
            Self::RawS3(op) => Ok(op.read(key).await?.to_bytes()),
            Self::Loco(storage) => storage
                .download::<Vec<u8>>(Path::new(key))
                .await
                .map(Bytes::from),
        }
    }
}

async fn verify_admin_actor_in_tx(
    tx: &DatabaseTransaction,
    actor: &Actor,
    expected_tv: i32,
) -> Result<(), AppError> {
    if !policies::can_manage_sponsor_catalog(actor) {
        return Err(AppError::Forbidden);
    }
    let user = users::Model::find_by_ids_for_share(tx, &[actor.id])
        .await?
        .into_iter()
        .next()
        .ok_or(AppError::Unauthorized)?;
    if user.token_version != expected_tv {
        return Err(AppError::Unauthorized);
    }
    match user.account_status()? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if user.role()? != Role::Admin {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

fn map_put_storage_error(err: &StorageError, action: &str) -> AppError {
    match classify_storage_error(err) {
        StorageFailureKind::PermissionDenied => {
            AppError::StoragePermissionDenied(format!("sponsor logo {action}: {err}"))
        }
        _ => AppError::ServiceUnavailable(format!("sponsor logo {action} failed: {err}")),
    }
}

fn map_read_storage_error(
    err: &StorageError,
    missing_reported_as_404: bool,
    action: &str,
) -> AppError {
    match classify_storage_error(err) {
        StorageFailureKind::NotFound => AppError::SponsorLogoUnavailable,
        StorageFailureKind::PermissionDenied if !missing_reported_as_404 => {
            AppError::SponsorLogoUnavailable
        }
        StorageFailureKind::PermissionDenied => {
            AppError::StoragePermissionDenied(format!("sponsor logo {action}: {err}"))
        }
        _ => AppError::ServiceUnavailable(format!("sponsor logo {action} failed: {err}")),
    }
}

async fn retire_pending_row(
    ctx: &AppContext,
    sponsor_id: i64,
    pending_id: i64,
    reason: SponsorLogoRetiredReason,
) {
    let Ok(tx) = begin_locking_tx(&ctx.db).await else {
        return;
    };
    let _ = sponsors::Entity::find_by_id(sponsor_id)
        .lock_exclusive()
        .one(&tx)
        .await;
    if let Ok(Some(row)) = sponsor_logos::Entity::find_by_id(pending_id)
        .filter(sponsor_logos::Column::Status.eq(SponsorLogoStatus::Pending.as_str()))
        .lock_exclusive()
        .one(&tx)
        .await
    {
        let now = Utc::now();
        let mut am = row.into_active_model();
        am.status = Set(SponsorLogoStatus::Retired.as_str().to_string());
        am.retired_reason = Set(Some(reason.as_str().to_string()));
        am.retired_at = Set(Some(now.into()));
        am.upload_expires_at = Set(None);
        am.updated_at = Set(now.into());
        if am.update(&tx).await.is_ok() {
            let _ = tx.commit().await;
        }
    }
}

async fn retire_expired_pending_in_tx(
    tx: &DatabaseTransaction,
    rows: Vec<sponsor_logos::Model>,
    now: DateTime<Utc>,
) -> Result<Vec<sponsor_logos::Model>, AppError> {
    let mut live = Vec::with_capacity(rows.len());
    for row in rows {
        if row.status == SponsorLogoStatus::Pending.as_str()
            && row.upload_expires_at.is_some_and(|exp| exp.to_utc() <= now)
        {
            let mut am = row.into_active_model();
            am.status = Set(SponsorLogoStatus::Retired.as_str().to_string());
            am.retired_reason = Set(Some(SponsorLogoRetiredReason::Expired.as_str().to_string()));
            am.retired_at = Set(Some(now.into()));
            am.upload_expires_at = Set(None);
            am.updated_at = Set(now.into());
            am.update(tx).await?;
        } else {
            live.push(row);
        }
    }
    Ok(live)
}

/// Upload or replace a sponsor's logo (`PUT /api/v1/admin/sponsors/{sponsor_id}/logo`).
///
/// # Errors
/// Returns `400`, `401`, `403`, `404`, `409`, `412`, `413`, `415`, `428`, or `503`.
pub async fn upload_logo(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    sponsor_pid: Uuid,
    if_match: Option<&str>,
    req: Request,
) -> Result<(sponsors::Model, sponsor_logos::Model), AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let cfg = &settings.sponsor_logos;
    if !cfg.enabled {
        return Err(AppError::ServiceUnavailable(
            "sponsor logo uploads are disabled".to_string(),
        ));
    }
    if !policies::can_manage_sponsor_catalog(actor) {
        return Err(AppError::Forbidden);
    }

    let expected_version = parse_if_match_logo_version(if_match)?;
    let max_size_bytes = usize::try_from(cfg.max_size_bytes)
        .map_err(|_| AppError::Internal("invalid sponsor_logos.max_size_bytes".into()))?;
    let deadline = Instant::now() + Duration::from_millis(cfg.handler_budget_ms);

    let multipart = read_single_avatar_part(req, ctx, max_size_bytes).await?;
    let decode_spec = ImageDecodeSpec::from_sponsor_logos(cfg);
    let normalized =
        normalize_image(multipart, &decode_spec, cfg.decode_concurrency, deadline).await?;

    let size_bytes = i32::try_from(normalized.size_bytes).map_err(|_| AppError::PayloadTooLarge)?;
    let width = i32::try_from(normalized.width)
        .map_err(|_| AppError::Internal("normalized logo width overflow".into()))?;
    let height = i32::try_from(normalized.height)
        .map_err(|_| AppError::Internal("normalized logo height overflow".into()))?;

    let logo_pid = Uuid::new_v4();
    let object_key = build_object_key(&cfg.object_prefix, sponsor_pid, logo_pid);
    let pending_ttl = i64::try_from(cfg.pending_ttl_seconds).unwrap_or(300);

    // TX1: Acquire `sponsors FOR UPDATE -> users FOR SHARE -> sponsor_logos FOR UPDATE`
    // and reserve a single `pending` slot.
    let tx1 = begin_locking_tx(&ctx.db).await?;
    let sponsor = sponsors::lock_by_pid(&tx1, sponsor_pid).await?;
    verify_admin_actor_in_tx(&tx1, actor, expected_tv).await?;

    if sponsor.status != SponsorStatus::Active.as_str() {
        return Err(AppError::SponsorArchived);
    }
    if sponsor.logo_version != expected_version {
        return Err(AppError::PreconditionFailed);
    }

    let existing_logos = sponsor_logos::lock_for_sponsor(&tx1, sponsor.id).await?;
    let now = Utc::now();
    let live_logos = retire_expired_pending_in_tx(&tx1, existing_logos, now).await?;
    if live_logos
        .iter()
        .any(|l| l.status == SponsorLogoStatus::Pending.as_str())
    {
        return Err(AppError::ConcurrentUploadInProgress);
    }

    let upload_expires_at = now + chrono::Duration::seconds(pending_ttl);
    let pending_row = sponsor_logos::ActiveModel {
        pid: Set(logo_pid),
        sponsor_id: Set(sponsor.id),
        object_key: Set(object_key.clone()),
        status: Set(SponsorLogoStatus::Pending.as_str().to_string()),
        retired_reason: Set(None),
        content_type: Set(SPONSOR_LOGO_CONTENT_TYPE.to_string()),
        size_bytes: Set(size_bytes),
        width: Set(width),
        height: Set(height),
        sha256: Set(normalized.sha256.clone()),
        uploaded_by: Set(actor.id),
        upload_expires_at: Set(Some(upload_expires_at.into())),
        retired_at: Set(None),
        purged_at: Set(None),
        created_at: Set(now.into()),
        updated_at: Set(now.into()),
        ..Default::default()
    }
    .insert(&tx1)
    .await
    .map_err(|err| {
        if let Some(constraint) = db_constraint(&err) {
            if constraint == "uq_sponsor_logos_pending" {
                return AppError::ConcurrentUploadInProgress;
            }
        }
        AppError::from(err)
    })?;
    let sponsor_id = sponsor.id;
    tx1.commit().await?;

    // Storage PUT outside DB locks.
    let storage = resolve_logo_storage(ctx).map_err(|e| {
        AppError::ServiceUnavailable(format!("sponsor logo storage init failed: {e}"))
    })?;
    let put_timeout = Duration::from_secs(cfg.storage_timeout_seconds);
    match tokio::time::timeout(put_timeout, storage.put_webp(&object_key, normalized.bytes)).await {
        Ok(Ok(())) => {}
        Ok(Err(storage_err)) => {
            retire_pending_row(
                ctx,
                sponsor_id,
                pending_row.id,
                SponsorLogoRetiredReason::UploadFailed,
            )
            .await;
            return Err(map_put_storage_error(&storage_err, "upload"));
        }
        Err(_) => {
            retire_pending_row(
                ctx,
                sponsor_id,
                pending_row.id,
                SponsorLogoRetiredReason::UploadFailed,
            )
            .await;
            return Err(AppError::ServiceUnavailable(
                "sponsor logo storage upload timed out".to_string(),
            ));
        }
    }

    // TX2: Commit the newly uploaded active logo and retire any previous active logo.
    let tx2 = begin_locking_tx(&ctx.db).await?;
    let locked_sponsor = sponsors::lock_by_pid(&tx2, sponsor_pid).await?;
    verify_admin_actor_in_tx(&tx2, actor, expected_tv).await?;

    if locked_sponsor.status != SponsorStatus::Active.as_str() {
        let _ = tx2.rollback().await;
        retire_pending_row(
            ctx,
            sponsor_id,
            pending_row.id,
            SponsorLogoRetiredReason::UploadFailed,
        )
        .await;
        return Err(AppError::SponsorArchived);
    }
    if locked_sponsor.logo_version != expected_version {
        let _ = tx2.rollback().await;
        retire_pending_row(
            ctx,
            sponsor_id,
            pending_row.id,
            SponsorLogoRetiredReason::UploadFailed,
        )
        .await;
        return Err(AppError::PreconditionFailed);
    }

    let locked_logos = sponsor_logos::lock_for_sponsor(&tx2, locked_sponsor.id).await?;
    let finalize_now = Utc::now();
    let Some(target_pending) = locked_logos
        .iter()
        .find(|l| l.id == pending_row.id && l.status == SponsorLogoStatus::Pending.as_str())
        .cloned()
    else {
        return Err(AppError::ServiceUnavailable(
            "pending sponsor logo expired before commit".to_string(),
        ));
    };

    for prev in locked_logos
        .into_iter()
        .filter(|l| l.id != target_pending.id && l.status == SponsorLogoStatus::Active.as_str())
    {
        let mut am = prev.into_active_model();
        am.status = Set(SponsorLogoStatus::Retired.as_str().to_string());
        am.retired_reason = Set(Some(
            SponsorLogoRetiredReason::Replaced.as_str().to_string(),
        ));
        am.retired_at = Set(Some(finalize_now.into()));
        am.updated_at = Set(finalize_now.into());
        am.update(&tx2).await?;
    }

    let mut activate_am = target_pending.into_active_model();
    activate_am.status = Set(SponsorLogoStatus::Active.as_str().to_string());
    activate_am.upload_expires_at = Set(None);
    activate_am.retired_reason = Set(None);
    activate_am.retired_at = Set(None);
    activate_am.updated_at = Set(finalize_now.into());
    let active_logo = activate_am.update(&tx2).await?;

    let next_version = locked_sponsor.logo_version.saturating_add(1);
    let mut sp_am = locked_sponsor.into_active_model();
    sp_am.logo_version = Set(next_version);
    sp_am.updated_by = Set(Some(actor.id));
    sp_am.updated_at = Set(finalize_now.into());
    let updated_sponsor = sp_am.update(&tx2).await?;

    AdminAuditLog::record_in_tx(
        &tx2,
        actor.id,
        updated_sponsor.pid,
        AuditPayload::SponsorLogoUpdated {
            sponsor_id: updated_sponsor.pid,
            logo_id: active_logo.pid,
            logo_version: next_version,
        },
    )
    .await?;

    tx2.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:sponsors",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);
    Ok((updated_sponsor, active_logo))
}

/// Remove a sponsor's active logo (`DELETE /api/v1/admin/sponsors/{sponsor_id}/logo`).
///
/// # Errors
/// Returns `400`, `401`, `403`, `404`, `409`, `412`, or `428`.
pub async fn delete_logo(
    ctx: &AppContext,
    actor: &Actor,
    expected_tv: i32,
    sponsor_pid: Uuid,
    if_match: Option<&str>,
) -> Result<sponsors::Model, AppError> {
    if !policies::can_manage_sponsor_catalog(actor) {
        return Err(AppError::Forbidden);
    }
    let expected_version = parse_if_match_logo_version(if_match)?;

    let tx = begin_locking_tx(&ctx.db).await?;
    let sponsor = sponsors::lock_by_pid(&tx, sponsor_pid).await?;
    verify_admin_actor_in_tx(&tx, actor, expected_tv).await?;

    if sponsor.status != SponsorStatus::Active.as_str() {
        return Err(AppError::SponsorArchived);
    }
    if sponsor.logo_version != expected_version {
        return Err(AppError::PreconditionFailed);
    }

    let now = Utc::now();
    let logos = sponsor_logos::lock_for_sponsor(&tx, sponsor.id).await?;
    let live_logos = retire_expired_pending_in_tx(&tx, logos, now).await?;
    if live_logos
        .iter()
        .any(|l| l.status == SponsorLogoStatus::Pending.as_str())
    {
        return Err(AppError::ConcurrentUploadInProgress);
    }

    let active_logo = live_logos
        .into_iter()
        .find(|l| l.status == SponsorLogoStatus::Active.as_str())
        .ok_or(AppError::SponsorLogoUnavailable)?;
    let retired_logo_pid = active_logo.pid;

    let mut logo_am = active_logo.into_active_model();
    logo_am.status = Set(SponsorLogoStatus::Retired.as_str().to_string());
    logo_am.retired_reason = Set(Some(SponsorLogoRetiredReason::Removed.as_str().to_string()));
    logo_am.retired_at = Set(Some(now.into()));
    logo_am.updated_at = Set(now.into());
    logo_am.update(&tx).await?;

    let next_version = sponsor.logo_version.saturating_add(1);
    let mut sp_am = sponsor.into_active_model();
    sp_am.logo_version = Set(next_version);
    sp_am.updated_by = Set(Some(actor.id));
    sp_am.updated_at = Set(now.into());
    let updated_sponsor = sp_am.update(&tx).await?;

    AdminAuditLog::record_in_tx(
        &tx,
        actor.id,
        updated_sponsor.pid,
        AuditPayload::SponsorLogoDeleted {
            sponsor_id: updated_sponsor.pid,
            logo_id: retired_logo_pid,
            logo_version: next_version,
        },
    )
    .await?;

    tx.commit().await?;
    realtime::publish(
        ctx,
        RealtimeModule::Community,
        "public:sponsors",
        EventAudience::Public,
    );
    realtime::notify_audit_logged(ctx);
    Ok(updated_sponsor)
}

fn if_none_match_matches(header_val: Option<&str>, etag: &str) -> bool {
    let Some(raw) = header_val.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    raw.split(',')
        .map(str::trim)
        .any(|candidate| candidate == "*" || candidate == etag)
}

/// Fetch active logo WebP bytes (`GET /api/v1/sponsors/{sponsor_id}/logo/{logo_id}`).
///
/// # Errors
/// Returns `404` when sponsor or active logo is missing, or `503` on storage failure.
pub async fn fetch_active_logo(
    ctx: &AppContext,
    sponsor_pid: Uuid,
    logo_pid: Uuid,
    if_none_match: Option<&str>,
) -> Result<FetchLogoResult, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let sponsor = sponsors::find_by_pid(&ctx.db, sponsor_pid)
        .await?
        .ok_or(AppError::SponsorNotFound)?;

    let logo = sponsor_logos::Entity::find()
        .filter(sponsor_logos::Column::SponsorId.eq(sponsor.id))
        .filter(sponsor_logos::Column::Pid.eq(logo_pid))
        .filter(sponsor_logos::Column::Status.eq(SponsorLogoStatus::Active.as_str()))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::SponsorLogoUnavailable)?;

    let etag = format_binary_etag(&logo.sha256);
    if if_none_match_matches(if_none_match, &etag) {
        return Ok(FetchLogoResult::NotModified { etag });
    }

    let storage = resolve_logo_storage(ctx).map_err(|e| {
        AppError::ServiceUnavailable(format!("sponsor logo storage init failed: {e}"))
    })?;
    let timeout_dur = Duration::from_secs(settings.sponsor_logos.storage_timeout_seconds);
    let bytes = match tokio::time::timeout(timeout_dur, storage.get_bytes(&logo.object_key)).await {
        Ok(Ok(b)) => b,
        Ok(Err(err)) => {
            return Err(map_read_storage_error(
                &err,
                settings
                    .submission_files
                    .missing_object_reported_as_not_found,
                "download",
            ));
        }
        Err(_) => {
            return Err(AppError::ServiceUnavailable(
                "sponsor logo download timed out".to_string(),
            ));
        }
    };

    Ok(FetchLogoResult::Ok {
        bytes,
        etag,
        content_type: SPONSOR_LOGO_CONTENT_TYPE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn if_none_match_handles_exact_list_and_wildcard() {
        let etag = "\"0123456789abcdef\"";
        assert!(if_none_match_matches(Some(etag), etag));
        assert!(if_none_match_matches(
            Some("\"other\", \"0123456789abcdef\""),
            etag
        ));
        assert!(if_none_match_matches(Some("*"), etag));
        assert!(!if_none_match_matches(Some("W/\"0123456789abcdef\""), etag));
        assert!(!if_none_match_matches(None, etag));
    }
}
