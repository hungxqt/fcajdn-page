//! Backfill and reconcile runs (`contribution_backfill_runs`, design 4.9).

use loco_rs::prelude::*;

pub use super::_entities::contribution_backfill_runs::{self, ActiveModel, Column, Entity, Model};

pub type ContributionBackfillRuns = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}
