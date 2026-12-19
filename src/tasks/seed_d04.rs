//! Opt-in, manual D04 event comparison fixture for Dev.
mod fixtures;

use loco_rs::prelude::*;

use super::dev_seed::{self, Mode};

pub struct SeedD04;

#[async_trait]
impl Task for SeedD04 {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "seed_d04".to_owned(),
            detail: "Preview D04 QA data by default. Apply with dry_run:false confirm:dev-page, \
                      verify with verify_only:true."
                .to_owned(),
        }
    }

    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let (mode, tx) = dev_seed::begin(ctx, vars, "ENABLE_D04_DEV_SEED").await?;
        let report = fixtures::inspect_or_install(&tx, mode).await?;
        tx.commit()
            .await
            .map_err(|_| Error::string("seed_d04 commit failed"))?;
        report.print(mode)?;
        if mode != Mode::DryRun && !report.complete() {
            return Err(Error::string(
                "seed_d04 found missing or changed fixture rows",
            ));
        }
        Ok(())
    }
}
