//! Pre-download integrity verification and presigned download URL issuance
//! (API-29, API-42, API-75, V26).

use std::{path::Path, time::Duration};

use chrono::{DateTime, Utc};
use loco_rs::app::AppContext;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::{
    authz::{
        policies::{
            can_download_public_library_slide, can_download_shared_program_slide,
            can_download_submission_file_for_event, can_view_own_participation,
        },
        AccountStatus, Actor, EventStaffRole, Role,
    },
    errors::AppError,
    models::{
        _entities::{event_participations, events, users},
        community_resources::ResourceSourceKind,
        events::EventStatus,
        resource_access_counters, speaker_submission_files, speaker_submissions,
    },
    services::event_staff,
    settings::AppSettings,
};

use super::{
    parse_pid,
    storage_driver::{
        classify_storage_error, resolve_submission_storage, verify_object_against_row,
        ObjectIntegrityCheck, StorageFailureKind,
    },
};

/// Result returned by `presign_download_*` (API-29, API-42).
#[derive(Debug, Clone)]
pub struct DownloadUrlResult {
    pub url: String,
    pub expires_at: DateTime<Utc>,
}

async fn presign_download_inner(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    file_pid: &str,
    admin_route: bool,
) -> Result<DownloadUrlResult, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }
    if admin_route {
        event_staff::ensure_organizer_or_admin_candidate(&ctx.db, actor).await?;
    }

    let sub_pid = parse_pid(submission_pid)?;
    let f_pid = parse_pid(file_pid)?;

    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let (actor_email_verified, staff_role) = if admin_route {
        let event = events::Entity::find_by_id(part.event_id)
            .one(&ctx.db)
            .await?
            .ok_or(AppError::NotFound)?;
        let role = event_staff::require_event_access(
            &ctx.db,
            event.id,
            event.status_enum()?,
            actor,
            EventStaffRole::CoOrganizer,
        )
        .await?;
        (true, role)
    } else {
        if !can_view_own_participation(actor.id, part.user_id) {
            return Err(AppError::NotFound);
        }
        (false, None)
    };

    let file = speaker_submission_files::Model::find_by_pid_and_submission(&ctx.db, f_pid, sub.id)
        .await?
        .ok_or(AppError::NotFound)?;

    if !can_download_submission_file_for_event(
        actor,
        actor_email_verified,
        staff_role,
        part.user_id,
        sub.id,
        file.submission_id,
        &file.status,
    ) {
        return Err(AppError::NotFound);
    }

    let settings = AppSettings::get(ctx)?;
    let ttl_secs = settings.submission_files.download_url_ttl_seconds;

    verify_active_file_object_integrity(ctx, &file).await?;

    let presigned = ctx
        .storage
        .presign_get(Path::new(&file.object_key), Duration::from_secs(ttl_secs))
        .await
        .map_err(|e| {
            AppError::Internal(format!(
                "storage presign_get failed for file_pid={}: {e}",
                file.pid
            ))
        })?;

    let ttl_i64 = i64::try_from(ttl_secs).unwrap_or(300);
    let expires_at = Utc::now() + chrono::Duration::seconds(ttl_i64);

    tracing::info!(
        file_pid = %file.pid,
        submission_pid = %sub.pid,
        user_pid = %actor.pid,
        admin_route,
        "submission file download url issued"
    );

    Ok(DownloadUrlResult {
        url: presigned.url(),
        expires_at,
    })
}

/// Verify an `active` file's storage object size and pinned `ETag` BEFORE minting a presigned GET
/// URL (`V26` gate for `API-29`, `API-42`, and `API-75`). Must run outside any DB transaction.
pub async fn verify_active_file_object_integrity(
    ctx: &AppContext,
    file: &speaker_submission_files::Model,
) -> Result<(), AppError> {
    let settings = AppSettings::get(ctx)?;
    let storage = resolve_submission_storage(ctx).map_err(|err| {
        if classify_storage_error(&err) == StorageFailureKind::Transient {
            AppError::ServiceUnavailable(format!("storage initialization failed: {err}"))
        } else {
            AppError::Internal(format!("storage initialization failed: {err}"))
        }
    })?;

    match verify_object_against_row(&storage, file, &settings.submission_files, "stat_download")
        .await?
    {
        ObjectIntegrityCheck::Match { etag } => {
            if file.etag.is_none() && Utc::now() > file.upload_expires_at.to_utc() {
                if let Some(actual) = etag {
                    if let Err(err) = speaker_submission_files::Model::backfill_etag_if_null(
                        &ctx.db, file.id, &actual,
                    )
                    .await
                    {
                        tracing::warn!(
                            file_pid = %file.pid,
                            error = %err,
                            "opportunistic submission file etag backfill failed"
                        );
                    }
                }
            }
            Ok(())
        }
        ObjectIntegrityCheck::Mismatch {
            reason,
            expected_etag,
            actual_etag,
            actual_size,
        } => {
            tracing::error!(
                security_alert = "submission_file_integrity_mismatch",
                reason,
                file_pid = %file.pid,
                submission_id = file.submission_id,
                expected_size = ?file.size_bytes,
                actual_size = ?actual_size,
                expected_etag = ?expected_etag,
                actual_etag = ?actual_etag,
                "active submission file failed pre-download integrity check"
            );
            Err(AppError::FileIntegrityMismatch)
        }
    }
}

