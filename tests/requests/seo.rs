//! Integration tests for public SEO endpoints (`/robots.txt`, `/sitemap.xml`,
//! `/events/{event_id}` OpenGraph / Twitter Card / JSON-LD `schema.org/Event` head enrichment),
//! `draft` non-disclosure equivalence, `event_banners` seam, and production
//! `StaticAssets` + `SecureHeaders` CSP coexistence (Finding 17).

use std::{collections::BTreeMap, path::PathBuf};

use axum::{
    http::header::{HeaderName, CACHE_CONTROL, CONTENT_TYPE},
    Router,
};
use axum_test::TestResponse;
use event_platform::{
    app::App,
    models::events::{self, ActiveBannerSeoRow},
    services::seo::SpaShellTemplate,
};
use loco_rs::{
    app::Hooks,
    controller::middleware::{
        secure_headers::SecureHeader,
        static_assets::{FolderConfig, StaticAssets},
    },
    testing::prelude::*,
    TestServer,
};
use sea_orm::{ConnectionTrait, DbBackend, Statement, TransactionTrait};
use serde_json::Value;
use serial_test::serial;
use uuid::Uuid;

use crate::support::{create_admin, insert_event, row, TestRequestSessionExt};

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn header_str(res: &TestResponse, name: HeaderName) -> Option<String> {
    res.maybe_header(name)
        .and_then(|v| v.to_str().ok().map(str::to_string))
}

fn extract_json_ld(html: &str) -> Value {
    let prefix = r#"<script type="application/ld+json">"#;
    let start = html
        .find(prefix)
        .unwrap_or_else(|| panic!("missing JSON-LD script block in HTML:\n{html}"))
        + prefix.len();
    let end = html[start..]
        .find("</script>")
        .unwrap_or_else(|| panic!("unterminated JSON-LD script block in HTML:\n{html}"))
        + start;
    let raw = &html[start..end];
    assert!(!raw.contains('<'), "raw `<` in JSON-LD: {raw}");
    assert!(!raw.contains('>'), "raw `>` in JSON-LD: {raw}");
    assert!(!raw.contains('&'), "raw `&` in JSON-LD: {raw}");
    assert!(!raw.contains('\u{2028}'), "raw U+2028 in JSON-LD");
    assert!(!raw.contains('\u{2029}'), "raw U+2029 in JSON-LD");
    serde_json::from_str(raw).unwrap_or_else(|e| panic!("invalid JSON-LD ({e}): {raw}"))
}

async fn insert_event_banner_row(
    db: &impl ConnectionTrait,
    event_id: i64,
    event_pid: Uuid,
    uploaded_by: i64,
    status: &str,
) -> ActiveBannerSeoRow {
    let pid = Uuid::new_v4();
    let attempt_id = Uuid::new_v4();
    let object_key = format!("events/{event_pid}/banners/{pid}.webp");
    let activated_sql = if status == "active" { "now()" } else { "NULL" };
    let (retired_at_sql, retired_reason_sql, purge_after_sql) = if status == "retired" {
        ("now()", "'replaced'", "now() + interval '1 day'")
    } else {
        ("NULL", "NULL", "NULL")
    };

    let sql = format!(
        "INSERT INTO event_banners \
         (pid, event_id, event_pid, uploaded_by, attempt_id, object_key, status, retired_reason, \
          base_version, content_type, size_bytes, width, height, sha256, upload_expires_at, \
          activated_at, retired_at, purge_after) \
         VALUES \
         ('{pid}'::uuid, {event_id}, '{event_pid}'::uuid, {uploaded_by}, '{attempt_id}'::uuid, \
          '{object_key}', '{status}', {retired_reason_sql}, 0, 'image/webp', 2048, 1200, 630, \
          '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef', \
          now() + interval '1 hour', {activated_sql}, {retired_at_sql}, {purge_after_sql})"
    );

    db.execute_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .expect("insert event_banners row");

    ActiveBannerSeoRow {
        pid,
        width: 1200,
        height: 630,
        content_type: "image/webp".to_string(),
    }
}

