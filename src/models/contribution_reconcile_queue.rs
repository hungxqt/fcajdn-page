//! Durable repair markers of failed hooks (`contribution_reconcile_queue`, design 3.9, 4.6).
//! Written and drained by `services::contributions::queue`.

use loco_rs::prelude::*;

pub use super::_entities::contribution_reconcile_queue::{
    self, ActiveModel, Column, Entity, Model,
};

pub type ContributionReconcileQueue = Entity;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}
