//! Runtime feature switches on `/admin/settings` (Addendum 2026-12-20 (1); design 3.7, 4.15;
//! plan R3-8).
//!
//! Two `system_feature_flags` rows, `community_leaderboard_enabled` and `ink_theme_enabled`, are
//! served from one process-wide [`FeatureSwitches`] snapshot in `ctx.shared_store`. This module
//! is the only reader and writer of those two rows.
//!
//! - **Missing rows.** [`read_rows`] maps a key without a row to its initial config value
//!   (`COMMUNITY_LEADERBOARD_ENABLED`, `INK_THEME_ENABLED`), so a test truncate never turns a
//!   switch off. The boot load inserts missing rows from those values; after that the row is the
//!   only source of truth and a differing env value only logs one warning per server start.
//! - **Snapshot replacement rule.** The snapshot is replaced only while holding the `refresh`
//!   mutex and only with rows read while holding it, so it never goes back to an older state.
//!   A snapshot older than `refresh_after` (30 s) is refreshed on read by one caller
//!   (`try_lock`); the others keep the current one.

use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, RwLock,
    },
    time::{Duration, Instant},
};

use chrono::{DateTime, FixedOffset};
use loco_rs::app::AppContext;
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, DbErr, EntityTrait, QuerySelect, Statement,
    Value,
};
use uuid::Uuid;

use crate::{
    errors::AppError,
    models::{
        _entities::{admin_audit_logs, users},
        admin_audit_logs::{AuditAction, AuditPayload},
    },
    services::{
        begin_locking_tx,
        contributions::access::{self, Capability},
        realtime::{
            self,
            types::{EventAudience, RealtimeModule},
        },
        step_up::{self, StepUpAction},
    },
    settings::AppSettings,
    views::{
        common::rfc3339,
        contributions::{
            AdminContributionUserRefView, AdminFeatureSwitchAuditView,
            AdminFeatureSwitchRolloutView, AdminFeatureSwitchView, AdminFeatureSwitchesView,
        },
    },
};

/// Audit target pid of `policy.feature_switch_updated` (develop uses 1 and 2, the multi-account
/// branch 3; design 3.7).
pub const FEATURE_SWITCHES_TARGET_PID: Uuid = Uuid::from_u128(4);
/// Age after which a read refreshes the snapshot from the database.
pub const REFRESH_AFTER: Duration = Duration::from_secs(30);
const RECENT_AUDITS_LIMIT: i64 = 10;
/// Drift counters of a consistency report (`stats.drift`, written by `contributions_reconcile`).
pub const DRIFT_KEYS: [&str; 6] = [
    "queue_backlog",
    "missing_award",
    "stale_award",
    "orphaned_award",
    "points_mismatch",
    "invariant_violations",
];

/// One runtime switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FeatureSwitch {
    CommunityLeaderboard,
    InkTheme,
}

impl FeatureSwitch {
    pub const ALL: [Self; 2] = [Self::CommunityLeaderboard, Self::InkTheme];

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::CommunityLeaderboard => "community_leaderboard_enabled",
            Self::InkTheme => "ink_theme_enabled",
        }
    }

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CommunityLeaderboard => "Community leaderboard",
            Self::InkTheme => "Ink theme",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::CommunityLeaderboard => {
                "Public leaderboard and contribution pages. The ledger and admin tools work while it is off."
            }
            Self::InkTheme => {
                "Lets visitors switch between Light and Ink. Off serves Light to everyone and keeps their saved choice."
            }
        }
    }

    /// The env variable that sets the initial value.
    #[must_use]
    pub const fn env_var(self) -> &'static str {
        match self {
            Self::CommunityLeaderboard => "COMMUNITY_LEADERBOARD_ENABLED",
            Self::InkTheme => "INK_THEME_ENABLED",
        }
    }

    /// The value of a missing row: the config value (env at boot, see `config/*.yaml`).
    #[must_use]
    pub fn initial_value(self, settings: &AppSettings) -> bool {
        match self {
            Self::CommunityLeaderboard => settings.contributions.leaderboard_public_enabled,
            Self::InkTheme => settings.theme.ink_theme_enabled,
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == raw)
    }

    const fn requires_capability(self) -> bool {
        matches!(self, Self::CommunityLeaderboard)
    }
}

