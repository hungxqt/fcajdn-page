use loco_rs::prelude::*;

use crate::models::events;

/// Counter reconciliation (design 19.3). Prints the number of events whose `registered_count`
/// disagrees with their `registered` rows, then their public ids (no personal data). Returns an
/// error, hence a non-zero exit code of `cargo loco task`, when any mismatch exists.
pub struct CheckRegistrationCounters;

#[async_trait]
impl Task for CheckRegistrationCounters {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "check_registration_counters".to_string(),
            detail: "Report events whose registered_count differs from the number of registered \
rows; exits non-zero if any are found.
Usage:
cargo loco task check_registration_counters"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let mismatches = events::Model::registration_counter_mismatches(&app_context.db).await?;
        println!("Registration counter mismatches: {}", mismatches.len());
        if mismatches.is_empty() {
            return Ok(());
        }
        for (pid, stored, actual) in &mismatches {
            println!("event {pid}: registered_count={stored} actual={actual}");
        }
        tracing::error!(
            mismatches = mismatches.len(),
            "check_registration_counters found mismatches"
        );
        Err(Error::string(&format!(
            "registration counter mismatch on {} event(s)",
            mismatches.len()
        )))
    }
}
