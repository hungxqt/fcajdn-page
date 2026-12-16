use std::collections::BTreeMap;

use loco_rs::prelude::*;
use serde::Serialize;
use serde_json::{json, Value};
use uuid::Uuid;

use super::guard::{Mode, DEV_ORIGIN};

#[derive(Default, Serialize)]
pub(super) struct Rows {
    pub(super) created: usize,
    pub(super) existing: usize,
    pub(super) skipped: usize,
    pub(super) mismatched: usize,
}

#[derive(Default, Serialize)]
pub(super) struct Report {
    pub(super) rows: BTreeMap<&'static str, Rows>,
    // Only table names and public fixture UUIDs, with no submitted content or credentials.
    pub(super) drift: Vec<String>,
    pub(super) observed: Value,
}

impl Report {
    pub(super) fn complete(&self) -> bool {
        self.drift.is_empty()
            && self
                .rows
                .values()
                .all(|rows| rows.skipped == 0 && rows.mismatched == 0)
    }

    pub(super) fn print(&self, mode: Mode) -> Result<()> {
        let main = super::fixtures::MAIN_EVENT;
        let history = super::fixtures::HISTORY_USER;
        let empty = super::fixtures::EMPTY_USER;
        let registrations = format!("{DEV_ORIGIN}/api/v1/admin/events/{main}/registrations");
        let history_url = |user: Uuid| {
            format!("{DEV_ORIGIN}/api/v1/admin/users/{user}/registrations?page=1&page_size=20")
        };
        let output = json!({
            "mode": mode.name(),
            "guard": {"marker": "present", "origin": DEV_ORIGIN, "database": "event_platform_dev"},
            "report": self,
            "d01": {
                "event_uuid": main,
                "public_event_url": format!("{DEV_ORIGIN}/events/{main}"),
                "admin_event_url": format!("{DEV_ORIGIN}/admin/events/{main}"),
                "registrations_url": registrations,
                "registrations_csv_url": format!("{registrations}.csv"),
                "expected": {
                    "total_attendees": 48, "registered_count": 24,
                    "active_intake_questions": 2, "intake_answers": 84,
                    "filters": [
                        { "query": "status=registered", "expected_count": 24 },
                        { "query": "status=pending", "expected_count": 12 },
                        { "query": "status=pending&stale_hours=48", "expected_count": 6 },
                        { "query": "status=rejected", "expected_count": 4 },
                        { "query": "status=cancelled", "expected_count": 4 },
                        { "query": "status=revoked", "expected_count": 4 },
                        { "query": "status=registered&reconfirmation_status=confirmed", "expected_count": 12 },
                        { "query": "status=registered&reconfirmation_status=pending", "expected_count": 8 },
                        { "query": "status=registered&reconfirmation_status=not_requested", "expected_count": 4 },
                        { "query": "status=cancelled&reconfirmation_status=released", "expected_count": 2 },
                        { "query": "status=cancelled&reconfirmation_status=auto_released", "expected_count": 2 },
                        { "query": "status=registered&q=nguyen", "expected_count": 10 },
                        { "query": "status=pending&q=nguyen", "expected_count": 5 },
                        { "query": "status=registered&q=d01-attendee-001%40example.test", "expected_count": 1 }
                    ]
                }
            },
            "d02": {
                "history_user_uuid": history, "history_url": history_url(history),
                "admin_history_user_url": format!("{DEV_ORIGIN}/admin/users/{history}"),
                "empty_user_uuid": empty, "empty_history_url": history_url(empty),
                "admin_empty_user_url": format!("{DEV_ORIGIN}/admin/users/{empty}"),
                "expected": {
                    "registrations": 26, "events": 24, "reapply_events": 2,
                    "legacy_without_application": 1, "manual_add": 1, "empty_registrations": 0,
                    "page_1_items": 20, "page_2_items": 6
                }
            }
        });
        let text = serde_json::to_string_pretty(&output)
            .map_err(|_| Error::string("seed_d01_d02 could not format the fixture report"))?;
        println!("{text}");
        Ok(())
    }
}