/// The initial values of both switches, captured from the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitialValues {
    pub community_leaderboard: bool,
    pub ink_theme: bool,
}

impl InitialValues {
    #[must_use]
    pub fn from_settings(settings: &AppSettings) -> Self {
        Self {
            community_leaderboard: FeatureSwitch::CommunityLeaderboard.initial_value(settings),
            ink_theme: FeatureSwitch::InkTheme.initial_value(settings),
        }
    }

    const fn get(self, switch: FeatureSwitch) -> bool {
        match switch {
            FeatureSwitch::CommunityLeaderboard => self.community_leaderboard,
            FeatureSwitch::InkTheme => self.ink_theme,
        }
    }
}

/// Who changed a switch last, and when. Both are null until an admin flips it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SwitchMeta {
    pub updated_at: Option<DateTime<FixedOffset>>,
    pub updated_by_pid: Option<Uuid>,
    pub updated_by_name: Option<String>,
}

/// One consistent reading of both switches.
#[derive(Debug, Clone)]
pub struct FeatureSwitchesSnapshot {
    pub community_leaderboard: bool,
    pub ink_theme: bool,
    pub meta: BTreeMap<&'static str, SwitchMeta>,
    pub loaded_at: Instant,
}

impl FeatureSwitchesSnapshot {
    /// Both switches at their initial values (no rows, or no table).
    #[must_use]
    pub fn initial(initial: InitialValues) -> Self {
        Self {
            community_leaderboard: initial.community_leaderboard,
            ink_theme: initial.ink_theme,
            meta: FeatureSwitch::ALL
                .into_iter()
                .map(|s| (s.key(), SwitchMeta::default()))
                .collect(),
            loaded_at: Instant::now(),
        }
    }

    #[must_use]
    pub const fn value(&self, switch: FeatureSwitch) -> bool {
        match switch {
            FeatureSwitch::CommunityLeaderboard => self.community_leaderboard,
            FeatureSwitch::InkTheme => self.ink_theme,
        }
    }

    fn set(&mut self, switch: FeatureSwitch, enabled: bool) {
        match switch {
            FeatureSwitch::CommunityLeaderboard => self.community_leaderboard = enabled,
            FeatureSwitch::InkTheme => self.ink_theme = enabled,
        }
    }

    #[must_use]
    pub fn meta(&self, switch: FeatureSwitch) -> SwitchMeta {
        self.meta.get(switch.key()).cloned().unwrap_or_default()
    }
}

/// Read both rows; a key without a row reads as its initial value. The only reader of the rows.
///
/// # Errors
/// Database errors.
pub async fn read_rows<C: ConnectionTrait>(
    conn: &C,
    settings: &AppSettings,
) -> Result<FeatureSwitchesSnapshot, DbErr> {
    read_rows_with(conn, InitialValues::from_settings(settings)).await
}

async fn read_rows_with<C: ConnectionTrait>(
    conn: &C,
    initial: InitialValues,
) -> Result<FeatureSwitchesSnapshot, DbErr> {
    let keys: Vec<String> = FeatureSwitch::ALL
        .iter()
        .map(|s| s.key().to_string())
        .collect();
    let rows = conn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT f.key, f.enabled, f.updated_at, f.updated_by, u.pid AS updated_by_pid,
                    u.name AS updated_by_name
               FROM system_feature_flags f
               LEFT JOIN users u ON u.id = f.updated_by
              WHERE f.key = ANY($1::text[])",
            [Value::from(keys)],
        ))
        .await?;
    let mut snapshot = FeatureSwitchesSnapshot::initial(initial);
    for row in rows {
        let key: String = row.try_get("", "key")?;
        let Some(switch) = FeatureSwitch::parse(&key) else {
            continue;
        };
        snapshot.set(switch, row.try_get("", "enabled")?);
        let updated_by: Option<i64> = row.try_get("", "updated_by")?;
        // A row inserted at boot has no actor: it has never been changed by an admin.
        let meta = if updated_by.is_some() {
            SwitchMeta {
                updated_at: Some(row.try_get("", "updated_at")?),
                updated_by_pid: row.try_get("", "updated_by_pid")?,
                updated_by_name: row.try_get("", "updated_by_name")?,
            }
        } else {
            SwitchMeta::default()
        };
        snapshot.meta.insert(switch.key(), meta);
    }
    snapshot.loaded_at = Instant::now();
    Ok(snapshot)
}