/// Issue a short-lived presigned GET URL for the submission owner (API-29).
pub async fn presign_download_for_author(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    file_pid: &str,
) -> Result<DownloadUrlResult, AppError> {
    presign_download_inner(ctx, actor, submission_pid, file_pid, false).await
}

/// Issue a short-lived presigned GET URL for an admin reviewer (API-42).
pub async fn presign_download_for_admin(
    ctx: &AppContext,
    actor: &Actor,
    submission_pid: &str,
    file_pid: &str,
) -> Result<DownloadUrlResult, AppError> {
    presign_download_inner(ctx, actor, submission_pid, file_pid, true).await
}

/// Issue a short-lived presigned GET URL for a confirmed event participant (`attendee/registered`,
/// `speaker/approved` on the same event, or active `Admin`) once `now >= event.starts_at` and both
/// `speaker_share_slides` and `admin_share_slides_approved` are `true` (`API-75`).
pub async fn presign_shared_program_slide(
    ctx: &AppContext,
    actor: &Actor,
    event_pid: &str,
    submission_pid: &str,
) -> Result<DownloadUrlResult, AppError> {
    if actor.status != AccountStatus::Active {
        return Err(AppError::Forbidden);
    }

    let ev_pid = parse_pid(event_pid)?;
    let sub_pid = parse_pid(submission_pid)?;

    let event = events::Entity::find()
        .filter(events::Column::Pid.eq(ev_pid))
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::NotFound);
    }

    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, sub_pid)
        .await?
        .ok_or(AppError::NotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;

    // Never reveal unapproved or cross-event submissions on the public program route.
    if part.event_id != event.id
        || part.participation_type != "speaker"
        || part.status != "approved"
    {
        return Err(AppError::NotFound);
    }

    let speaker = users::Entity::find_by_id(part.user_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if speaker.account_status()? != AccountStatus::Active {
        return Err(AppError::NotFound);
    }

    if event_status == EventStatus::Cancelled {
        return Err(AppError::SlidesNotAvailable {
            reason: "event_cancelled",
        });
    }
    let now = Utc::now();
    let event_starts_utc = event.starts_at.to_utc();
    if now < event_starts_utc {
        return Err(AppError::SlidesNotAvailable {
            reason: "event_not_started",
        });
    }

    let active_file =
        speaker_submission_files::Model::find_active_for_submission(&ctx.db, sub.id).await?;
    let Some(file) = active_file else {
        return Err(AppError::SlidesNotAvailable {
            reason: "not_shared",
        });
    };
    if !sub.speaker_share_slides || !sub.admin_share_slides_approved {
        return Err(AppError::SlidesNotAvailable {
            reason: "not_shared",
        });
    }

    let viewer_part = if actor.role == Role::Admin {
        None
    } else {
        // A person can hold an attendee and a speaker row at once: the admitting one decides.
        event_participations::Model::find_viewer_admission_pair(&ctx.db, event.id, actor.id).await?
    };
    let viewer_part_pair = viewer_part
        .as_ref()
        .map(|(kind, status)| (kind.as_str(), status.as_str()));

    if !can_download_shared_program_slide(
        actor,
        event_status,
        now,
        event_starts_utc,
        viewer_part_pair,
        &part.status,
        sub.speaker_share_slides,
        sub.admin_share_slides_approved,
        Some(file.status.as_str()),
    ) {
        return Err(AppError::Forbidden);
    }

    mint_verified_slide_download_url(ctx, &file, sub.pid, event.pid, Some(actor.pid), false).await
}

/// Issue a short-lived presigned GET URL (`300s`) for a Resource Library slide (`P4-F02`).
///
/// Public when `event.status == Completed` and all 4 slide flags (`speaker_share_slides`,
/// `admin_share_slides_approved`, `speaker_allow_public_slides`, `admin_public_slides_approved`)
/// are `true`. Otherwise falls back to strict participant-gated access
/// (`can_download_shared_program_slide`), returning `401` to anonymous callers and `403` to
/// non-participants. Atomically increments `resource_access_counters` only after S3 integrity
/// verification and presign succeed.
pub async fn presign_public_library_slide(
    ctx: &AppContext,
    viewer: Option<&Actor>,
    submission_pid: &str,
) -> Result<DownloadUrlResult, AppError> {
    let sub_pid = parse_pid(submission_pid)?;

    let sub = speaker_submissions::Model::find_by_pid(&ctx.db, sub_pid)
        .await?
        .ok_or(AppError::ResourceNotFound)?;
    let part = event_participations::Entity::find_by_id(sub.participation_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::ResourceNotFound)?;
    if part.participation_type != "speaker" || part.status != "approved" {
        return Err(AppError::ResourceNotFound);
    }

    let event = events::Entity::find_by_id(part.event_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::ResourceNotFound)?;
    let event_status = event.status_enum()?;
    if event_status == EventStatus::Draft {
        return Err(AppError::ResourceNotFound);
    }

    let speaker = users::Entity::find_by_id(part.user_id)
        .one(&ctx.db)
        .await?
        .ok_or(AppError::ResourceNotFound)?;
    if speaker.account_status()? != AccountStatus::Active {
        return Err(AppError::ResourceNotFound);
    }

    if event_status == EventStatus::Cancelled {
        return Err(AppError::SlidesNotAvailable {
            reason: "event_cancelled",
        });
    }

    let active_file =
        speaker_submission_files::Model::find_active_for_submission(&ctx.db, sub.id).await?;
    let Some(file) = active_file else {
        return Err(AppError::SlidesNotAvailable {
            reason: "not_shared",
        });
    };

    let public_allowed = can_download_public_library_slide(
        event_status,
        &part.status,
        sub.speaker_share_slides,
        sub.admin_share_slides_approved,
        sub.speaker_allow_public_slides,
        sub.admin_public_slides_approved,
        Some(file.status.as_str()),
    );

    if !public_allowed {
        if !sub.speaker_share_slides || !sub.admin_share_slides_approved {
            return Err(AppError::SlidesNotAvailable {
                reason: "not_shared",
            });
        }
        let now = Utc::now();
        let event_starts_utc = event.starts_at.to_utc();
        if now < event_starts_utc {
            return Err(AppError::SlidesNotAvailable {
                reason: "event_not_started",
            });
        }

        let Some(actor) = viewer else {
            return Err(AppError::Unauthorized);
        };
        if actor.status != AccountStatus::Active {
            return Err(AppError::Forbidden);
        }

        let viewer_part = if actor.role == Role::Admin {
            None
        } else {
            event_participations::Model::find_viewer_admission_pair(&ctx.db, event.id, actor.id)
                .await?
        };
        let viewer_part_pair = viewer_part
            .as_ref()
            .map(|(kind, status)| (kind.as_str(), status.as_str()));

        if !can_download_shared_program_slide(
            actor,
            event_status,
            now,
            event_starts_utc,
            viewer_part_pair,
            &part.status,
            sub.speaker_share_slides,
            sub.admin_share_slides_approved,
            Some(file.status.as_str()),
        ) {
            return Err(AppError::Forbidden);
        }
    }

    mint_verified_slide_download_url(
        ctx,
        &file,
        sub.pid,
        event.pid,
        viewer.map(|a| a.pid),
        public_allowed,
    )
    .await
}

async fn mint_verified_slide_download_url(
    ctx: &AppContext,
    file: &speaker_submission_files::Model,
    sub_pid: uuid::Uuid,
    event_pid: uuid::Uuid,
    viewer_pid: Option<uuid::Uuid>,
    public_library_tier: bool,
) -> Result<DownloadUrlResult, AppError> {
    let settings = AppSettings::get(ctx)?;
    let ttl_secs = settings.submission_files.download_url_ttl_seconds;

    verify_active_file_object_integrity(ctx, file).await?;

    let presigned = ctx
        .storage
        .presign_get(Path::new(&file.object_key), Duration::from_secs(ttl_secs))
        .await
        .map_err(|e| {
            AppError::Internal(format!(
                "storage presign_get failed for shared slide file_pid={}: {e}",
                file.pid
            ))
        })?;

    resource_access_counters::Model::increment(&ctx.db, ResourceSourceKind::SpeakerSlide, sub_pid)
        .await?;

    let ttl_i64 = i64::try_from(ttl_secs).unwrap_or(300);
    let expires_at = Utc::now() + chrono::Duration::seconds(ttl_i64);

    tracing::info!(
        file_pid = %file.pid,
        submission_pid = %sub_pid,
        event_pid = %event_pid,
        viewer_pid = ?viewer_pid,
        public_library_tier,
        "shared slide download url issued"
    );

    Ok(DownloadUrlResult {
        url: presigned.url(),
        expires_at,
    })
}
