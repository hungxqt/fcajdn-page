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
