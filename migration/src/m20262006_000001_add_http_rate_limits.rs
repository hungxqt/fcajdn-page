//! Wave 4 Finding 28: WAL-free PostgreSQL `UNLOGGED TABLE http_rate_limits` for
//! multi-replica, HMAC-blinded application-layer HTTP rate limiting.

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

CREATE UNLOGGED TABLE http_rate_limits (
  bucket_key VARCHAR(160) PRIMARY KEY,
  tokens     DOUBLE PRECISION NOT NULL,
  updated_at TIMESTAMPTZ NOT NULL,
  expires_at TIMESTAMPTZ NOT NULL,
  CONSTRAINT ck_http_rate_limits_bucket_key_len
    CHECK (char_length(bucket_key) BETWEEN 3 AND 160),
  CONSTRAINT ck_http_rate_limits_tokens_bounds
    CHECK (
      tokens NOT IN (
        'NaN'::double precision,
        'Infinity'::double precision,
        '-Infinity'::double precision
      )
      AND tokens >= 0.0
    )
);

CREATE INDEX ix_http_rate_limits_expires
  ON http_rate_limits (expires_at);
",
            )
            .await
            .map(|_| ())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

DROP TABLE IF EXISTS http_rate_limits;
",
            )
            .await
            .map(|_| ())
    }
}
