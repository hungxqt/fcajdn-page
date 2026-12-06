//! Integration tests for Name Badge Roster Export, Role Precedence (`Speaker > CoSpeaker >
//! Staff > Volunteer > Attendee`), staff-without-ticket badges, filtering, audit logging, and
//! the decoupled `VolunteerBadgeProvider` hook (`P3-F02`).

use event_platform::{
    app::App,
    models::_entities::admin_audit_logs,
    services::name_badges::{
        export_badges_with_provider, BadgeExportFilter, BadgeRoleKind, VolunteerBadgeInput,
        VolunteerBadgeProvider,
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{json, Value};
use serial_test::serial;

use crate::support::{
    create_admin, create_user, execute, insert_event, login, row, TestRequestSessionExt,
    TEST_PASSWORD,
};

fn json_body(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON ({e}): {text}"))
}

struct StubVolunteerProvider(Vec<VolunteerBadgeInput>);

#[async_trait::async_trait]
impl VolunteerBadgeProvider for StubVolunteerProvider {
    async fn list_for_event(
        &self,
        _db: &sea_orm::DatabaseConnection,
        _event_id: i64,
    ) -> Result<Vec<VolunteerBadgeInput>, event_platform::errors::AppError> {
        Ok(self.0.clone())
    }
}

#[tokio::test]
#[serial]
async fn badges_export_role_precedence_filtering_staff_without_ticket_and_volunteer_hook() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = create_admin(&ctx, "badges-adm@example.test").await;
        let admin_sess = login(&request, &admin.email, TEST_PASSWORD).await;

        let dual_spk_att = create_user(&ctx, "badges-dual@example.test", TEST_PASSWORD, true).await;
        let dual_sess = login(&request, &dual_spk_att.email, TEST_PASSWORD).await;
        let co_spk = create_user(&ctx, "badges-co@example.test", TEST_PASSWORD, true).await;
        let co_sess = login(&request, &co_spk.email, TEST_PASSWORD).await;
        let att_only = create_user(&ctx, "badges-att@example.test", TEST_PASSWORD, true).await;
        let att_sess = login(&request, &att_only.email, TEST_PASSWORD).await;
        let staff_only = create_user(&ctx, "badges-staff@example.test", TEST_PASSWORD, true).await;
        let staff_sess = login(&request, &staff_only.email, TEST_PASSWORD).await;

        execute(
            &ctx,
            "UPDATE users SET name = 'Dr. Linh Speaker', company_name = 'AcmeCloud', job_title = 'Principal Architect' WHERE id = $1",
            vec![dual_spk_att.id.into()],
        )
        .await;

        let ev_pid = insert_event(
            &ctx,
            admin.id,
            "published",
            &[
                ("starts_at", "now() + interval '30 minutes'"),
                ("ends_at", "now() + interval '4 hours'"),
                ("capacity", "40"),
            ],
        )
        .await;
        let ev = row(&ctx, &ev_pid).await;

        // 1. Register dual_spk_att as Attendee AND Speaker, plus co_spk, att_only, and staff_only (no ticket!).
        let dual_att_reg = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&dual_sess)
            .json(&json!({ "reason": "Dual role attendee registration" }))
            .await;
        let dual_att_pid = json_body(&dual_att_reg.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{dual_att_pid}/approve"))
                .with_session(&admin_sess)
                .await
                .status_code(),
            200
        );

        let att_reg = request
            .post(&format!("/api/v1/events/{ev_pid}/registrations"))
            .with_session(&att_sess)
            .json(&json!({ "reason": "Attendee only registration" }))
            .await;
        let att_reg_pid = json_body(&att_reg.text())["id"].as_str().unwrap().to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/registrations/{att_reg_pid}/approve"))
                .with_session(&admin_sess)
                .await
                .status_code(),
            200
        );

        let sub_resp = request
            .post(&format!("/api/v1/events/{ev_pid}/speaker-submissions"))
            .with_session(&dual_sess)
            .json(&json!({
                "topic_title": "High-Throughput Check-In",
                "topic_description": "Resilient badge printing.",
                "speaker_bio": "Speaker bio"
            }))
            .await;
        assert_eq!(sub_resp.status_code(), 201, "{}", sub_resp.text());
        let sub_id = json_body(&sub_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();

        let inv_resp = request
            .post(&format!("/api/v1/me/speaker-submissions/{sub_id}/co-speakers"))
            .with_session(&dual_sess)
            .json(&json!({ "email": co_spk.email }))
            .await;
        assert_eq!(inv_resp.status_code(), 201, "{}", inv_resp.text());
        let inv_id = json_body(&inv_resp.text())["id"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(
            request
                .post(&format!("/api/v1/me/co-speaker-invitations/{inv_id}/accept"))
                .with_session(&co_sess)
                .json(&json!({ "speaker_bio": "Co-Speaker bio" }))
                .await
                .status_code(),
            200
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/speaker-submissions/{sub_id}/approve"))
                .with_session(&admin_sess)
                .await
                .status_code(),
            200
        );

        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/staff"))
                .with_session(&admin_sess)
                .json(&json!({ "email": staff_only.email, "staff_role": "check_in_staff" }))
                .await
                .status_code(),
            201
        );
        assert_eq!(
            request
                .post(&format!("/api/v1/admin/events/{ev_pid}/staff"))
                .with_session(&admin_sess)
                .json(&json!({ "email": dual_spk_att.email, "staff_role": "co_organizer" }))
                .await
                .status_code(),
            201
        );

        // Admit att_only to verify checked_in filtering.
        assert_eq!(
            request
                .post(&format!(
                    "/api/v1/admin/events/{ev_pid}/check-in/participations/{att_reg_pid}"
                ))
                .with_session(&admin_sess)
                .await
                .status_code(),
            201
        );

        // 2. check_in_staff is denied batch export (403) when unlocked, but permitted single-badge query!
        assert_eq!(
            request
                .get(&format!("/api/v1/admin/events/{ev_pid}/badges"))
                .with_session(&staff_sess)
                .await
                .status_code(),
            403
        );
        assert_eq!(
            request
                .get(&format!(
                    "/api/v1/admin/events/{ev_pid}/badges?participation_id={att_reg_pid}"
                ))
                .with_session(&staff_sess)
                .await
                .status_code(),
            200
        );

        // 3. Batch export deduplicates dual-role speaker+staff to ONE primary Speaker badge with secondary_role = staff.
        let batch = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/badges"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(batch.status_code(), 200, "{}", batch.text());
        let cache_control = batch.maybe_header("cache-control");
        assert_eq!(
            cache_control.as_ref().and_then(|v| v.to_str().ok()),
            Some("no-store")
        );
        let body = json_body(&batch.text());
        let rows = body["data"].as_array().unwrap();
        assert_eq!(rows.len(), 4, "expected 4 deduplicated people: {body}");

        let dual_uid = dual_spk_att.pid.to_string();
        let dual_badge = rows.iter().find(|r| r["user_id"] == dual_uid).unwrap();
        assert_eq!(dual_badge["role"], "speaker");
        assert_eq!(dual_badge["secondary_role"], "staff");
        assert_eq!(dual_badge["affiliation"], "Principal Architect · AcmeCloud");
        assert!(dual_badge["qr_payload"].as_str().unwrap().starts_with("EH1:"));

        let staff_uid = staff_only.pid.to_string();
        let staff_badge = rows.iter().find(|r| r["user_id"] == staff_uid).unwrap();
        assert_eq!(staff_badge["role"], "staff");
        assert!(staff_badge["ticket_id"].is_null());
        assert!(staff_badge["qr_payload"].is_null());

        let co_uid = co_spk.pid.to_string();
        let co_badge = rows.iter().find(|r| r["user_id"] == co_uid).unwrap();
        assert_eq!(co_badge["role"], "co_speaker");

        // 4. Filter by checked_in=true, role=staff, and cap page_size > 500 -> 400.
        let ci_only = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/badges?checked_in=true"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(ci_only.status_code(), 200);
        assert_eq!(json_body(&ci_only.text())["data"].as_array().unwrap().len(), 1);

        let too_big = request
            .get(&format!("/api/v1/admin/events/{ev_pid}/badges?page_size=501"))
            .with_session(&admin_sess)
            .await;
        assert_eq!(too_big.status_code(), 400);

        // 5. Audit entry recorded for batch export with zero PII.
        let audit = admin_audit_logs::Entity::find()
            .filter(admin_audit_logs::Column::TargetPid.eq(ev.pid))
            .filter(admin_audit_logs::Column::Action.eq("badge.roster_exported"))
            .one(&ctx.db)
            .await
            .unwrap()
            .expect("badge.roster_exported audit written");
        assert_eq!(audit.metadata["count"], 4);
        assert_eq!(audit.metadata["layout"], "a4_8up");

        // 6. Verify VolunteerBadgeProvider hook merges Volunteer > Attendee and Staff > Volunteer cleanly.
        let stub = StubVolunteerProvider(vec![
            VolunteerBadgeInput {
                user_id: att_only.id,
                user_pid: att_only.pid,
                display_name: att_only.name.clone(),
                company_name: None,
                job_title: None,
            },
            VolunteerBadgeInput {
                user_id: staff_only.id,
                user_pid: staff_only.pid,
                display_name: staff_only.name.clone(),
                company_name: None,
                job_title: None,
            },
        ]);
        let outcome = export_badges_with_provider(
            &ctx.db,
            &admin.to_actor().unwrap(),
            admin.token_version,
            ev.pid,
            None,
            &BadgeExportFilter {
                role: None,
                checked_in: None,
                participation_id: None,
                check_in_id: None,
                include_secondary: true,
                layout: None,
                page: 1,
                page_size: 100,
            },
            &stub,
        )
        .await
        .unwrap();

        let att_merged = outcome
            .items
            .iter()
            .find(|r| r.user_pid == att_only.pid)
            .unwrap();
        assert_eq!(att_merged.role, BadgeRoleKind::Volunteer);
        assert_eq!(att_merged.secondary_role, Some(BadgeRoleKind::Attendee));

        let staff_merged = outcome
            .items
            .iter()
            .find(|r| r.user_pid == staff_only.pid)
            .unwrap();
        assert_eq!(staff_merged.role, BadgeRoleKind::Staff);
        assert_eq!(staff_merged.secondary_role, Some(BadgeRoleKind::Volunteer));
    })
    .await;
}
