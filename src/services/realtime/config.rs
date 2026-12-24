//! Centralized database-persisted + runtime-reactive realtime feature flag service.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

use chrono::{DateTime, FixedOffset};
use loco_rs::app::AppContext;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, EntityTrait,
    QueryFilter, QueryOrder, QuerySelect, Statement,
};
use tokio::sync::watch;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor, Role},
    errors::AppError,
    models::{
        _entities::{admin_audit_logs, system_feature_flags, users},
        admin_audit_logs::{
            AuditAction, AuditPayload, RealtimeFlagAuditChange, REALTIME_FEATURE_FLAGS_TARGET_PID,
        },
        system_feature_flags as flag_model,
    },
    services::{
        begin_locking_tx,
        realtime::{
            hub::RealtimeHub,
            publisher,
            types::{
                EventAudience, RealtimeModule, GLOBAL_REALTIME_FLAG_DESCRIPTION,
                GLOBAL_REALTIME_FLAG_KEY,
            },
        },
    },
};

const RECENT_FLAG_AUDITS_LIMIT: u64 = 20;

/// Metadata stored per persisted feature flag row.
#[derive(Debug, Clone)]
pub struct FlagRowMeta {
    pub key: String,
    pub label: String,
    pub description: String,
    pub enabled: bool,
    pub updated_at: Option<DateTime<FixedOffset>>,
    pub updated_by_user_id: Option<Uuid>,
}

/// Immutable atomic snapshot of all realtime feature flags.
#[derive(Debug, Clone)]
pub struct RealtimeConfigSnapshot {
    pub global_enabled: bool,
    pub modules: BTreeMap<RealtimeModule, bool>,
    pub version: u64,
    pub updated_at: Option<DateTime<FixedOffset>>,
    pub updated_by_user_id: Option<Uuid>,
    pub rows: BTreeMap<String, FlagRowMeta>,
}

impl Default for RealtimeConfigSnapshot {
    fn default() -> Self {
        let mut modules = BTreeMap::new();
        let mut rows = BTreeMap::new();
        rows.insert(
            GLOBAL_REALTIME_FLAG_KEY.to_string(),
            FlagRowMeta {
                key: GLOBAL_REALTIME_FLAG_KEY.to_string(),
                label: "Enable Realtime Updates".to_string(),
                description: GLOBAL_REALTIME_FLAG_DESCRIPTION.to_string(),
                enabled: false,
                updated_at: None,
                updated_by_user_id: None,
            },
        );
        for module in RealtimeModule::ALL {
            modules.insert(module, true);
            rows.insert(
                module.as_key().to_string(),
                FlagRowMeta {
                    key: module.as_key().to_string(),
                    label: module.label().to_string(),
                    description: module.description().to_string(),
                    enabled: true,
                    updated_at: None,
                    updated_by_user_id: None,
                },
            );
        }
        Self {
            global_enabled: false,
            modules,
            version: 1,
            updated_at: None,
            updated_by_user_id: None,
            rows,
        }
    }
}

impl RealtimeConfigSnapshot {
    #[must_use]
    pub fn is_module_effective(&self, module: RealtimeModule) -> bool {
        self.global_enabled && self.modules.get(&module).copied().unwrap_or(true)
    }
}

/// Recent audit item rendered in Admin Realtime Settings.
#[derive(Debug, Clone)]
pub struct RealtimeFlagAuditEntry {
    pub id: Uuid,
    pub actor_user_id: Uuid,
    pub actor_name: Option<String>,
    pub actor_email: Option<String>,
    pub changes: Vec<RealtimeFlagAuditChange>,
    pub created_at: DateTime<FixedOffset>,
}

/// Complete Admin settings payload returned by GET/PATCH `/api/v1/admin/settings/realtime`.
#[derive(Debug, Clone)]
pub struct AdminRealtimeSettingsSnapshot {
    pub config: Arc<RealtimeConfigSnapshot>,
    pub active_connections: usize,
    pub recent_audits: Vec<RealtimeFlagAuditEntry>,
}

/// Partial update payload for `PATCH /api/v1/admin/settings/realtime`.
#[derive(Debug, Clone, Default)]
pub struct RealtimeFlagsPatch {
    pub enabled: Option<bool>,
    pub modules: Option<BTreeMap<String, bool>>,
}

