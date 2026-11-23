//! Public brand and BIMI identity assets served without authentication.

use axum::{
    http::{header, StatusCode},
    response::IntoResponse,
};
use loco_rs::prelude::{debug_handler, get, Response, Result, Routes};

const AWS_BIMI_SVG: &str = include_str!("../../frontend/public/brand/aws-bimi.svg");

/// `GET /brand/aws-bimi.svg`: publicly serves the BIMI SVG Tiny P/S logo (`image/svg+xml`).
#[debug_handler]
async fn aws_bimi_svg() -> Result<Response> {
    let mut response = (StatusCode::OK, AWS_BIMI_SVG).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("image/svg+xml"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("public, max-age=86400"),
    );
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new().add("/brand/aws-bimi.svg", get(aws_bimi_svg))
}
