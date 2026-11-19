use loco_rs::prelude::*;

use crate::services::auth_email;

/// Scheduler job: re-enqueue verification, email-ownership, email-change, and password-reset
/// requests whose job was lost before sending. Idempotent; the queue's unique key and the
/// worker's generation check prevent duplicates.
pub struct AuthEmailSweep;

#[async_trait]
impl Task for AuthEmailSweep {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "auth_email_sweep".to_string(),
            detail: "Re-enqueue auth emails whose job was lost before token issuance.
Usage:
cargo loco task auth_email_sweep"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        auth_email::sweep_unsent(app_context)
            .await
            .map_err(|e| Error::string(&format!("auth_email_sweep failed: {}", e.code())))?;
        Ok(())
    }
}
