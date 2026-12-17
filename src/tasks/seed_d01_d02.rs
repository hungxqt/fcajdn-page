//! Explicit Dev-only QA fixture. The private importer never runs from app boot.

mod fixtures;
mod guard;
mod report;

use loco_rs::prelude::*;
use sea_orm::{AccessMode, IsolationLevel, TransactionTrait};

use crate::{self as seed_d01_d02_app, settings::AppSettings};

pub struct SeedD01D02;

#[async_trait]
impl Task for SeedD01D02 {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "seed_d01_d02".to_string(),
            detail: "Inspect or install the D01/D02 Dev QA fixture. Defaults to dry run. \
                     Apply with dry_run:false confirm:dev-page, inspect with verify_only:true."
                .to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let mode = guard::Mode::parse(vars)?;
        let marker = std::env::var("ENABLE_D01_D02_DEV_SEED").ok();
        guard::check_marker(marker.as_deref())?;
        let settings = AppSettings::get(ctx).map_err(|_| {
            Error::string("seed_d01_d02 guard refused: could not read effective frontend origin")
        })?;
        guard::check_origins(&ctx.config.server.host, &settings.frontend_url)?;

        let access_mode = if mode == guard::Mode::Apply {
            AccessMode::ReadWrite
        } else {
            AccessMode::ReadOnly
        };
        // Apply uses READ COMMITTED: after waiting for the transaction lock, the next
        // statement must see the previous installer commit. Verify uses one snapshot.
        let isolation = if mode == guard::Mode::Apply {
            IsolationLevel::ReadCommitted
        } else {
            IsolationLevel::RepeatableRead
        };
        let tx = ctx
            .db
            .begin_with_config(Some(isolation), Some(access_mode))
            .await
            .map_err(|_| Error::string("seed_d01_d02 could not start a database transaction"))?;
        guard::check_database(&tx).await?;
        let report = fixtures::inspect_or_install(&tx, mode).await?;
        tx.commit()
            .await
            .map_err(|_| Error::string("seed_d01_d02 could not commit the transaction"))?;
        report.print(mode)?;
        if mode == guard::Mode::Verify && !report.complete() {
            return Err(Error::string(
                "seed_d01_d02 verification found missing rows or drift",
            ));
        }
        Ok(())
    }
}
