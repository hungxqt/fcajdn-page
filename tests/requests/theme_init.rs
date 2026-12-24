//! `GET /theme-init.js`: the pre-render theme script, with the admin runtime switch
//! `ink_theme_enabled` baked in (plan D1, A9; ADR-057 decision 13; design 2.4 AC 39, 45).

use axum::http::header;
use event_platform::{
    app::App,
    controllers::theme_init::FLAG_LINE,
    services::feature_switches::{FeatureSwitch, FeatureSwitches},
};
use loco_rs::testing::prelude::*;
use serde_json::json;
use serial_test::serial;
use std::sync::Arc;

use crate::{
    requests::admin_contributions::admin_with,
    support::{execute, TestRequestSessionExt},
};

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
async fn theme_init_script_reports_ink_disabled_when_the_switch_row_is_off() {
    request::<App, _, _>(|request, ctx| async move {
        execute(
            &ctx,
            "UPDATE system_feature_flags SET enabled = FALSE WHERE key = 'ink_theme_enabled'",
            Vec::new(),
        )
        .await;
        let switches = ctx
            .shared_store
            .get::<Arc<FeatureSwitches>>()
            .expect("FeatureSwitches");
        switches.refresh_now(&ctx.db).await.unwrap();
        assert!(!switches.snapshot().value(FeatureSwitch::InkTheme));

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

/// AC 39: a flip on `/admin/settings` reaches the next `GET /theme-init.js` with no restart,
/// and the script keeps `no-cache` and `nosniff`.
#[tokio::test]
#[serial]
async fn ac39_an_admin_flip_reaches_the_next_script_request_without_a_restart() {
    request::<App, _, _>(|request, ctx| async move {
        let (_admin, session) = admin_with(&request, &ctx, "lb-ti-a@example.test", &[]).await;
        let url = "/api/v1/admin/settings/feature-switches";

        let before = request.get("/theme-init.js").await;
        assert_script_headers(&before);
        assert!(before.text().contains("var inkTheme = 'enabled';"));

        let flip = request
            .patch(url)
            .with_session(&session)
            .json(&json!({ "switch": "ink_theme_enabled", "enabled": false }))
            .await;
        assert_eq!(flip.status_code(), 200, "{}", flip.text());
        let off = request.get("/theme-init.js").await;
        assert_script_headers(&off);
        assert!(off.text().contains(DISABLED_FLAG_LINE));

        let flip = request
            .patch(url)
            .with_session(&session)
            .json(&json!({ "switch": "ink_theme_enabled", "enabled": true }))
            .await;
        assert_eq!(flip.status_code(), 200, "{}", flip.text());
        let on = request.get("/theme-init.js").await;
        assert_script_headers(&on);
        assert!(on.text().contains(FLAG_LINE));
    })
    .await;
}

/// AC 45: nginx serves `/theme-init.js` from the static zone with no proxy cache and no
/// `add_header`, so the app's `no-cache` reaches the browser and a flip applies on the next load.
#[test]
fn ac45_nginx_theme_init_location_has_no_proxy_cache_and_no_add_header() {
    let template = std::fs::read_to_string(format!(
        "{}/deploy/nginx/nginx.conf.template",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("read nginx template");
    let start = template
        .find("location = /theme-init.js {")
        .expect("theme-init location");
    let block = &template[start..start + template[start..].find("\n    }").unwrap()];
    assert!(block.contains("limit_req zone=static"), "{block}");
    assert!(block.contains("proxy_pass http://api_upstream;"), "{block}");
    assert!(!block.contains("proxy_cache"), "{block}");
    assert!(!block.contains("add_header"), "{block}");
}