/// The process-wide switch snapshot (`ctx.shared_store`).
pub struct FeatureSwitches {
    current: RwLock<Arc<FeatureSwitchesSnapshot>>,
    refresh: tokio::sync::Mutex<()>,
    refresh_after: Duration,
    initial: InitialValues,
    fail_next_post_commit_read: AtomicBool,
}

impl FeatureSwitches {
    #[must_use]
    pub fn new(
        snapshot: FeatureSwitchesSnapshot,
        initial: InitialValues,
        refresh_after: Duration,
    ) -> Self {
        Self {
            current: RwLock::new(Arc::new(snapshot)),
            refresh: tokio::sync::Mutex::new(()),
            refresh_after,
            initial,
            fail_next_post_commit_read: AtomicBool::new(false),
        }
    }

    /// Boot load (`App::after_context`, every process, silent): insert the missing rows from
    /// the initial values (`ON CONFLICT DO NOTHING`, safe for concurrent boots), then read both.
    /// Without the table (historical migration tests) the config values are used.
    ///
    /// # Errors
    /// Any other database error fails the boot.
    pub async fn load_at_boot(
        db: &DatabaseConnection,
        settings: &AppSettings,
    ) -> Result<Self, AppError> {
        Self::load(db, settings, REFRESH_AFTER).await
    }

    /// [`Self::load_at_boot`] with an explicit `refresh_after` (tests build a second instance
    /// with a short one).
    ///
    /// # Errors
    /// Database errors other than an absent table.
    pub async fn load(
        db: &DatabaseConnection,
        settings: &AppSettings,
        refresh_after: Duration,
    ) -> Result<Self, AppError> {
        let initial = InitialValues::from_settings(settings);
        let table_exists = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT to_regclass('system_feature_flags') IS NOT NULL AS exists",
            ))
            .await?
            .is_some_and(|row| row.try_get::<bool>("", "exists").unwrap_or(false));
        if !table_exists {
            tracing::warn!(
                "system_feature_flags table absent during boot (historical migration); feature switches use their config values"
            );
            return Ok(Self::new(
                FeatureSwitchesSnapshot::initial(initial),
                initial,
                refresh_after,
            ));
        }
        insert_missing(db, initial, &FeatureSwitch::ALL).await?;
        let snapshot = read_rows_with(db, initial).await?;
        Ok(Self::new(snapshot, initial, refresh_after))
    }

    /// The current snapshot, without any refresh.
    ///
    /// # Panics
    /// Never in practice: the lock is only held to swap an `Arc`.
    #[must_use]
    pub fn snapshot(&self) -> Arc<FeatureSwitchesSnapshot> {
        Arc::clone(&self.current.read().expect("feature switch snapshot lock"))
    }

    #[must_use]
    pub const fn initial_values(&self) -> InitialValues {
        self.initial
    }

    fn replace(&self, snapshot: FeatureSwitchesSnapshot) -> Arc<FeatureSwitchesSnapshot> {
        let next = Arc::new(snapshot);
        *self.current.write().expect("feature switch snapshot lock") = Arc::clone(&next);
        next
    }

    /// The switch value; a stale snapshot is first refreshed by whichever caller gets the
    /// `refresh` mutex. A failed refresh keeps the old snapshot (the next stale read retries).
    pub async fn is_enabled_in(&self, db: &DatabaseConnection, switch: FeatureSwitch) -> bool {
        let snapshot = self.snapshot();
        if snapshot.loaded_at.elapsed() < self.refresh_after {
            return snapshot.value(switch);
        }
        let Ok(_guard) = self.refresh.try_lock() else {
            return snapshot.value(switch);
        };
        let current = self.snapshot();
        if current.loaded_at.elapsed() < self.refresh_after {
            return current.value(switch);
        }
        match read_rows_with(db, self.initial).await {
            Ok(fresh) => self.replace(fresh).value(switch),
            Err(err) => {
                tracing::warn!(error = %err, "feature switch refresh failed; keeping the previous snapshot");
                current.value(switch)
            }
        }
    }

    /// Refresh under the mutex, waiting for it (the PATCH's step 10).
    ///
    /// # Errors
    /// The database error of the read; the snapshot is then unchanged.
    pub async fn refresh_now(
        &self,
        db: &DatabaseConnection,
    ) -> Result<Arc<FeatureSwitchesSnapshot>, DbErr> {
        let _guard = self.refresh.lock().await;
        self.refresh_locked(db).await
    }

    async fn refresh_locked(
        &self,
        db: &DatabaseConnection,
    ) -> Result<Arc<FeatureSwitchesSnapshot>, DbErr> {
        if self
            .fail_next_post_commit_read
            .swap(false, Ordering::AcqRel)
        {
            return Err(DbErr::Custom(
                "injected feature switch read failure".to_string(),
            ));
        }
        let fresh = read_rows_with(db, self.initial).await?;
        Ok(self.replace(fresh))
    }

    /// R3-8: keep the values and set `loaded_at` back so the next read refreshes.
    fn mark_stale_locked(&self) {
        let mut stale = (*self.snapshot()).clone();
        stale.loaded_at = Instant::now()
            .checked_sub(self.refresh_after + Duration::from_secs(1))
            .unwrap_or(stale.loaded_at);
        self.replace(stale);
    }

    /// Test hook: the next post-commit refresh of a PATCH fails as if the database read failed
    /// (R3-8 fallback test).
    #[doc(hidden)]
    pub fn inject_post_commit_read_failure(&self) {
        self.fail_next_post_commit_read
            .store(true, Ordering::Release);
    }
}

