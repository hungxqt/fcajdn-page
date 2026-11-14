//! Real client IP behind the reverse proxy (design 11.10): with `remote_ip` on and the source
//! matching what nginx sets, the app sees the address the proxy wrote, not a forged one.

use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serial_test::serial;

use crate::support::log_capture;

#[tokio::test]
#[serial]
async fn rightmost_forwarded_for_is_the_resolved_client_ip() {
    request::<App, _, _>(|request, _ctx| async move {
        log_capture::start();
        // nginx overwrites X-Forwarded-For with the peer address (`$remote_addr`), so the
        // header holds exactly one value; a client-supplied prefix would sit to its left.
        let response = request
            .get("/_ping")
            .add_header("x-forwarded-for", "198.51.100.77, 203.0.113.7")
            .await;
        let logs = log_capture::stop();
        assert_eq!(response.status_code(), 200);
        let line = logs
            .lines()
            .find(|l| l.contains("client ip resolved"))
            .unwrap_or_else(|| panic!("no client ip line in the logs"));
        assert!(line.contains("203.0.113.7"), "{line}");
        assert!(line.contains("forwarded"), "{line}");
        assert!(
            !line.contains("198.51.100.77"),
            "spoofed prefix used: {line}"
        );
    })
    .await;
}
