//! Unified Admin Audit Log endpoint (`API-102`, Finding 11).

use loco_rs::prelude::{debug_handler, format, get, AppContext, Response, Result, Routes, State};
use serde::Deserialize;
use validator::Validate;

use crate::{
    extractors::{
        current_user::RequireAdmin,
        listing::PageParams,
        valid_json::{single_line_opt, ValidQuery},
    },
    services::admin_audit_logs::{self, AuditLogFilter},
    views::{admin::AdminAuditLogView, common::ListResponse, tickets::with_no_store},
};

#[derive(Debug, Deserialize, Validate)]
pub struct AdminAuditLogQuery {
    #[serde(default, deserialize_with = "single_line_opt")]
    pub action: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub target_type: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub actor_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub target_id: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub from: Option<String>,
    #[serde(default, deserialize_with = "single_line_opt")]
    pub to: Option<String>,
    #[serde(flatten)]
    #[validate(nested)]
    pub page: PageParams,
}

/// `GET /api/v1/admin/audit-logs` (`API-102`).
#[debug_handler]
async fn index(
    State(ctx): State<AppContext>,
    RequireAdmin(admin): RequireAdmin,
    ValidQuery(query): ValidQuery<AdminAuditLogQuery>,
) -> Result<Response> {
    let filter = AuditLogFilter::parse(
        query.action.as_deref(),
        query.target_type.as_deref(),
        query.actor_id.as_deref(),
        query.target_id.as_deref(),
        query.from.as_deref(),
        query.to.as_deref(),
    )?;
    let page = admin_audit_logs::list(&ctx, &admin.actor, filter, &query.page).await?;
    format::json(ListResponse::from_page(page, AdminAuditLogView::from_row))
}

pub fn routes() -> Routes {
    Routes::new().prefix("/api/v1/admin").add(
        "/audit-logs",
        get(index).layer(axum::middleware::map_response(with_no_store)),
    )
}
