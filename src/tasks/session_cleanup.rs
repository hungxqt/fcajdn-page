use loco_rs::prelude::*;

use crate::{
    models::user_sessions::{self, CLEANUP_BATCH_SIZE},
    settings::AppSettings,
};

/// Scheduler job `session_cleanup`: hard-delete expired and long-revoked `user_sessions` rows
/// past `settings.auth_session.cleanup_retention_days`.
pub struct SessionCleanup;

#[async_trait]
impl Task for SessionCleanup {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "session_cleanup".to_string(),
            detail: "Delete expired and revoked user_sessions rows past retention.
Usage:
cargo loco task session_cleanup"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let settings = AppSettings::get(app_context)?;
        let deleted = user_sessions::purge_expired_and_revoked_batches(
            &app_context.db,
            settings.auth_session.cleanup_retention_days,
            CLEANUP_BATCH_SIZE,
        )
        .await
        .map_err(|e| Error::Message(format!("session_cleanup failed: {e}")))?;

        tracing::info!(deleted, "session_cleanup finished");
        Ok(())
    }
}
