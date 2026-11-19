//! Scheduled cleanup task for presentation submission files (Feature 19, design 4.5.6 & 4.5.9).

use loco_rs::prelude::*;

use crate::{errors::AppError, services::submission_files};

/// Scheduler job: expires abandoned pending uploads, applies post-terminal retention,
/// purges soft-deleted/rejected/superseded/expired storage objects in batches,
/// backfills legacy ETags, and supports `mode:audit`.
pub struct SubmissionFileCleanup;

#[async_trait]
impl Task for SubmissionFileCleanup {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "submission_file_cleanup".to_string(),
            detail: "Expire abandoned uploads, enforce file retention, and purge orphaned storage objects.
Usage:
cargo loco task submission_file_cleanup [mode:audit]"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        if vars.cli_arg("mode").is_ok_and(|v| v == "audit") {
            let summary = submission_files::run_active_integrity_audit(app_context).await?;
            tracing::info!(
                task = "submission_file_cleanup",
                mode = "audit",
                audited_active_files = summary.audited_active_files,
                backfilled_etags = summary.backfilled_etags,
                integrity_mismatches = summary.integrity_mismatches,
                "submission_file_cleanup audit finished"
            );
            if summary.integrity_mismatches > 0 {
                return Err(AppError::Internal(format!(
                    "submission file integrity audit found {} mismatch(es)",
                    summary.integrity_mismatches
                ))
                .into());
            }
            return Ok(());
        }

        let summary = submission_files::run_cleanup(app_context).await?;
        tracing::info!(
            task = "submission_file_cleanup",
            probe = ?summary.probe,
            expired_pending = summary.expired_pending,
            soft_deleted_retention = summary.soft_deleted_retention,
            purged_objects = summary.purged_objects,
            failed_purge_objects = summary.failed_purge_objects,
            backfilled_etags = summary.backfilled_etags,
            "submission_file_cleanup finished"
        );
        Ok(())
    }
}
