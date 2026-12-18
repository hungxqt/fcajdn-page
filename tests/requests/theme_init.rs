//! `GET /theme-init.js`: the pre-render theme script with `settings.theme.ink_theme_enabled`
//! baked in (plan D1, A9).

use std::sync::Arc;

use axum::http::header;
use event_platform::{app::App, controllers::theme_init::FLAG_LINE, settings::AppSettings};
use loco_rs::testing::prelude::*;
use serial_test::serial;

const DISABLED_FLAG_LINE: &str = "var inkTheme = 'disabled'; // @server-flag";

fn header_str(resp: &axum_test::TestResponse, name: header::HeaderName) -> String {
    resp.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_owned))
        .unwrap_or_default()
}

fn assert_script_headers(resp: &axum_test::TestResponse) {
    assert_eq!(
        header_str(resp, header::CONTENT_TYPE),
        "text/javascript; charset=utf-8"
    );
    assert_eq!(header_str(resp, header::CACHE_CONTROL), "no-cache");
    assert_eq!(header_str(resp, header::X_CONTENT_TYPE_OPTIONS), "nosniff");
}

#[tokio::test]
#[serial]
async fn theme_init_script_is_served_with_ink_enabled_by_default() {
    request::<App, _, _>(|request, _ctx| async move {
        let resp = request.get("/theme-init.js").await;
        assert_eq!(resp.status_code(), 200);
        assert_script_headers(&resp);

        let body = resp.text();
        assert!(body.contains(FLAG_LINE), "flag line missing: {body}");
        assert!(body.contains("'enabled'"));
        assert!(!body.contains(DISABLED_FLAG_LINE));
        assert!(body.contains("fcaj:theme"));
        assert!(!body.contains("import ") && !body.contains("export "));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn theme_init_script_reports_ink_disabled_when_the_flag_is_off() {
    request::<App, _, _>(|request, ctx| async move {
        let mut next = (*AppSettings::get(&ctx).expect("AppSettings")).clone();
        next.theme.ink_theme_enabled = false;
        ctx.shared_store.insert(Arc::new(next));

        let resp = request.get("/theme-init.js").await;
        assert_eq!(resp.status_code(), 200);
        assert_script_headers(&resp);

        let body = resp.text();
        assert!(
            body.contains(DISABLED_FLAG_LINE),
            "flag line missing: {body}"
        );
        assert!(body.contains("'disabled'"));
        assert!(!body.contains("'enabled';"));
    })
    .await;
}
