//! `GET /theme-init.js`: the pre-render theme script (plan D1).
//!
//! `frontend/index.html` loads it as a classic same-origin script before first paint, so it
//! satisfies `script-src 'self'` without an inline script. The body is
//! `frontend/src/theme/theme-init.js` with its single flag line rewritten from the admin runtime
//! switch `ink_theme_enabled` (`services::feature_switches`, ADR-056 decision 13). The config value
//! `settings.theme.ink_theme_enabled` (env `INK_THEME_ENABLED`) is only the initial value of the
//! admin switch.

use axum::{
    http::{header, StatusCode},
    response::IntoResponse,
};
use loco_rs::prelude::*;

use crate::services::feature_switches::{self, FeatureSwitch};

const TEMPLATE: &str = include_str!("../../frontend/src/theme/theme-init.js");

/// The flag line of the template, rewritten when Ink is turned off.
pub const FLAG_LINE: &str = "var inkTheme = 'enabled'; // @server-flag";
const DISABLED_FLAG_LINE: &str = "var inkTheme = 'disabled'; // @server-flag";

/// The init script for the current flag value.
#[must_use]
pub fn render(enabled: bool) -> String {
    if enabled {
        TEMPLATE.to_owned()
    } else {
        TEMPLATE.replacen(FLAG_LINE, DISABLED_FLAG_LINE, 1)
    }
}

/// `GET /theme-init.js`. `no-cache` makes browsers revalidate, so a switch flip applies on the
/// next full page load, with no restart.
#[debug_handler]
async fn show(State(ctx): State<AppContext>) -> Result<Response> {
    let enabled = feature_switches::is_enabled(&ctx, FeatureSwitch::InkTheme).await;
    let mut response = (StatusCode::OK, render(enabled)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("text/javascript; charset=utf-8"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-cache"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

pub fn routes() -> Routes {
    Routes::new().add("/theme-init.js", get(show))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_has_exactly_one_flag_line() {
        assert_eq!(TEMPLATE.matches(FLAG_LINE).count(), 1);
        assert_eq!(TEMPLATE.matches("'enabled';").count(), 1);
    }

    #[test]
    fn render_rewrites_only_the_flag_line() {
        assert_eq!(render(true), TEMPLATE);
        let disabled = render(false);
        assert!(disabled.contains(DISABLED_FLAG_LINE));
        assert!(disabled.contains("'disabled'"));
        assert!(!disabled.contains(FLAG_LINE));
        assert_eq!(disabled.len(), TEMPLATE.len() + 1);
    }
}
