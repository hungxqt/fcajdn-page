//! Shared fixtures (`World`) for the service-level suites (formerly the waiting-list service tests).
#![allow(dead_code, unused_imports)]

use event_platform::{
    app::App,
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    extractors::listing::PageParams,
    models::{
        _entities::users,
        attendee_applications::Model as AttendeeAppModel,
        event_participations::RegistrationStatus,
        events::Model as EventModel,
        outbox_events::{
            attendee_application_reviewed_dedupe_key, waitlist_joined_dedupe_key,
            waitlist_promoted_dedupe_key,
        },
    },
    services::{
        events::{self, EventPatch},
        registrations::{self, AdminQueueFilter, AttendeeFilter, MyRegistrationFilter},
        waitlist::{self, WaitlistFilter},
    },
};
use loco_rs::{app::AppContext, hash, testing::prelude::*};
use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, Statement};
use serial_test::serial;

use crate::support::{create_admin, insert_event, registration_insert_sql, row, TEST_PASSWORD};

pub(crate) const VALID_REASON: &str = "Tôi muốn tham gia sự kiện để học thêm kinh nghiệm thực tế.";

pub(crate) struct World {
    pub(crate) ctx: AppContext,
    pub(crate) admin: users::Model,
    pub(crate) admin_actor: Actor,
    password_hash: String,
}

pub(crate) async fn world() -> World {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = boot.app_context.clone();
    let admin = create_admin(&ctx, "boss@example.test").await;
    let admin_actor = actor_of(&admin);
    World {
        ctx,
        admin,
        admin_actor,
        password_hash: hash::hash_password(TEST_PASSWORD).expect("hash"),
    }
}

pub(crate) fn actor_of(user: &users::Model) -> Actor {
    Actor {
        id: user.id,
        pid: user.pid,
        role: user.role().unwrap(),
        status: user.account_status().unwrap(),
    }
}

