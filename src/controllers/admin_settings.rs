//! Admin system settings endpoints (API-62, API-63; design v1.6, 8.20).

use loco_rs::prelude::{
    debug_handler, format, get, patch, AppContext, Response, Result, Routes, State,
};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::RequireAdmin,
        valid_json::{present, ValidJson},
    },
    services::email_ownership_policies::{self, PolicyPatch},
    views::admin::AdminEmailOwnershipSettingsView,
};

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateEmailOwnershipSettingsParams {
    #[serde(default, deserialize_with = "present")]
    pub require_email_ownership_for_password_reset: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub require_email_ownership_for_event_emails: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    pub require_mfa_for_admins: Option<bool>,
}

/// `GET /api/v1/admin/settings/email-ownership` (API-62).
#[debug_handler]
async fn get_email_ownership(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    let snapshot =
        email_ownership_policies::get_admin_settings(&ctx, &admin.actor, &admin.user).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(AdminEmailOwnershipSettingsView::from_snapshot(&snapshot))
}

/// `PATCH /api/v1/admin/settings/email-ownership` (API-63).
#[debug_handler]
async fn patch_email_ownership(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(params): ValidJson<UpdateEmailOwnershipSettingsParams>,
) -> Result<Response> {
    let snapshot = email_ownership_policies::update_admin_settings(
        &ctx,
        &admin.actor,
        admin.user.token_version,
        PolicyPatch {
            require_email_ownership_for_password_reset: params
                .require_email_ownership_for_password_reset,
            require_email_ownership_for_event_emails: params
                .require_email_ownership_for_event_emails,
            require_mfa_for_admins: params.require_mfa_for_admins,
        },
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(AdminEmailOwnershipSettingsView::from_snapshot(&snapshot))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/settings")
        .add("/email-ownership", get(get_email_ownership))
        .add("/email-ownership", patch(patch_email_ownership))
}
