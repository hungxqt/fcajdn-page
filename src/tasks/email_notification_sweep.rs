use loco_rs::prelude::*;

use crate::{services::email_notifications, settings::AppSettings};

/// Scheduler job (design 10.1, 10.4.5 (g), (h)): close abandoned email rows that are out of
/// attempts, then enqueue the rows that are due or whose lease expired. Idempotent and safe to
/// run concurrently with itself (`FOR UPDATE SKIP LOCKED`).
pub struct EmailNotificationSweep;

#[async_trait]
impl Task for EmailNotificationSweep {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "email_notification_sweep".to_string(),
            detail:
                "Enqueue due notification emails and close abandoned ones that are out of attempts.
Usage:
cargo loco task email_notification_sweep"
                    .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let settings = AppSettings::get(app_context)?;
        let report = email_notifications::sweep_and_enqueue(app_context, &settings.notifications)
            .await
            .map_err(|e| {
                Error::string(&format!(
                    "email_notification_sweep failed: {}",
                    email_notifications::error_code(&e)
                ))
            })?;
        println!(
            "Email notification sweep: {} marked, {} enqueue failure(s)",
            report.marked.len(),
            report.enqueue_failures
        );
        Ok(())
    }
}