async fn insert_missing<C: ConnectionTrait>(
    conn: &C,
    initial: InitialValues,
    switches: &[FeatureSwitch],
) -> Result<(), DbErr> {
    for switch in switches {
        conn.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "INSERT INTO system_feature_flags (key, enabled, description) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO NOTHING",
            [
                switch.key().into(),
                initial.get(*switch).into(),
                switch.description().into(),
            ],
        ))
        .await?;
    }
    Ok(())
}

fn shared(ctx: &AppContext) -> Option<Arc<FeatureSwitches>> {
    ctx.shared_store.get::<Arc<FeatureSwitches>>()
}

/// Whether `switch` is on. Contexts without the snapshot (some unit-test contexts) read the
/// config value.
pub async fn is_enabled(ctx: &AppContext, switch: FeatureSwitch) -> bool {
    match shared(ctx) {
        Some(switches) => switches.is_enabled_in(&ctx.db, switch).await,
        None => AppSettings::get(ctx).map_or_else(
            |_| matches!(switch, FeatureSwitch::InkTheme),
            |settings| switch.initial_value(&settings),
        ),
    }
}

/// `App::after_routes` (server start only): one `warn` per switch whose env variable is set and
/// differs from the stored value. Task, scheduler, worker and `db` processes never call it.
pub fn warn_env_mismatch(ctx: &AppContext) {
    let Some(switches) = shared(ctx) else {
        return;
    };
    let snapshot = switches.snapshot();
    for switch in FeatureSwitch::ALL {
        let Some(raw) = std::env::var_os(switch.env_var()) else {
            continue;
        };
        let env_value = raw.to_string_lossy();
        let parsed = env_value == "true";
        let stored_value = snapshot.value(switch);
        if parsed != stored_value {
            tracing::warn!(
                switch = switch.key(),
                env_var = switch.env_var(),
                env_value = %env_value,
                stored_value,
                "feature switch env value ignored; the admin setting wins"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Rollout guard
// ---------------------------------------------------------------------------------------------

/// The leaderboard rollout state: `missing` steps in order, and the latest report's drift.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolloutStatus {
    pub missing: Vec<&'static str>,
    pub drift: serde_json::Value,
}

/// A completed backfill apply run, then a later completed full report with zero drift in every
/// counter (design 4.15). A missing or non-integer counter counts as drift.
///
/// # Errors
/// Database errors.
pub async fn rollout_status<C: ConnectionTrait>(conn: &C) -> Result<RolloutStatus, DbErr> {
    let row = conn
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "WITH last_apply AS (
               SELECT max(finished_at) AS at FROM contribution_backfill_runs
                WHERE mode = 'apply' AND status = 'completed'
             )
             SELECT a.at AS apply_finished_at,
                    (SELECT r.stats FROM contribution_backfill_runs r
                      WHERE r.mode = 'report' AND r.scope = 'all' AND r.status = 'completed'
                        AND a.at IS NOT NULL AND r.started_at > a.at
                      ORDER BY r.finished_at DESC LIMIT 1) AS report_stats
               FROM last_apply a",
        ))
        .await?;
    let (apply, stats): (Option<DateTime<FixedOffset>>, Option<serde_json::Value>) = match row {
        Some(r) => (
            r.try_get("", "apply_finished_at")?,
            r.try_get("", "report_stats")?,
        ),
        None => (None, None),
    };
    let mut missing = Vec::new();
    if apply.is_none() {
        missing.push("backfill_apply");
    }
    let mut drift = serde_json::Value::Null;
    match stats {
        None => missing.push("consistency_report"),
        Some(stats) => {
            let source = stats.get("drift");
            let mut out = serde_json::Map::new();
            let mut clean = true;
            for key in DRIFT_KEYS {
                let value = source.and_then(|d| d.get(key)).cloned();
                if value.as_ref().and_then(serde_json::Value::as_i64) != Some(0) {
                    clean = false;
                }
                out.insert(key.to_string(), value.unwrap_or(serde_json::Value::Null));
            }
            drift = serde_json::Value::Object(out);
            if !clean {
                missing.push("clean_consistency_report");
            }
        }
    }
    Ok(RolloutStatus { missing, drift })
}

