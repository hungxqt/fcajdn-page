//! Admin system settings endpoints (API-62, API-63; design v1.6, 8.20; realtime flags).

use std::collections::BTreeMap;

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
    services::{
        account_sessions,
        email_ownership_policies::{self, PolicyPatch},
        realtime::{
            self,
            config::{self as realtime_config, RealtimeFlagsPatch},
            types::{EventAudience, RealtimeModule},
        },
    },
    views::{
        accounts::AdminMultiAccountSettingsView, admin::AdminEmailOwnershipSettingsView,
        realtime::AdminRealtimeSettingsView,
    },
};

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateMultiAccountSettingsParams {
    pub enabled: bool,
}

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

#[derive(Debug, Deserialize, Validate)]
#[serde(deny_unknown_fields)]
pub struct UpdateRealtimeSettingsParams {
    #[serde(default, deserialize_with = "present")]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub modules: Option<BTreeMap<String, bool>>,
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
    realtime::publish(
        &ctx,
        RealtimeModule::AuditLogs,
        "admin:settings",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(&ctx);
    format::render()
        .header("Cache-Control", "no-store")
        .json(AdminEmailOwnershipSettingsView::from_snapshot(&snapshot))
}

/// `GET /api/v1/admin/settings/realtime`.
#[debug_handler]
async fn get_realtime(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    let snapshot = realtime_config::get_admin_settings(&ctx, &admin.actor, &admin.user).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(AdminRealtimeSettingsView::from_snapshot(&snapshot))
}

/// `PATCH /api/v1/admin/settings/realtime`.
#[debug_handler]
async fn patch_realtime(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(params): ValidJson<UpdateRealtimeSettingsParams>,
) -> Result<Response> {
    let snapshot = realtime_config::update_admin_settings(
        &ctx,
        &admin.actor,
        admin.user.token_version,
        RealtimeFlagsPatch {
            enabled: params.enabled,
            modules: params.modules,
        },
    )
    .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(AdminRealtimeSettingsView::from_snapshot(&snapshot))
}

/// `GET /api/v1/admin/settings/multi-account`.
#[debug_handler]
async fn get_multi_account(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
) -> Result<Response> {
    let snapshot = account_sessions::get_flag_settings(&ctx, &admin.actor, &admin.user).await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(AdminMultiAccountSettingsView::from_snapshot(&snapshot))
}

/// `PATCH /api/v1/admin/settings/multi-account` (ADR-multi-account 4.1).
#[debug_handler]
async fn patch_multi_account(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidJson(params): ValidJson<UpdateMultiAccountSettingsParams>,
) -> Result<Response> {
    let snapshot =
        account_sessions::update_flag(&ctx, &admin.actor, admin.user.token_version, params.enabled)
            .await?;
    format::render()
        .header("Cache-Control", "no-store")
        .json(AdminMultiAccountSettingsView::from_snapshot(&snapshot))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/v1/admin/settings")
        .add("/email-ownership", get(get_email_ownership))
        .add("/email-ownership", patch(patch_email_ownership))
        .add("/realtime", get(get_realtime))
        .add("/realtime", patch(patch_realtime))
        .add("/multi-account", get(get_multi_account))
        .add("/multi-account", patch(patch_multi_account))
}
