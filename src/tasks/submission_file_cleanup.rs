//! Scheduled cleanup task for presentation submission files (Feature 19, design 4.5.6 & 4.5.9).

use loco_rs::prelude::*;

use crate::services::submission_files;

/// Scheduler job: expires abandoned pending uploads, applies post-terminal retention,
/// and purges soft-deleted/rejected/superseded/expired storage objects in batches.
pub struct SubmissionFileCleanup;

#[async_trait]
impl Task for SubmissionFileCleanup {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "submission_file_cleanup".to_string(),
            detail: "Expire abandoned uploads, enforce file retention, and purge orphaned storage objects.
Usage:
cargo loco task submission_file_cleanup"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let summary = submission_files::run_cleanup(app_context).await?;
        tracing::info!(
            task = "submission_file_cleanup",
            probe = ?summary.probe,
            expired_pending = summary.expired_pending,
            soft_deleted_retention = summary.soft_deleted_retention,
            purged_objects = summary.purged_objects,
            failed_purge_objects = summary.failed_purge_objects,
            "submission_file_cleanup finished"
        );
        Ok(())
    }
}