// ---------------------------------------------------------------------------------------------
// Admin view and PATCH
// ---------------------------------------------------------------------------------------------

async fn recent_audits(
    db: &DatabaseConnection,
) -> Result<Vec<AdminFeatureSwitchAuditView>, AppError> {
    let rows = db
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT a.metadata, a.created_at, u.pid AS actor_pid, u.name AS actor_name
               FROM admin_audit_logs a
               LEFT JOIN users u ON u.id = a.actor_user_id
              WHERE a.action = $1
              ORDER BY a.created_at DESC, a.id DESC
              LIMIT $2",
            [
                AuditAction::PolicyFeatureSwitchUpdated.as_str().into(),
                RECENT_AUDITS_LIMIT.into(),
            ],
        ))
        .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let metadata: serde_json::Value = row.try_get("", "metadata")?;
        let actor_pid: Option<Uuid> = row.try_get("", "actor_pid")?;
        let actor_name: Option<String> = row.try_get("", "actor_name")?;
        out.push(AdminFeatureSwitchAuditView {
            switch: metadata["switch"].as_str().unwrap_or_default().to_string(),
            old_value: metadata["old_value"].as_bool().unwrap_or_default(),
            new_value: metadata["new_value"].as_bool().unwrap_or_default(),
            actor: actor_pid.map(|id| AdminContributionUserRefView {
                id,
                name: actor_name.unwrap_or_default(),
            }),
            at: rfc3339(row.try_get("", "created_at")?),
        });
    }
    Ok(out)
}

async fn build_view(
    ctx: &AppContext,
    actor_id: i64,
    snapshot: &FeatureSwitchesSnapshot,
) -> Result<AdminFeatureSwitchesView, AppError> {
    let configure = access::held(&ctx.db, actor_id)
        .await?
        .allows(Capability::Configure);
    let rollout = if configure {
        let status = rollout_status(&ctx.db).await?;
        Some(AdminFeatureSwitchRolloutView {
            ready: status.missing.is_empty(),
            missing: status.missing.iter().map(ToString::to_string).collect(),
        })
    } else {
        None
    };
    let switches = FeatureSwitch::ALL
        .into_iter()
        .map(|switch| {
            let meta = snapshot.meta(switch);
            let leaderboard = switch.requires_capability();
            AdminFeatureSwitchView {
                key: switch.key().to_string(),
                label: switch.label().to_string(),
                description: switch.description().to_string(),
                enabled: snapshot.value(switch),
                can_edit: !leaderboard || configure,
                requires_step_up: leaderboard,
                rollout: if leaderboard { rollout.clone() } else { None },
                updated_at: meta.updated_at.map(rfc3339),
                updated_by: meta.updated_by_pid.map(|id| AdminContributionUserRefView {
                    id,
                    name: meta.updated_by_name.clone().unwrap_or_default(),
                }),
            }
        })
        .collect();
    Ok(AdminFeatureSwitchesView {
        switches,
        recent_audits: recent_audits(&ctx.db).await?,
    })
}