/// Process-wide centralized configuration service stored in `ctx.shared_store`.
pub struct RealtimeFeatureConfig {
    tx: watch::Sender<Arc<RealtimeConfigSnapshot>>,
    /// Kept alive for the process lifetime so `watch` updates never drop when zero SSE clients are connected.
    _keepalive_rx: watch::Receiver<Arc<RealtimeConfigSnapshot>>,
    version_seq: AtomicU64,
}

impl Default for RealtimeFeatureConfig {
    fn default() -> Self {
        let initial = Arc::new(RealtimeConfigSnapshot::default());
        let (tx, _keepalive_rx) = watch::channel(initial);
        Self {
            tx,
            _keepalive_rx,
            version_seq: AtomicU64::new(1),
        }
    }
}

impl RealtimeFeatureConfig {
    /// Load persisted flags from PostgreSQL on boot.
    ///
    /// # Errors
    /// Propagates database read errors.
    pub async fn load_from_db(db: &DatabaseConnection) -> Result<Self, AppError> {
        let table_exists = db
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SELECT to_regclass('system_feature_flags') IS NOT NULL AS exists",
            ))
            .await?
            .is_some_and(|row| row.try_get::<bool>("", "exists").unwrap_or(false));
        let snap = if table_exists {
            build_snapshot_from_db(db, 1).await?
        } else {
            tracing::warn!(
                "system_feature_flags table absent during boot (historical migration); defaulting realtime.enabled to false"
            );
            RealtimeConfigSnapshot::default()
        };
        let (tx, _keepalive_rx) = watch::channel(Arc::new(snap));
        Ok(Self {
            tx,
            _keepalive_rx,
            version_seq: AtomicU64::new(1),
        })
    }

    #[must_use]
    pub fn snapshot(&self) -> Arc<RealtimeConfigSnapshot> {
        self.tx.borrow().clone()
    }

    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<Arc<RealtimeConfigSnapshot>> {
        self.tx.subscribe()
    }

    #[must_use]
    pub fn is_global_enabled(&self) -> bool {
        self.tx.borrow().global_enabled
    }

    #[must_use]
    pub fn is_module_effective(&self, module: RealtimeModule) -> bool {
        self.tx.borrow().is_module_effective(module)
    }

    pub fn apply_snapshot(&self, mut snap: RealtimeConfigSnapshot) -> Arc<RealtimeConfigSnapshot> {
        let next_ver = self.version_seq.fetch_add(1, Ordering::AcqRel) + 1;
        snap.version = next_ver;
        let arc = Arc::new(snap);
        self.tx.send_replace(Arc::clone(&arc));
        arc
    }

    /// Re-sync runtime watch state from PostgreSQL (useful in tests after DB mutations/resets).
    pub async fn reload_from_db(
        &self,
        db: &DatabaseConnection,
    ) -> Result<Arc<RealtimeConfigSnapshot>, AppError> {
        let next_ver = self.version_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let snap = build_snapshot_from_db(db, next_ver).await?;
        let arc = Arc::new(snap);
        self.tx.send_replace(Arc::clone(&arc));
        Ok(arc)
    }
}

async fn db_now(tx: &DatabaseTransaction) -> Result<DateTime<FixedOffset>, AppError> {
    let row = tx
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            "SELECT now() AS now",
        ))
        .await?
        .ok_or_else(|| AppError::Internal("SELECT now() returned no row".into()))?;
    row.try_get::<DateTime<FixedOffset>>("", "now")
        .map_err(Into::into)
}

