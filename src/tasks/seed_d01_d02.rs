//! Explicit Dev-only QA fixture. The private importer never runs from app boot.

mod fixtures;
mod report;

use loco_rs::prelude::*;

use super::dev_seed as guard;
use crate as seed_d01_d02_app;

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
        let (mode, tx) = guard::begin(ctx, vars, "ENABLE_D01_D02_DEV_SEED").await?;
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