fn initial_values(ctx: &AppContext) -> Result<InitialValues, AppError> {
    if let Some(switches) = shared(ctx) {
        return Ok(switches.initial_values());
    }
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    Ok(InitialValues::from_settings(&settings))
}

/// `GET /api/v1/admin/settings/feature-switches`: both switches as stored (missing rows at their
/// initial values), the caller's edit rights, the rollout state for capability holders and the
/// last 10 audit rows.
///
/// # Errors
/// Database errors.
pub async fn admin_view(
    ctx: &AppContext,
    actor_id: i64,
) -> Result<AdminFeatureSwitchesView, AppError> {
    let snapshot = read_rows_with(&ctx.db, initial_values(ctx)?).await?;
    build_view(ctx, actor_id, &snapshot).await
}

/// The caller of a PATCH.
#[derive(Debug, Clone, Copy)]
pub struct SwitchActor<'a> {
    pub user_id: i64,
    pub token_version: i32,
    pub session_id: i64,
    pub step_up_token: Option<&'a str>,
}

/// The PATCH result: the view, and whether a step-up proof was consumed.
#[derive(Debug)]
pub struct UpdateOutcome {
    pub view: AdminFeatureSwitchesView,
    pub proof_consumed: bool,
}

/// Parse the PATCH body fields (design 5.2).
///
/// # Errors
/// `400 switch unknown_feature_switch` / `400 enabled required`.
pub fn parse_patch(
    switch: Option<&str>,
    enabled: Option<bool>,
) -> Result<(FeatureSwitch, bool), AppError> {
    let switch = switch.and_then(FeatureSwitch::parse).ok_or_else(|| {
        AppError::validation(
            "switch",
            "unknown_feature_switch",
            "Choose community_leaderboard_enabled or ink_theme_enabled.",
        )
    })?;
    let enabled = enabled
        .ok_or_else(|| AppError::validation("enabled", "required", "enabled is required."))?;
    Ok((switch, enabled))
}

/// `PATCH /api/v1/admin/settings/feature-switches` (design 4.15 steps 1-10, R3-8).
///
/// # Errors
/// `401` on a stale token version; `403` (`forbidden`, `contribution_capability_required`,
/// `step_up_required`) or `401 step_up_invalid`; `409 leaderboard_rollout_incomplete`; `503` on
/// a lock timeout.
pub async fn update(
    ctx: &AppContext,
    actor: SwitchActor<'_>,
    switch: FeatureSwitch,
    enabled: bool,
) -> Result<UpdateOutcome, AppError> {
    let settings = AppSettings::get(ctx).map_err(|e| AppError::Internal(e.to_string()))?;
    let initial = initial_values(ctx)?;
    let tx = begin_locking_tx(&ctx.db).await?;

    // 1. The actor, `FOR SHARE`.
    let actor_row = users::Entity::find_by_id(actor.user_id)
        .lock_shared()
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if actor_row.token_version != actor.token_version {
        return Err(AppError::Unauthorized);
    }
    match actor_row.status.as_str() {
        "active" => {}
        "suspended" => return Err(AppError::AccountSuspended),
        _ => return Err(AppError::AccountDeactivated),
    }
    if actor_row.role != "admin" {
        return Err(AppError::Forbidden);
    }
    if actor_row.email_verified_at.is_none() {
        return Err(AppError::EmailNotVerified);
    }

    // 2. The leaderboard needs `contributions.configure` (grants `FOR SHARE`).
    if switch.requires_capability() {
        access::require_capability_in_tx(&tx, actor_row.id, Capability::Configure).await?;
    }

    // 3. Insert the row if missing, then lock it.
    insert_missing(&tx, initial, &[switch]).await?;
    let stored: bool = tx
        .query_one_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT enabled FROM system_feature_flags WHERE key = $1 FOR UPDATE",
            [switch.key().into()],
        ))
        .await?
        .ok_or_else(|| AppError::Internal("feature switch row missing after insert".into()))?
        .try_get("", "enabled")?;

    // 4. No change: commit, nothing written, no proof consumed.
    if stored == enabled {
        tx.commit().await?;
        let snapshot = post_commit_snapshot(ctx, initial, None).await?;
        return Ok(UpdateOutcome {
            view: build_view(ctx, actor_row.id, &snapshot).await?,
            proof_consumed: false,
        });
    }

    // 5. Step-up for the leaderboard only.
    let mut proof_consumed = false;
    if switch.requires_capability() {
        if let Err(err) = step_up::authorize_in_tx(
            &tx,
            &settings,
            &actor_row,
            actor.session_id,
            StepUpAction::AdminSecurityAction,
            None,
            actor.step_up_token,
            None,
        )
        .await
        {
            if matches!(err, AppError::StepUpRequired { .. }) {
                tracing::info!(actor = %actor_row.pid, "step-up required for a feature switch");
            }
            return Err(err);
        }
        proof_consumed = true;
    }

    // 6. Rollout guard when turning the leaderboard on.
    if switch == FeatureSwitch::CommunityLeaderboard && enabled {
        let status = rollout_status(&tx).await?;
        if !status.missing.is_empty() {
            tracing::info!(missing = ?status.missing, "leaderboard rollout incomplete");
            return Err(AppError::LeaderboardRolloutIncomplete {
                missing: status.missing,
                drift: status.drift,
            });
        }
    }

    // 7-8. Update and audit.
    tx.execute_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        "UPDATE system_feature_flags SET enabled = $2, updated_by = $3, updated_at = now()
          WHERE key = $1",
        [switch.key().into(), enabled.into(), actor_row.id.into()],
    ))
    .await?;
    admin_audit_logs::Model::record_in_tx(
        &tx,
        actor_row.id,
        FEATURE_SWITCHES_TARGET_PID,
        AuditPayload::PolicyFeatureSwitchUpdated {
            switch: switch.key().to_string(),
            old_value: stored,
            new_value: enabled,
        },
    )
    .await?;
    let committed = read_rows_with(&tx, initial).await?;

    // 9. Commit.
    tx.commit().await?;

    // 10. Refresh under the mutex; R3-8 fallback on a failed read.
    let snapshot = post_commit_snapshot(ctx, initial, Some(committed)).await?;
    realtime::publish(
        ctx,
        RealtimeModule::AuditLogs,
        "admin:settings",
        EventAudience::AdminOnly,
    );
    realtime::notify_audit_logged(ctx);
    tracing::info!(
        switch = switch.key(),
        enabled,
        actor_pid = %actor_row.pid,
        "feature_switch_updated"
    );
    Ok(UpdateOutcome {
        view: build_view(ctx, actor_row.id, &snapshot).await?,
        proof_consumed,
    })
}

