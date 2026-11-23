use std::{future::Future, path::PathBuf};

use event_platform::app::App;
use loco_rs::{
    app::Hooks,
    boot::{BootResult, StartMode},
    environment::Environment,
};
use migration::{Migrator, MigratorTrait};
use sea_orm::{ConnectionTrait, Database, DatabaseConnection, DbBackend, QueryResult, Statement};

pub const MIGRATION_TEST_DB: &str = "event_platform_test_migration";
pub const MIGRATION_PARITY_DB: &str = "event_platform_test_migration_fresh";
pub const FX_V12_SQL: &str = include_str!("fixtures/fx_v12.sql");

pub fn repo_path(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

pub fn replace_db_in_url(url: &str, db_name: &str) -> String {
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let (prefix, _) = base
        .rsplit_once('/')
        .unwrap_or_else(|| panic!("invalid postgres url: {url}"));
    match query {
        Some(q) => format!("{prefix}/{db_name}?{q}"),
        None => format!("{prefix}/{db_name}"),
    }
}

pub async fn base_postgres_url() -> String {
    if let Ok(url) = std::env::var("DATABASE_URL") {
        if !url.trim().is_empty() {
            return url;
        }
    }
    let cfg = App::load_config(&Environment::Test)
        .await
        .expect("load Environment::Test config");
    cfg.database.uri
}

pub async fn create_fresh_db(admin_url: &str, db_name: &str) -> DatabaseConnection {
    let admin_db = Database::connect(admin_url)
        .await
        .expect("connect to postgres admin database");
    admin_db
        .execute_unprepared(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop old migration test database");
    admin_db
        .execute_unprepared(&format!("CREATE DATABASE {db_name};"))
        .await
        .expect("create migration test database");
    drop(admin_db);

    let db_url = replace_db_in_url(admin_url, db_name);
    Database::connect(&db_url)
        .await
        .expect("connect to isolated migration database")
}

pub async fn drop_db_if_exists(admin_url: &str, db_name: &str) {
    if let Ok(admin_db) = Database::connect(admin_url).await {
        let _ = admin_db
            .execute_unprepared(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
            .await;
    }
}

pub struct DbCleanupGuard {
    admin_url: Option<String>,
    db_name: &'static str,
}

impl DbCleanupGuard {
    pub fn new(admin_url: String, db_name: &'static str) -> Self {
        Self {
            admin_url: Some(admin_url),
            db_name,
        }
    }

    pub async fn cleanup_now(&mut self) {
        if let Some(admin_url) = self.admin_url.take() {
            drop_db_if_exists(&admin_url, self.db_name).await;
        }
    }
}

impl Drop for DbCleanupGuard {
    fn drop(&mut self) {
        if let Some(admin_url) = self.admin_url.take() {
            let db_name = self.db_name;
            let _ = std::thread::spawn(move || {
                if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    rt.block_on(drop_db_if_exists(&admin_url, db_name));
                }
            })
            .join();
        }
    }
}

/// Runs a migration test against a dedicated empty database `MIGRATION_TEST_DB`,
/// dropping `MIGRATION_TEST_DB` unconditionally on completion (or panic unwind)
/// without touching `_test`.
pub async fn with_isolated_migration_db<F, Fut>(f: F)
where
    F: FnOnce(DatabaseConnection, String, String) -> Fut,
    Fut: Future<Output = ()>,
{
    let base_url = base_postgres_url().await;
    let admin_url = replace_db_in_url(&base_url, "postgres");
    let db_url = replace_db_in_url(&admin_url, MIGRATION_TEST_DB);
    let db = create_fresh_db(&admin_url, MIGRATION_TEST_DB).await;

    let mut guard = DbCleanupGuard {
        admin_url: Some(admin_url.clone()),
        db_name: MIGRATION_TEST_DB,
    };

    f(db.clone(), db_url, admin_url.clone()).await;

    drop(db);
    guard.admin_url.take();
    drop_db_if_exists(&admin_url, MIGRATION_TEST_DB).await;
}

/// Migrates an empty database to v1.2 (first 6 migrations) and loads `FX-V12`.
pub async fn seed_v12_fixture(db: &DatabaseConnection) {
    Migrator::up(db, Some(6))
        .await
        .expect("apply v1.2 baseline migrations (6 steps)");
    db.execute_unprepared(FX_V12_SQL)
        .await
        .expect("load FX-V12 SQL fixture");
}

/// Boots Loco `App` (`StartMode::ServerOnly`) connected to the given migration database
/// without running `auto_migrate`, `dangerously_truncate`, or `dangerously_recreate`.
pub async fn boot_for_db(db_url: &str) -> BootResult {
    let mut cfg = App::load_config(&Environment::Test)
        .await
        .expect("load Environment::Test config");
    cfg.database.uri = db_url.to_string();
    cfg.database.auto_migrate = false;
    cfg.database.dangerously_truncate = false;
    cfg.database.dangerously_recreate = false;
    App::boot(StartMode::ServerOnly, &Environment::Test, cfg)
        .await
        .expect("boot App against isolated migration DB")
}

pub async fn query_one(db: &DatabaseConnection, sql: &str) -> QueryResult {
    db.query_one_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap_or_else(|e| panic!("query_one failed ({e}): {sql}"))
        .unwrap_or_else(|| panic!("query_one returned no row: {sql}"))
}

pub async fn query_all(db: &DatabaseConnection, sql: &str) -> Vec<QueryResult> {
    db.query_all_raw(Statement::from_string(DbBackend::Postgres, sql.to_string()))
        .await
        .unwrap_or_else(|e| panic!("query_all failed ({e}): {sql}"))
}

pub async fn query_scalar_i64(db: &DatabaseConnection, sql: &str) -> i64 {
    query_one(db, sql)
        .await
        .try_get_by_index::<i64>(0)
        .unwrap_or_else(|e| panic!("scalar i64 decode failed ({e}): {sql}"))
}

pub async fn query_scalar_bool(db: &DatabaseConnection, sql: &str) -> bool {
    query_one(db, sql)
        .await
        .try_get_by_index::<bool>(0)
        .unwrap_or_else(|e| panic!("scalar bool decode failed ({e}): {sql}"))
}

pub async fn query_scalar_string(db: &DatabaseConnection, sql: &str) -> String {
    query_one(db, sql)
        .await
        .try_get_by_index::<String>(0)
        .unwrap_or_else(|e| panic!("scalar string decode failed ({e}): {sql}"))
}

/// Applies every pending migration that precedes `m20261120_123145_curated_registration_phase1`.
///
/// Suites written for the pre-curated schema seed data (or assert historical constraint names)
/// and must not run the curated migration, whose wipe deletes the seeded event-domain rows.
/// The curated migration has its own suite (`tc_mig_curated_phase1`).
pub async fn migrate_to_pre_curated(db: &DatabaseConnection) -> Result<(), sea_orm::DbErr> {
    let pending = Migrator::get_pending_migrations(db).await?;
    let steps = pending
        .iter()
        .position(|m| m.name().contains("curated_registration_phase1"))
        .unwrap_or(pending.len());
    if steps > 0 {
        Migrator::up(
            db,
            Some(u32::try_from(steps).expect("migration count fits u32")),
        )
        .await?;
    }
    Ok(())
}

/// Applies every pending migration except the newest one, which must be the curated Phase 2
/// contraction (`m20261122_141653_curated_registration_phase2_contract`).
///
/// Suites that cover the curated Phase 1 schema (waitlist / extra-slot / fallback objects still
/// present) run against this state; Phase 2 has its own suite (`tc_mig_curated_phase2`).
pub async fn migrate_to_pre_phase2(db: &DatabaseConnection) -> Result<(), sea_orm::DbErr> {
    let pending = Migrator::get_pending_migrations(db).await?;
    if let Some(last) = pending.last() {
        assert!(
            last.name().contains("curated_registration_phase2_contract"),
            "the Phase 2 migration must be the newest one, found {}",
            last.name()
        );
    }
    let steps = pending.len().saturating_sub(1);
    if steps > 0 {
        Migrator::up(
            db,
            Some(u32::try_from(steps).expect("migration count fits u32")),
        )
        .await?;
    }
    Ok(())
}
