//! Shared PostgreSQL token bucket table for coordinated multi-replica SMTP rate limiting
//! (Wave 3 Finding 22, ADR-009 / Q16).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

CREATE TABLE smtp_rate_limits (
  id         smallint PRIMARY KEY,
  tokens     double precision NOT NULL,
  updated_at timestamptz NOT NULL DEFAULT now(),
  CONSTRAINT ck_smtp_rate_limits_singleton CHECK (id = 1),
  CONSTRAINT ck_smtp_rate_limits_tokens_finite
    CHECK (tokens NOT IN ('NaN'::double precision, 'Infinity'::double precision, '-Infinity'::double precision))
);

INSERT INTO smtp_rate_limits (id, tokens, updated_at)
VALUES (1, 1.0, clock_timestamp())
ON CONFLICT (id) DO NOTHING;
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

DROP TABLE IF EXISTS smtp_rate_limits;
",
            )
            .await?;
        Ok(())
    }
}