/// Step 10: refresh under the mutex (waiting for it) and answer from that snapshot. When the
/// read fails (R3-8), the snapshot keeps its values and is marked stale so the next read
/// refreshes; the answer is built from the transaction's committed values, when there are any.
async fn post_commit_snapshot(
    ctx: &AppContext,
    initial: InitialValues,
    committed: Option<FeatureSwitchesSnapshot>,
) -> Result<FeatureSwitchesSnapshot, AppError> {
    let Some(switches) = shared(ctx) else {
        return match committed {
            Some(snapshot) => Ok(snapshot),
            None => Ok(read_rows_with(&ctx.db, initial).await?),
        };
    };
    let _guard = switches.refresh.lock().await;
    match switches.refresh_locked(&ctx.db).await {
        Ok(snapshot) => Ok((*snapshot).clone()),
        Err(err) => {
            tracing::warn!(error = %err, "feature switch refresh after commit failed; answering from the committed values");
            switches.mark_stale_locked();
            Ok(committed.unwrap_or_else(|| (*switches.snapshot()).clone()))
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switch_keys_parse_and_target_pid_is_four() {
        for switch in FeatureSwitch::ALL {
            assert_eq!(FeatureSwitch::parse(switch.key()), Some(switch));
        }
        assert_eq!(FeatureSwitch::parse("multi_account_enabled"), None);
        assert_eq!(
            FEATURE_SWITCHES_TARGET_PID.to_string(),
            "00000000-0000-0000-0000-000000000004"
        );
    }

    #[test]
    fn patch_fields_are_validated() {
        assert_eq!(
            parse_patch(Some("ink_theme_enabled"), Some(false)).unwrap(),
            (FeatureSwitch::InkTheme, false)
        );
        assert!(parse_patch(Some("realtime.enabled"), Some(true)).is_err());
        assert!(parse_patch(None, Some(true)).is_err());
        assert!(parse_patch(Some("ink_theme_enabled"), None).is_err());
    }
}
