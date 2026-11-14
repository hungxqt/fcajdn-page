use loco_rs::prelude::*;

use crate::{services::outbox, settings::AppSettings};

/// Scheduler job (design 10.1, 10.4.4 (g)-(i)): close abandoned outbox rows that are out of
/// attempts, then enqueue the rows that are due or whose lease expired. Idempotent and safe to
/// run concurrently with itself (`FOR UPDATE SKIP LOCKED`).
pub struct OutboxSweep;

#[async_trait]
impl Task for OutboxSweep {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "outbox_sweep".to_string(),
            detail: "Enqueue due outbox rows and close abandoned ones that are out of attempts.
Usage:
cargo loco task outbox_sweep"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let settings = AppSettings::get(app_context)?;
        let report = outbox::sweep_and_enqueue(app_context, &settings.notifications)
            .await
            .map_err(|e| {
                Error::string(&format!("outbox_sweep failed: {}", outbox::error_code(&e)))
            })?;
        println!(
            "Outbox sweep: {} marked, {} enqueue failure(s)",
            report.marked.len(),
            report.enqueue_failures
        );
        Ok(())
    }
}
