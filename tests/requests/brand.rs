//! Public brand & BIMI SVG Tiny P/S asset delivery tests (`GET /brand/aws-bimi.svg`).

use axum::http::header;
use event_platform::app::App;
use loco_rs::testing::prelude::*;
use serial_test::serial;

const EXPECTED_SVG: &str = include_str!("../../frontend/public/brand/aws-bimi.svg");

#[tokio::test]
#[serial]
async fn public_bimi_svg_is_accessible_with_strict_bimi_headers_and_tiny_ps_markup() {
    request::<App, _, _>(|request, _ctx| async move {
        let resp = request.get("/brand/aws-bimi.svg").await;
        assert_eq!(resp.status_code(), 200);

        let content_type = resp
            .maybe_header(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok().map(str::to_owned))
            .unwrap_or_default();
        assert_eq!(content_type, "image/svg+xml");

        let cache_control = resp
            .maybe_header(header::CACHE_CONTROL)
            .and_then(|v| v.to_str().ok().map(str::to_owned))
            .unwrap_or_default();
        assert!(
            cache_control.contains("public") && !cache_control.contains("no-store"),
            "expected public cache-control, got: {cache_control}"
        );

        let nosniff = resp
            .maybe_header(header::X_CONTENT_TYPE_OPTIONS)
            .and_then(|v| v.to_str().ok().map(str::to_owned))
            .unwrap_or_default();
        assert_eq!(nosniff, "nosniff");

        let body = resp.text();
        assert_eq!(body, EXPECTED_SVG);
        assert!(
            body.len() <= 32 * 1024,
            "BIMI SVG must be <= 32 KiB, got {} bytes",
            body.len()
        );
        assert!(body.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
        assert!(body.contains("xmlns=\"http://www.w3.org/2000/svg\""));
        assert!(body.contains("version=\"1.2\""));
        assert!(body.contains("baseProfile=\"tiny-ps\""));
        assert!(body.contains("viewBox=\"0 0 512 512\""));
        assert!(body.contains("width=\"512\""));
        assert!(body.contains("height=\"512\""));
        assert!(body.contains("<title>AWS</title>"));
        assert!(body.contains("fill=\"#FFFFFF\""));
        assert!(body.contains("fill=\"#232F3E\""));
        assert!(body.contains("fill=\"#FF9900\""));

        let svg_open_tag = body
            .split("<svg ")
            .nth(1)
            .and_then(|rest| rest.split('>').next())
            .expect("opening <svg> tag");
        assert!(
            !svg_open_tag.contains(" x=") && !svg_open_tag.contains(" y="),
            "SVG Tiny P/S forbids x/y on root <svg>: {svg_open_tag}"
        );

        let lower = body.to_ascii_lowercase();
        for forbidden in [
            "currentcolor",
            "<script",
            "<image",
            "<animate",
            "http://",
            "https://",
            "onload=",
            "onclick=",
        ] {
            if forbidden == "http://" && body.contains("xmlns=\"http://www.w3.org/2000/svg\"") {
                let without_ns = body.replace("xmlns=\"http://www.w3.org/2000/svg\"", "");
                assert!(
                    !without_ns.to_ascii_lowercase().contains("http://"),
                    "unexpected non-namespace http:// reference"
                );
                continue;
            }
            assert!(
                !lower.contains(forbidden),
                "forbidden BIMI token found: {forbidden}"
            );
        }
    })
    .await;
}