pub(crate) async fn exec(ctx: &AppContext, sql: &str) {
    ctx.db
        .execute_unprepared(sql)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

pub(crate) async fn scalar(ctx: &AppContext, sql: &str) -> i64 {
    ctx.db
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await
        .unwrap()
        .unwrap()
        .try_get("", "n")
        .unwrap()
}

pub(crate) fn page() -> PageParams {
    PageParams {
        page: 1,
        page_size: 25,
    }
}

impl World {
    pub(crate) async fn bulk_accounts(&self, tag: &str, n: usize, role: Role) -> Vec<Actor> {
        let role_str = match role {
            Role::Admin => "admin",
            Role::User => "user",
        };
        let rows = self
            .ctx
            .db
            .query_all_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO users (pid, email, password, name, role, status, email_verified_at, api_key, occupation_status, cloud_experience_band, job_title, linkedin_url, facebook_url) \
                 SELECT gen_random_uuid(), $1 || g || '@example.test', $2, 'Bulk ' || $1 || g, $3, \
                        'active', now(), 'bulk-' || gen_random_uuid(), 'working', '1_3', 'Engineer', 'https://www.linkedin.com/in/bulk', 'https://www.facebook.com/bulk' \
                 FROM generate_series(1, $4) AS g RETURNING id, pid",
                [
                    tag.into(),
                    self.password_hash.clone().into(),
                    role_str.into(),
                    i32::try_from(n).unwrap().into(),
                ],
            ))
            .await
            .unwrap();
        let mut actors: Vec<Actor> = rows
            .iter()
            .map(|r| Actor {
                id: r.try_get("", "id").unwrap(),
                pid: r.try_get("", "pid").unwrap(),
                role,
                status: AccountStatus::Active,
            })
            .collect();
        actors.sort_by_key(|a| a.id);
        actors
    }

    pub(crate) async fn users(&self, tag: &str, n: usize) -> Vec<Actor> {
        self.bulk_accounts(tag, n, Role::User).await
    }

    pub(crate) async fn admins(&self, tag: &str, n: usize) -> Vec<Actor> {
        self.bulk_accounts(tag, n, Role::Admin).await
    }

    pub(crate) async fn suspend(&self, actor: &Actor) {
        exec(
            &self.ctx,
            &format!(
                "UPDATE users SET status = 'suspended', status_reason = 'test' WHERE id = {}",
                actor.id
            ),
        )
        .await;
    }

    pub(crate) async fn unsuspend(&self, actor: &Actor) {
        exec(
            &self.ctx,
            &format!(
                "UPDATE users SET status = 'active', status_reason = NULL WHERE id = {}",
                actor.id
            ),
        )
        .await;
    }

    /// Published event with `capacity`, `holders` seeded as `registered` (with applications) and
    /// `registered_count = holders.len()`.
    pub(crate) async fn event(
        &self,
        capacity: i32,
        holders: &[Actor],
        extra: &[(&str, &str)],
    ) -> (String, i64) {
        let capacity_literal = capacity.to_string();
        let count_literal = holders.len().to_string();
        let mut overrides: Vec<(&str, &str)> = vec![
            ("capacity", capacity_literal.as_str()),
            ("registered_count", count_literal.as_str()),
        ];
        overrides.extend_from_slice(extra);
        let pid = insert_event(&self.ctx, self.admin.id, "published", &overrides).await;
        let id = row(&self.ctx, &pid).await.id;
        for holder in holders {
            exec(&self.ctx, &registration_insert_sql(id, holder.id, &[])).await;
            self.ctx
                .db
                .execute_raw(Statement::from_sql_and_values(
                    DbBackend::Postgres,
                    "INSERT INTO attendee_applications \
                       (pid, participation_id, participation_type, reason, submitted_at, reviewed_by, reviewed_at) \
                     SELECT gen_random_uuid(), p.id, 'attendee', $1, p.registered_at, $2, p.registered_at \
                     FROM event_participations p \
                     WHERE p.event_id = $3 AND p.user_id = $4 AND p.participation_type = 'attendee' AND p.status = 'registered' \
                     ON CONFLICT (participation_id) DO NOTHING",
                    [
                        VALID_REASON.into(),
                        self.admin.id.into(),
                        id.into(),
                        holder.id.into(),
                    ],
                ))
                .await
                .unwrap();
        }
        (pid, id)
    }

    pub(crate) async fn join(&self, actor: &Actor, event_pid: &str) -> String {
        let (part, app, _) = waitlist::join(&self.ctx, actor, event_pid, VALID_REASON)
            .await
            .expect("join waiting list");
        assert_eq!(part.status, "waitlisted");
        assert_eq!(app.source_type, "direct");
        part.pid.to_string()
    }

    pub(crate) async fn join_all(&self, actors: &[Actor], event_pid: &str) -> Vec<String> {
        let mut pids = Vec::new();
        for actor in actors {
            pids.push(self.join(actor, event_pid).await);
        }
        pids
    }

    pub(crate) async fn status_of(&self, reg_pid: &str) -> String {
        self.ctx
            .db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT status FROM event_participations WHERE pid = $1::uuid",
                [reg_pid.into()],
            ))
            .await
            .unwrap()
            .expect("participation exists")
            .try_get("", "status")
            .unwrap()
    }

    pub(crate) async fn app_of(&self, reg_pid: &str) -> AttendeeAppModel {
        let part = registrations::admin_get_application(&self.ctx, &self.admin_actor, reg_pid)
            .await
            .unwrap();
        part.application.expect("application")
    }

    pub(crate) async fn outbox_count(&self, event_type: &str, dedupe_key: &str) -> i64 {
        scalar(
            &self.ctx,
            &format!(
                "SELECT count(*) AS n FROM outbox_events \
                 WHERE event_type = '{event_type}' AND dedupe_key = '{dedupe_key}'"
            ),
        )
        .await
    }

    pub(crate) async fn outbox_type_count(&self, event_type: &str) -> i64 {
        scalar(
            &self.ctx,
            &format!("SELECT count(*) AS n FROM outbox_events WHERE event_type = '{event_type}'"),
        )
        .await
    }

    pub(crate) async fn event_row(&self, event_pid: &str) -> EventModel {
        row(&self.ctx, event_pid).await
    }

    pub(crate) async fn assert_invariant(&self) {
        let mismatches = EventModel::registration_counter_mismatches(&self.ctx.db)
            .await
            .unwrap();
        assert!(
            mismatches.is_empty(),
            "19.3.1 counter mismatches: {mismatches:?}"
        );
        let report = AttendeeAppModel::reconcile_invariants(&self.ctx.db)
            .await
            .unwrap();
        assert!(report.is_clean(), "19.3.6 reconciliation dirty: {report:?}");
        assert_eq!(
            scalar(
                &self.ctx,
                "SELECT count(*) AS n FROM events e WHERE e.general_registered_count > e.capacity"
            )
            .await,
            0
        );
        let v110 = EventModel::reconcile_v110_invariants(&self.ctx.db)
            .await
            .unwrap();
        assert!(v110.is_clean(), "19.3.10 reconciliation dirty: {v110:?}");
    }

    pub(crate) async fn set_event(&self, event_id: i64, assignment: &str) {
        exec(
            &self.ctx,
            &format!("UPDATE events SET {assignment} WHERE id = {event_id}"),
        )
        .await;
    }
}

// ---------------------------------------------------------------------------------------------
// API-65
// ---------------------------------------------------------------------------------------------