fn parse_production_secure_headers() -> (String, BTreeMap<String, String>) {
    let raw =
        std::fs::read_to_string("config/production.yaml").expect("read config/production.yaml");
    let lines: Vec<&str> = raw.lines().collect();
    let sec_idx = lines
        .iter()
        .position(|l| l.trim() == "secure_headers:")
        .expect("secure_headers block in production.yaml");

    let mut preset = None;
    let mut overrides = BTreeMap::new();
    let mut in_overrides = false;

    for line in &lines[sec_idx + 1..] {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent <= 4 {
            break;
        }
        let trimmed = line.trim();
        if indent == 6 {
            in_overrides = false;
            if let Some(val) = trimmed.strip_prefix("preset:") {
                preset = Some(val.trim().trim_matches('"').to_string());
            } else if trimmed == "overrides:" {
                in_overrides = true;
            }
        } else if in_overrides && indent >= 8 {
            if let Some((k, v)) = trimmed.split_once(':') {
                let key = k.trim().to_string();
                let val = v.trim().trim_matches('"').to_string();
                overrides.insert(key, val);
            }
        }
    }

    (preset.expect("preset in secure_headers"), overrides)
}

#[tokio::test]
#[serial]
async fn public_events_render_seo_opengraph_and_json_ld_without_secret_leaks() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "admin-seo@example.com").await;

        let pub_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("title", "'Hội thảo Rust & Security <2026>'"),
                (
                    "description",
                    "'**Nội dung** [tài liệu](https://example.com/doc) rất hay.'",
                ),
                ("location_type", "'in_person'"),
                ("venue_name", "'Hội trường A'"),
                ("venue_address", "'01 Bạch Đằng, Đà Nẵng'"),
                (
                    "online_url",
                    "'https://meet.secret.invalid/top-secret-room-code'",
                ),
                ("cancellation_reason", "'INTERNAL_ONLY_REASON'"),
            ],
        )
        .await;

        let comp_pid = insert_event(
            &ctx,
            admin.id,
            "completed",
            &[
                ("title", "'Online Recap'"),
                ("description", "'Buổi tổng kết trực tuyến.'"),
                ("location_type", "'online'"),
                ("venue_name", "NULL"),
                ("online_url", "'https://zoom.secret.invalid/j/99999'"),
            ],
        )
        .await;

        let canc_pid = insert_event(
            &ctx,
            admin.id,
            "cancelled",
            &[
                ("title", "'Hybrid Cancelled'"),
                ("description", "'Sự kiện kết hợp tạm hoãn.'"),
                ("location_type", "'hybrid'"),
                ("venue_name", "'Phòng 302'"),
                ("venue_address", "'22 Lê Lợi'"),
                ("online_url", "'https://teams.secret.invalid/secret-link'"),
                ("cancellation_reason", "'PRIVATE_CANCELLATION_REASON'"),
            ],
        )
        .await;

        // 1. Published in-person event
        let res = request.get(&format!("/events/{pub_pid}")).await;
        assert_eq!(res.status_code(), 200);
        assert_eq!(
            header_str(&res, CONTENT_TYPE).as_deref(),
            Some("text/html; charset=utf-8")
        );
        assert_eq!(header_str(&res, CACHE_CONTROL).as_deref(), Some("no-cache"));
        let html = res.text();
        assert_eq!(html.matches("<title>").count(), 1);
        assert_eq!(html.matches("og:title").count(), 1);
        assert_eq!(html.matches(r#"rel="canonical""#).count(), 1);
        assert!(html
            .contains("<title>Hội thảo Rust &amp; Security &lt;2026&gt; — FCAJ Da Nang</title>"));
        assert!(html.contains(r#"<meta property="og:type" content="website" />"#));
        assert!(html.contains(r#"<meta name="twitter:card" content="summary" />"#));
        assert!(!html.contains("og:image"));
        assert!(!html.contains("meet.secret.invalid"));
        assert!(!html.contains("top-secret-room-code"));
        assert!(!html.contains("INTERNAL_ONLY_REASON"));
        assert!(!html.contains("admin-seo@example.com"));

        let ld = extract_json_ld(&html);
        assert_eq!(ld["@context"], "https://schema.org");
        assert_eq!(ld["@type"], "Event");
        assert_eq!(ld["name"], "Hội thảo Rust & Security <2026>");
        assert_eq!(ld["eventStatus"], "https://schema.org/EventScheduled");
        assert_eq!(
            ld["eventAttendanceMode"],
            "https://schema.org/OfflineEventAttendanceMode"
        );
        assert_eq!(ld["location"]["@type"], "Place");
        assert_eq!(ld["location"]["name"], "Hội trường A");
        assert_eq!(ld["location"]["address"], "01 Bạch Đằng, Đà Nẵng");

        // HEAD /events/{pid} must also return 200 OK cleanly
        let head_res = request
            .method(axum::http::Method::HEAD, &format!("/events/{pub_pid}"))
            .await;
        assert_eq!(head_res.status_code(), 200);

        // 2. Completed online event -> VirtualLocation uses canonical URL, never online_url
        let comp_res = request.get(&format!("/events/{comp_pid}")).await;
        assert_eq!(comp_res.status_code(), 200);
        let comp_html = comp_res.text();
        assert!(!comp_html.contains("zoom.secret.invalid"));
        let comp_ld = extract_json_ld(&comp_html);
        assert_eq!(comp_ld["eventStatus"], "https://schema.org/EventScheduled");
        assert_eq!(
            comp_ld["eventAttendanceMode"],
            "https://schema.org/OnlineEventAttendanceMode"
        );
        assert_eq!(comp_ld["location"]["@type"], "VirtualLocation");
        assert!(comp_ld["location"]["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/events/{comp_pid}")));

        // 3. Cancelled hybrid event -> `[Canceled] ` prefix + EventCancelled + Mixed locations
        let canc_res = request.get(&format!("/events/{canc_pid}")).await;
        assert_eq!(canc_res.status_code(), 200);
        let canc_html = canc_res.text();
        assert!(canc_html.contains("<title>[Canceled] Hybrid Cancelled — FCAJ Da Nang</title>"));
        assert!(canc_html.contains(r#"content="[Canceled] "#));
        assert!(!canc_html.contains("teams.secret.invalid"));
        assert!(!canc_html.contains("PRIVATE_CANCELLATION_REASON"));
        let canc_ld = extract_json_ld(&canc_html);
        assert_eq!(canc_ld["eventStatus"], "https://schema.org/EventCancelled");
        assert_eq!(
            canc_ld["eventAttendanceMode"],
            "https://schema.org/MixedEventAttendanceMode"
        );
        let locs = canc_ld["location"]
            .as_array()
            .expect("mixed array location");
        assert_eq!(locs.len(), 2);
        assert_eq!(locs[0]["@type"], "Place");
        assert_eq!(locs[1]["@type"], "VirtualLocation");
        assert!(locs[1]["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/events/{canc_pid}")));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn draft_unknown_and_invalid_uuids_return_byte_for_byte_identical_default_shell() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "admin-draft-seo@example.com").await;
        let draft_pid = insert_event(
            &ctx,
            admin.id,
            "draft",
            &[
                ("title", "'SECRET DRAFT TITLE'"),
                ("description", "'SECRET DRAFT BODY'"),
                ("venue_name", "'SECRET DRAFT VENUE'"),
                ("online_url", "'https://secret-draft.invalid/room'"),
            ],
        )
        .await;

        let expected_default = SpaShellTemplate::get_or_load(&ctx)
            .expect("template")
            .default_html()
            .to_string();

        let draft_res = request.get(&format!("/events/{draft_pid}")).await;
        let unknown_res = request
            .get("/events/00000000-0000-4000-8000-000000000099")
            .await;
        let invalid_res = request.get("/events/not-a-valid-uuid").await;

        for (label, res) in [
            ("draft", &draft_res),
            ("unknown", &unknown_res),
            ("invalid", &invalid_res),
        ] {
            assert_eq!(res.status_code(), 200, "{label}");
            assert_eq!(
                header_str(res, CONTENT_TYPE).as_deref(),
                Some("text/html; charset=utf-8"),
                "{label}"
            );
            assert_eq!(
                header_str(res, CACHE_CONTROL).as_deref(),
                Some("no-cache"),
                "{label}"
            );
        }

        let draft_body = draft_res.text();
        let unknown_body = unknown_res.text();
        let invalid_body = invalid_res.text();

        assert_eq!(draft_body, expected_default);
        assert_eq!(draft_body, unknown_body);
        assert_eq!(draft_body, invalid_body);
        assert!(!draft_body.contains("SECRET DRAFT"));
        assert!(!draft_body.contains("secret-draft.invalid"));
        assert!(!draft_body.contains("application/ld+json"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn event_banners_seam_includes_active_banner_ignores_draft_retired_and_handles_missing_table_via_to_regclass(
) {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "admin-banner-seo@example.com").await;
        let pub_pid_str = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("title", "'Sự kiện có banner'")],
        )
        .await;
        let ev = row(&ctx, &pub_pid_str).await;

        // 1. Without any banner -> twitter:card = summary, no og:image
        let before = request.get(&format!("/events/{pub_pid_str}")).await;
        assert_eq!(before.status_code(), 200);
        let before_html = before.text();
        assert!(before_html.contains(r#"<meta name="twitter:card" content="summary" />"#));
        assert!(!before_html.contains("og:image"));
        assert!(extract_json_ld(&before_html).get("image").is_none());

        // 2. Pending and retired banners must NEVER appear in SEO tags
        let _pending_b =
            insert_event_banner_row(&ctx.db, ev.id, ev.pid, admin.id, "pending").await;
        let _retired_b =
            insert_event_banner_row(&ctx.db, ev.id, ev.pid, admin.id, "retired").await;
        let still_no_img = request.get(&format!("/events/{pub_pid_str}")).await.text();
        assert!(still_no_img.contains(r#"<meta name="twitter:card" content="summary" />"#));
        assert!(!still_no_img.contains("og:image"));

        // 3. Active banner -> og:image, width/height, summary_large_image, JSON-LD image[]
        let active_b =
            insert_event_banner_row(&ctx.db, ev.id, ev.pid, admin.id, "active").await;
        let with_banner = request.get(&format!("/events/{pub_pid_str}")).await;
        assert_eq!(with_banner.status_code(), 200);
        let with_html = with_banner.text();
        let expected_banner_suffix = format!("/api/v1/events/{}/banner/{}", ev.pid, active_b.pid);
        assert!(with_html.contains(&expected_banner_suffix));
        assert!(with_html.contains(r#"<meta property="og:image:width" content="1200" />"#));
        assert!(with_html.contains(r#"<meta property="og:image:height" content="630" />"#));
        assert!(with_html.contains(r#"<meta name="twitter:card" content="summary_large_image" />"#));
        assert!(with_html.contains(r#"<meta name="twitter:image""#));
        let ld = extract_json_ld(&with_html);
        assert!(ld["image"][0]
            .as_str()
            .unwrap()
            .ends_with(&expected_banner_suffix));

        // 4. Missing event_banners table seam (to_regclass('public.event_banners') IS NULL)
        let txn = ctx.db.begin().await.expect("begin txn");
        txn.execute_unprepared("ALTER TABLE public.event_banners RENAME TO event_banners_hidden_seo_test")
            .await
            .expect("rename table inside rolled-back txn");
        let missing = events::Model::find_active_banner_for_seo(&txn, ev.id)
            .await
            .expect("to_regclass guard must return Ok(None) when table is absent");
        assert!(missing.is_none());
        txn.rollback().await.expect("rollback rename");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn robots_txt_and_sitemap_xml_enforce_directives_xml_escaping_and_draft_exclusion() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "admin-sitemap@example.com").await;
        let pub_pid = insert_event(&ctx, admin.id, "published", &[]).await;
        let comp_pid = insert_event(&ctx, admin.id, "completed", &[]).await;
        let canc_pid = insert_event(&ctx, admin.id, "cancelled", &[]).await;
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[]).await;

        // 1. GET /robots.txt
        let robots = request.get("/robots.txt").await;
        assert_eq!(robots.status_code(), 200);
        assert_eq!(
            header_str(&robots, CONTENT_TYPE).as_deref(),
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(
            header_str(&robots, CACHE_CONTROL).as_deref(),
            Some("public, max-age=3600")
        );
        let robots_body = robots.text();
        let allow_pos = robots_body
            .find("Allow: /api/v1/events/*/banner/")
            .expect("banner allow directive");
        let allow_avatar_pos = robots_body
            .find("Allow: /api/v1/speakers/*/avatar/")
            .expect("speaker avatar allow directive");
        let disallow_pos = robots_body
            .find("Disallow: /api/")
            .expect("api disallow directive");
        assert!(allow_pos < disallow_pos);
        assert!(allow_avatar_pos < disallow_pos);
        assert!(robots_body.contains("Disallow: /admin/\n"));
        assert!(robots_body.contains("Disallow: /me/\n"));
        assert!(robots_body.contains("Sitemap: "));

        // 2. GET /sitemap.xml
        let sitemap = request.get("/sitemap.xml").await;
        assert_eq!(sitemap.status_code(), 200);
        assert_eq!(
            header_str(&sitemap, CONTENT_TYPE).as_deref(),
            Some("application/xml; charset=utf-8")
        );
        assert_eq!(
            header_str(&sitemap, CACHE_CONTROL).as_deref(),
            Some("public, max-age=300")
        );
        let xml = sitemap.text();
        assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-8"?>"#));
        assert!(xml.contains("</loc>") && xml.contains("/</loc>"));
        assert!(xml.contains("/events</loc>"));
        assert!(xml.contains("/privacy</loc>"));
        assert!(xml.contains("/terms</loc>"));
        assert!(xml.contains(&format!("/events/{pub_pid}</loc>")));
        assert!(xml.contains(&format!("/events/{comp_pid}</loc>")));
        assert!(xml.contains(&format!("/events/{canc_pid}</loc>")));
        assert!(!xml.contains(&draft_pid));

        // 3. Cap check on Model::list_public_for_sitemap
        let capped = events::Model::list_public_for_sitemap(&ctx.db, 2)
            .await
            .expect("sitemap query with cap");
        assert_eq!(capped.len(), 2);

        // 4. Disallowed HTTP methods on SEO GET routes must return 405 Method Not Allowed
        let post_event = request
            .post(&format!("/events/{pub_pid}"))
            .with_csrf_origin()
            .await;
        assert_eq!(post_event.status_code(), 405);
        let post_robots = request.post("/robots.txt").with_csrf_origin().await;
        assert_eq!(post_robots.status_code(), 405);
        let post_sitemap = request.post("/sitemap.xml").with_csrf_origin().await;
        assert_eq!(post_sitemap.status_code(), 405);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn static_assets_and_production_secure_headers_coexistence() {
    request::<App, _, _>(|_, ctx| async move {
        let admin = create_admin(&ctx, "admin-static-seo@example.com").await;
        let pub_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[("title", "'Coexistence Event'")],
        )
        .await;
        let draft_pid = insert_event(&ctx, admin.id, "draft", &[("title", "'Hidden Draft'")]).await;

        // Prepare temp Vite `dist/` directory matching production StaticAssets
        let root_tmp = std::env::temp_dir().join(format!("fcaj-seo-dist-{}", Uuid::new_v4()));
        let _guard = TempDirGuard(root_tmp.clone());
        let assets_dir = root_tmp.join("assets");
        std::fs::create_dir_all(&assets_dir).expect("create temp dist/assets");

        let dist_index_html = r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <!-- fcaj-seo:start -->
    <title>FCAJ Da Nang</title>
    <meta name="description" content="Default desc" />
    <meta property="og:title" content="Default OG" />
    <!-- fcaj-seo:end -->
    <meta name="static-marker" content="STATIC_FALLBACK_SENTINEL" />
    <script type="module" crossorigin src="/assets/app.js"></script>
  </head>
  <body><div id="root"></div></body>
</html>"#;
        let dist_index_path = root_tmp.join("index.html");
        std::fs::write(&dist_index_path, dist_index_html).expect("write dist/index.html");
        std::fs::write(assets_dir.join("app.js"), "console.log('fcaj-asset-ok');")
            .expect("write dist/assets/app.js");

        let (preset, overrides) = parse_production_secure_headers();
        let prod_csp = overrides
            .get("Content-Security-Policy")
            .expect("Content-Security-Policy in config/production.yaml")
            .clone();
        assert!(prod_csp.contains("script-src 'self'"));
        assert!(!prod_csp.contains("'unsafe-inline'"));
        assert!(!prod_csp.contains("nonce-"));

        let mut test_ctx = ctx.clone();
        let mut cfg = test_ctx.config.clone();
        cfg.server.middlewares.static_assets = Some(StaticAssets {
            enable: true,
            must_exist: true,
            folder: FolderConfig {
                uri: "/".to_string(),
                path: root_tmp.clone(),
            },
            fallback: dist_index_path.clone(),
            precompressed: false,
            cache_control: None,
        });
        cfg.server.middlewares.secure_headers = Some(SecureHeader {
            enable: true,
            preset,
            overrides: Some(overrides),
        });
        test_ctx.config = cfg;

        let spa_shell =
            SpaShellTemplate::load_for_boot(&test_ctx).expect("strict boot load from temp dist");
        test_ctx.shared_store.insert(std::sync::Arc::new(spa_shell));

        let app_routes = App::routes(&test_ctx);
        let router = app_routes
            .to_router::<App>(test_ctx.clone(), Router::new())
            .expect("build router with StaticAssets + SecureHeaders");
        let router = App::after_routes(router, &test_ctx)
            .await
            .expect("after_routes");
        let server = TestServer::new(router).expect("test server");

        // 1. SPA routes NOT matching `/events/{event_id}` must hit StaticAssets fallback
        for spa_route in [
            "/",
            "/events",
            &format!("/events/{pub_pid}/apply"),
            &format!("/admin/events/{pub_pid}"),
        ] {
            let res = server.get(spa_route).await;
            assert_eq!(res.status_code(), 200, "route {spa_route}");
            assert!(
                res.text().contains("STATIC_FALLBACK_SENTINEL"),
                "expected SPA fallback for {spa_route}"
            );
            assert_eq!(
                header_str(&res, HeaderName::from_static("content-security-policy")).as_deref(),
                Some(prod_csp.as_str()),
                "expected exact production CSP on {spa_route}"
            );
        }

        // 2. Real static bundle under `/assets/` serves directly from ServeDir
        let js_res = server.get("/assets/app.js").await;
        assert_eq!(js_res.status_code(), 200);
        assert_eq!(js_res.text(), "console.log('fcaj-asset-ok');");

        // 3. Unknown `/api/*` route returns JSON 404 (api_fallback_routes precedes ServeDir)
        let api_404 = server.get("/api/v1/does-not-exist").await;
        assert_eq!(api_404.status_code(), 404);
        let err_json: Value = serde_json::from_str(&api_404.text()).expect("JSON 404 body");
        assert_eq!(err_json["error"], "not_found");

        // 4. `GET /events/{pub_pid}` serves enriched HTML from temp dist/index.html + exact prod CSP
        let ev_res = server.get(&format!("/events/{pub_pid}")).await;
        assert_eq!(ev_res.status_code(), 200);
        assert_eq!(
            header_str(&ev_res, HeaderName::from_static("content-security-policy")).as_deref(),
            Some(prod_csp.as_str())
        );
        let ev_html = ev_res.text();
        assert!(ev_html.contains("STATIC_FALLBACK_SENTINEL"));
        assert!(
            ev_html.contains(r#"<script type="module" crossorigin src="/assets/app.js"></script>"#)
        );
        assert!(ev_html.contains("<title>Coexistence Event — FCAJ Da Nang</title>"));
        assert!(ev_html.contains(r#"<script type="application/ld+json">"#));

        // 5. `GET /events/{draft_pid}` returns exact unmodified dist/index.html
        let draft_res = server.get(&format!("/events/{draft_pid}")).await;
        assert_eq!(draft_res.status_code(), 200);
        assert_eq!(draft_res.text(), dist_index_html);
    })
    .await;
}