async fn build_snapshot_from_db<C: ConnectionTrait>(
    db: &C,
    version: u64,
) -> Result<RealtimeConfigSnapshot, AppError> {
    let db_rows = flag_model::Model::find_all_ordered(db).await?;
    let mut snap = RealtimeConfigSnapshot {
        version,
        ..Default::default()
    };

    if db_rows.is_empty() {
        return Ok(snap);
    }

    let mut actor_ids: Vec<i64> = db_rows.iter().filter_map(|r| r.updated_by).collect();
    actor_ids.sort_unstable();
    actor_ids.dedup();
    let actor_pids: HashMap<i64, Uuid> = if actor_ids.is_empty() {
        HashMap::new()
    } else {
        users::Entity::find()
            .filter(users::Column::Id.is_in(actor_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|u| (u.id, u.pid))
            .collect()
    };

    let mut latest_at: Option<DateTime<FixedOffset>> = None;
    let mut latest_actor_pid: Option<Uuid> = None;

    for row in db_rows {
        // Other runtime switches share the table (feature switches, ADR-057): they must not
        // count as realtime changes.
        if row.key != GLOBAL_REALTIME_FLAG_KEY && RealtimeModule::from_key(&row.key).is_none() {
            continue;
        }
        let actor_pid = row.updated_by.and_then(|uid| actor_pids.get(&uid).copied());
        if row.updated_by.is_some() && latest_at.is_none_or(|prev| row.updated_at >= prev) {
            latest_at = Some(row.updated_at);
            latest_actor_pid = actor_pid;
        }

        if row.key == GLOBAL_REALTIME_FLAG_KEY {
            snap.global_enabled = row.enabled;
            if let Some(meta) = snap.rows.get_mut(GLOBAL_REALTIME_FLAG_KEY) {
                meta.enabled = row.enabled;
                meta.updated_at = Some(row.updated_at);
                meta.updated_by_user_id = actor_pid;
            }
        } else if let Some(module) = RealtimeModule::from_key(&row.key) {
            snap.modules.insert(module, row.enabled);
            if let Some(meta) = snap.rows.get_mut(module.as_key()) {
                meta.enabled = row.enabled;
                meta.updated_at = Some(row.updated_at);
                meta.updated_by_user_id = actor_pid;
            }
        }
    }

    snap.updated_at = latest_at;
    snap.updated_by_user_id = latest_actor_pid;
    Ok(snap)
}

async fn fetch_recent_flag_audits<C: ConnectionTrait>(
    db: &C,
) -> Result<Vec<RealtimeFlagAuditEntry>, AppError> {
    let audit_rows = admin_audit_logs::Entity::find()
        .filter(
            admin_audit_logs::Column::Action
                .eq(AuditAction::PolicyRealtimeFeatureFlagsUpdated.as_str()),
        )
        .order_by_desc(admin_audit_logs::Column::CreatedAt)
        .order_by_desc(admin_audit_logs::Column::Id)
        .limit(RECENT_FLAG_AUDITS_LIMIT)
        .all(db)
        .await?;

    if audit_rows.is_empty() {
        return Ok(Vec::new());
    }

    let mut actor_ids: Vec<i64> = audit_rows.iter().map(|r| r.actor_user_id).collect();
    actor_ids.sort_unstable();
    actor_ids.dedup();
    let actors_by_id: HashMap<i64, users::Model> = users::Entity::find()
        .filter(users::Column::Id.is_in(actor_ids))
        .all(db)
        .await?
        .into_iter()
        .map(|u| (u.id, u))
        .collect();

    let mut out = Vec::with_capacity(audit_rows.len());
    for row in audit_rows {
        let actor = actors_by_id.get(&row.actor_user_id);
        let changes: Vec<RealtimeFlagAuditChange> = row
            .metadata
            .get("changes")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        out.push(RealtimeFlagAuditEntry {
            id: row.pid,
            actor_user_id: actor.map_or(row.target_pid, |u| u.pid),
            actor_name: actor.map(|u| u.name.clone()),
            actor_email: actor.map(|u| u.email.clone()),
            changes,
            created_at: row.created_at,
        });
    }
    Ok(out)
}

fn require_verified_active_admin(
    actor: &Actor,
    actor_email_verified: bool,
) -> Result<(), AppError> {
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }
    if !actor_email_verified {
        return Err(AppError::EmailNotVerified);
    }
    if !policies::can_manage_email_ownership_policies(actor, actor_email_verified) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

/// Read current Admin realtime feature flag settings + recent audits + connection count.
pub async fn get_admin_settings(
    ctx: &AppContext,
    actor: &Actor,
    actor_user: &users::Model,
) -> Result<AdminRealtimeSettingsSnapshot, AppError> {
    require_verified_active_admin(actor, actor_user.email_verified_at.is_some())?;
    let runtime_version = ctx
        .shared_store
        .get::<Arc<RealtimeFeatureConfig>>()
        .map_or(1, |cfg| cfg.snapshot().version);
    let config = Arc::new(build_snapshot_from_db(&ctx.db, runtime_version).await?);
    let active_connections = ctx
        .shared_store
        .get::<Arc<RealtimeHub>>()
        .map_or(0, |hub| hub.active_connections());
    let recent_audits = fetch_recent_flag_audits(&ctx.db).await?;

    Ok(AdminRealtimeSettingsSnapshot {
        config,
        active_connections,
        recent_audits,
    })
}

/// Atomically update global/module realtime feature flags, record audit log, and propagate live.
pub async fn update_admin_settings(
    ctx: &AppContext,
    actor: &Actor,
    actor_tv: i32,
    patch: RealtimeFlagsPatch,
) -> Result<AdminRealtimeSettingsSnapshot, AppError> {
    let has_modules = patch.modules.as_ref().is_some_and(|m| !m.is_empty());
    if patch.enabled.is_none() && !has_modules {
        return Err(AppError::validation(
            "body",
            "at_least_one_setting_required",
            "Provide at least one realtime flag to update.",
        ));
    }
    if let Some(modules) = patch.modules.as_ref() {
        for key in modules.keys() {
            if RealtimeModule::from_key(key).is_none() {
                return Err(AppError::validation(
                    "modules",
                    "unknown_feature_flag",
                    &format!("Unknown realtime module feature flag: {key}"),
                ));
            }
        }
    }
    match actor.status {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    if actor.role != Role::Admin {
        return Err(AppError::Forbidden);
    }

    let tx = begin_locking_tx(&ctx.db).await?;

    let actor_row = users::Entity::find_by_id(actor.id)
        .lock_exclusive()
        .one(&tx)
        .await?
        .ok_or(AppError::Unauthorized)?;
    if actor_row.token_version != actor_tv {
        return Err(AppError::Unauthorized);
    }
    match actor_row.account_status()? {
        AccountStatus::Deactivated => return Err(AppError::AccountDeactivated),
        AccountStatus::Suspended => return Err(AppError::AccountSuspended),
        AccountStatus::Active => {}
    }
    let fresh_actor = actor_row.to_actor()?;
    require_verified_active_admin(&fresh_actor, actor_row.email_verified_at.is_some())?;

    let seeds = RealtimeModule::default_seeds();
    let locked_rows = system_feature_flags::Model::ensure_and_lock_all_in_tx(&tx, &seeds).await?;
    let now = db_now(&tx).await?;

    let mut desired: BTreeMap<String, bool> = BTreeMap::new();
    if let Some(enabled) = patch.enabled {
        desired.insert(GLOBAL_REALTIME_FLAG_KEY.to_string(), enabled);
    }
    if let Some(modules) = patch.modules {
        for (key, enabled) in modules {
            desired.insert(key.trim().to_string(), enabled);
        }
    }

    let mut changes = Vec::new();
    for row in locked_rows {
        if let Some(&target_enabled) = desired.get(&row.key) {
            if row.enabled != target_enabled {
                let key_copy = row.key.clone();
                let old_val = row.enabled;
                row.set_enabled_in_tx(&tx, target_enabled, fresh_actor.id, now)
                    .await?;
                changes.push(RealtimeFlagAuditChange {
                    key: key_copy,
                    old_value: old_val,
                    new_value: target_enabled,
                });
            }
        }
    }

    if !changes.is_empty() {
        admin_audit_logs::Model::record_in_tx(
            &tx,
            fresh_actor.id,
            REALTIME_FEATURE_FLAGS_TARGET_PID,
            AuditPayload::PolicyRealtimeFeatureFlagsUpdated {
                changes: changes.clone(),
            },
        )
        .await?;
    }

    let snap = build_snapshot_from_db(&tx, 0).await?;
    tx.commit().await?;

    let applied = if let Some(cfg) = ctx.shared_store.get::<Arc<RealtimeFeatureConfig>>() {
        if changes.is_empty() {
            cfg.snapshot()
        } else {
            cfg.apply_snapshot(snap)
        }
    } else {
        Arc::new(snap)
    };

    if !changes.is_empty() {
        tracing::info!(
            actor_pid = %actor.pid,
            global_enabled = applied.global_enabled,
            changed_count = changes.len(),
            "realtime_feature_flags_updated"
        );
        publisher::publish(
            ctx,
            RealtimeModule::AuditLogs,
            "admin:audit_logs",
            EventAudience::AdminOnly,
        );
        publisher::publish(
            ctx,
            RealtimeModule::AuditLogs,
            "admin:settings",
            EventAudience::AdminOnly,
        );
    }

    let active_connections = ctx
        .shared_store
        .get::<Arc<RealtimeHub>>()
        .map_or(0, |hub| hub.active_connections());
    let recent_audits = fetch_recent_flag_audits(&ctx.db).await?;

    Ok(AdminRealtimeSettingsSnapshot {
        config: applied,
        active_connections,
        recent_audits,
    })
}
