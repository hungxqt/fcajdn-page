//! Guards that storage-cleanup tasks are actually scheduled in the deployed worker configs,
//! so objects retired by event removal / banner replacement are purged without manual runs.

fn scheduled_runs(config: &str) -> Vec<String> {
    config
        .lines()
        .filter_map(|l| l.trim().strip_prefix("run:"))
        .map(|v| v.trim().trim_matches('"').to_string())
        .collect()
}

#[test]
fn event_banner_and_session_cleanup_are_scheduled_in_development_and_production() {
    for path in ["config/development.yaml", "config/production.yaml"] {
        let text = std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
            .expect("read config");
        let runs = scheduled_runs(&text);
        assert!(
            runs.iter().any(|r| r == "event_banner_cleanup"),
            "{path} does not schedule event_banner_cleanup (retired banner objects would never be purged)"
        );
        assert!(
            runs.iter().any(|r| r == "sponsor_logo_cleanup"),
            "{path} does not schedule sponsor_logo_cleanup (retired sponsor logo objects would never be purged)"
        );
        assert!(
            runs.iter().any(|r| r == "session_cleanup"),
            "{path} does not schedule session_cleanup (expired and revoked sessions would never be purged)"
        );
        assert!(
            runs.iter().any(|r| r == "chatops_sweep"),
            "{path} does not schedule chatops_sweep"
        );
        assert!(
            runs.iter().any(|r| r == "chatops_threshold_sweep"),
            "{path} does not schedule chatops_threshold_sweep"
        );
    }
}

#[test]
fn contribution_evidence_cleanup_and_inventory_sweep_are_scheduled() {
    for path in ["config/development.yaml", "config/production.yaml"] {
        let text = std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
            .expect("read config");
        let runs = scheduled_runs(&text);
        assert!(
            runs.iter().any(|r| r == "contribution_evidence_cleanup"),
            "{path} does not schedule contribution_evidence_cleanup (expired evidence uploads would never be purged)"
        );
        assert!(
            runs.iter()
                .any(|r| r == "contribution_evidence_cleanup mode:inventory"),
            "{path} does not schedule the contribution evidence inventory sweep"
        );
        assert!(
            text.contains("schedule: \"run every 30 minutes\"")
                && text.contains("schedule: \"0 50 3 * * * *\""),
            "{path} lacks the evidence cleanup (every 30 minutes) or inventory (03:50) schedule"
        );
    }
}

#[test]
fn contributions_reconcile_repair_is_scheduled_every_30_minutes() {
    for path in ["config/development.yaml", "config/production.yaml"] {
        let text = std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR")))
            .expect("read config");
        let runs = scheduled_runs(&text);
        assert!(
            runs.iter().any(|r| r
                == "contributions_reconcile mode:repair scope:recent triggered_by:scheduler"),
            "{path} does not schedule the contribution repair (failed hooks would never be repaired)"
        );
        let job = text
            .split("contributions_reconcile:")
            .nth(1)
            .expect("contributions_reconcile job");
        let schedule = job
            .lines()
            .find_map(|l| l.trim().strip_prefix("schedule:"))
            .map(|v| v.trim().trim_matches('"'));
        assert_eq!(schedule, Some("run every 30 minutes"), "{path}");
        let evidence = text.find("contribution_evidence_inventory_sweep:").unwrap();
        let reconcile = text.find("contributions_reconcile:").unwrap();
        assert!(
            reconcile > evidence,
            "{path}: the job follows the evidence jobs"
        );
    }
}
