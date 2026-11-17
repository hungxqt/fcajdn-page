use loco_rs::prelude::*;

use crate::models::{attendee_applications, events, speaker_submission_fallbacks};

/// Counter reconciliation (design 19.3.1 & 19.3.6). Checks that each event's
/// `registered_count` matches its `attendee`+`registered` rows (excluding `pending`/`rejected`)
/// and verifies the §19.3.6 attendee application invariants. Returns a non-zero error when any
/// mismatch or invariant violation is found (no personal data logged or returned).
pub struct CheckRegistrationCounters;

#[async_trait]
impl Task for CheckRegistrationCounters {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "check_registration_counters".to_string(),
            detail: "Report events whose registered_count differs from the number of registered \
attendee rows and verify §19.3.6 attendee application invariants; exits non-zero if any are found.
Usage:
cargo loco task check_registration_counters"
                .to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, _vars: &task::Vars) -> Result<()> {
        let mismatches = events::Model::registration_counter_mismatches(&app_context.db).await?;
        if !mismatches.is_empty() {
            for (pid, stored, actual) in &mismatches {
                tracing::error!(
                    task = "check_registration_counters",
                    event_pid = %pid,
                    registered_count = *stored,
                    actual = *actual,
                    "registration counter mismatch"
                );
            }
            tracing::error!(
                task = "check_registration_counters",
                mismatches = mismatches.len(),
                "check_registration_counters found mismatches"
            );
            return Err(Error::string(&format!(
                "registration counter mismatch on {} event(s)",
                mismatches.len()
            )));
        }

        let report = attendee_applications::Model::reconcile_invariants(&app_context.db).await?;
        if !report.is_clean() {
            tracing::error!(
                task = "check_registration_counters",
                attendee_without_application = report.attendee_without_application,
                attendee_decision_mismatch = report.attendee_decision_mismatch,
                attendee_self_review = report.attendee_self_review,
                active_participation_duplicates = report.active_participation_duplicates,
                "19.3.6 attendee_application invariant violation"
            );
            return Err(Error::string(&format!(
                "19.3.6 attendee_application invariant violation: \
                 attendee_without_application={}, attendee_decision_mismatch={}, \
                 attendee_self_review={}, active_participation_duplicates={}",
                report.attendee_without_application,
                report.attendee_decision_mismatch,
                report.attendee_self_review,
                report.active_participation_duplicates
            )));
        }

        // v1.7 (19.3.7): waiting list & attendee fallback integrity; a promotion stall only warns.
        let waitlist =
            speaker_submission_fallbacks::Model::reconcile_waitlist(&app_context.db).await?;
        if waitlist.promotion_stall > 0 {
            tracing::warn!(
                task = "check_registration_counters",
                promotion_stall = waitlist.promotion_stall,
                "open review slot while active users still wait; run promote-next (API-68)"
            );
        }
        if !waitlist.is_clean() {
            tracing::error!(
                task = "check_registration_counters",
                fallback_stuck = waitlist.fallback_stuck,
                fallback_link_mismatch = waitlist.fallback_link_mismatch,
                waitlisted_without_application = waitlist.waitlisted_without_application,
                "19.3.7 waiting list / fallback invariant violation"
            );
            return Err(Error::string(&format!(
                "19.3.7 waiting list / fallback invariant violation: fallback_stuck={},                  fallback_link_mismatch={}, waitlisted_without_application={}",
                waitlist.fallback_stuck,
                waitlist.fallback_link_mismatch,
                waitlist.waitlisted_without_application
            )));
        }

        tracing::info!(
            task = "check_registration_counters",
            mismatches = 0,
            "check_registration_counters finished"
        );
        Ok(())
    }
}
