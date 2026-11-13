#![allow(elided_lifetimes_in_paths)]
#![allow(clippy::wildcard_imports)]
pub use sea_orm_migration::prelude::*;
mod m20220101_000001_users;
mod m20261201_000001_extend_users;
mod m20261215_000001_speakers;
mod m20261220_000001_events;
mod m20261225_000001_event_registrations;
mod m20261230_000001_notifications;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20220101_000001_users::Migration),
            Box::new(m20261201_000001_extend_users::Migration),
            Box::new(m20261215_000001_speakers::Migration),
            Box::new(m20261220_000001_events::Migration),
            Box::new(m20261225_000001_event_registrations::Migration),
            Box::new(m20261230_000001_notifications::Migration),
            // inject-above (do not remove this comment)
        ]
    }
}
