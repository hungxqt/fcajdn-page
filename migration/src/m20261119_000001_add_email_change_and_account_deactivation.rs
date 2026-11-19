use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection().execute_unprepared(r#"
            SET LOCAL lock_timeout = '5s';

            -- 1. Extend users with two-step email change challenge & self-deactivation columns
            ALTER TABLE users
              ADD COLUMN pending_email               varchar(254),
              ADD COLUMN email_change_token_hash     varchar(64),
              ADD COLUMN email_change_requested_at   timestamptz,
              ADD COLUMN email_change_sent_at        timestamptz,
              ADD COLUMN email_change_notice_sent_at timestamptz,
              ADD COLUMN email_change_request_tv     integer,
              ADD COLUMN email_change_generation     integer NOT NULL DEFAULT 0,
              ADD COLUMN deactivated_at              timestamptz;

            -- 2. Update user status & counter constraints using NOT VALID + VALIDATE CONSTRAINT
            ALTER TABLE users DROP CONSTRAINT ck_users_status;
            ALTER TABLE users
              ADD CONSTRAINT ck_users_status
                CHECK (status IN ('active', 'suspended', 'deactivated')) NOT VALID;
            ALTER TABLE users VALIDATE CONSTRAINT ck_users_status;

            ALTER TABLE users DROP CONSTRAINT ck_users_status_reason;
            ALTER TABLE users
              ADD CONSTRAINT ck_users_status_reason
                CHECK (
                  (status = 'suspended' AND status_reason IS NOT NULL)
                  OR status IN ('active', 'deactivated')
                ) NOT VALID;
            ALTER TABLE users VALIDATE CONSTRAINT ck_users_status_reason;

            ALTER TABLE users DROP CONSTRAINT ck_users_counters;
            ALTER TABLE users
              ADD CONSTRAINT ck_users_counters
                CHECK (
                  token_version >= 0
                  AND failed_login_attempts >= 0
                  AND email_verification_generation >= 0
                  AND password_reset_generation >= 0
                  AND email_change_generation >= 0
                ) NOT VALID;
            ALTER TABLE users VALIDATE CONSTRAINT ck_users_counters;

            ALTER TABLE users
              ADD CONSTRAINT ck_users_deactivated_at
                CHECK ((status = 'deactivated') = (deactivated_at IS NOT NULL)) NOT VALID,
              ADD CONSTRAINT ck_users_pending_email_valid
                CHECK (
                  pending_email IS NULL
                  OR (
                    pending_email = lower(btrim(pending_email))
                    AND char_length(pending_email) BETWEEN 3 AND 254
                    AND pending_email <> email
                  )
                ) NOT VALID,
              ADD CONSTRAINT ck_users_email_change_state
                CHECK (
                  (
                    pending_email IS NULL
                    AND email_change_token_hash IS NULL
                    AND email_change_requested_at IS NULL
                    AND email_change_sent_at IS NULL
                    AND email_change_notice_sent_at IS NULL
                    AND email_change_request_tv IS NULL
                  )
                  OR
                  (
                    pending_email IS NOT NULL
                    AND email_change_requested_at IS NOT NULL
                    AND email_change_request_tv IS NOT NULL
                    AND email_change_request_tv >= 0
                    AND (email_change_token_hash IS NULL) = (email_change_sent_at IS NULL)
                    AND (email_change_token_hash IS NULL OR email_change_token_hash ~ '^[0-9a-f]{64}$')
                  )
                ) NOT VALID;

            ALTER TABLE users VALIDATE CONSTRAINT ck_users_deactivated_at;
            ALTER TABLE users VALIDATE CONSTRAINT ck_users_pending_email_valid;
            ALTER TABLE users VALIDATE CONSTRAINT ck_users_email_change_state;

            CREATE UNIQUE INDEX uq_users_email_change_token_hash
              ON users (email_change_token_hash)
              WHERE email_change_token_hash IS NOT NULL;

            CREATE INDEX ix_users_email_change_unsent
              ON users (email_change_requested_at ASC)
              WHERE pending_email IS NOT NULL
                AND (email_change_sent_at IS NULL OR email_change_notice_sent_at IS NULL);

            -- 3. Allow append-only ownership re-establishment audits on confirmed email changes
            ALTER TABLE account_verification_audits
              DROP CONSTRAINT uq_account_verification_audits_target_kind;

            CREATE UNIQUE INDEX uq_account_verification_audits_account_once
              ON account_verification_audits (target_user_id)
              WHERE event_kind = 'account_verified';

            CREATE INDEX ix_account_verification_audits_target_time
              ON account_verification_audits (target_user_id, verified_at DESC, id DESC);

            ALTER TABLE account_verification_audits
              DROP CONSTRAINT ck_account_verification_audits_source,
              DROP CONSTRAINT ck_account_verification_audits_method_source;

            ALTER TABLE account_verification_audits
              ADD CONSTRAINT ck_account_verification_audits_source
                CHECK (source IN ('verify_email', 'establish_email_ownership', 'admin_manual', 'email_change')) NOT VALID,
              ADD CONSTRAINT ck_account_verification_audits_method_source CHECK (
                (method = 'admin_manual'
                  AND event_kind = 'account_verified'
                  AND source = 'admin_manual'
                  AND actor_user_id IS NOT NULL
                  AND actor_user_id <> target_user_id)
                OR
                (method = 'email_link'
                  AND source = 'verify_email'
                  AND event_kind IN ('account_verified', 'ownership_established')
                  AND actor_user_id IS NULL
                  AND reason IS NULL)
                OR
                (method = 'email_link'
                  AND source IN ('establish_email_ownership', 'email_change')
                  AND event_kind = 'ownership_established'
                  AND actor_user_id IS NOT NULL
                  AND actor_user_id = target_user_id
                  AND reason IS NULL)
              ) NOT VALID;

            ALTER TABLE account_verification_audits VALIDATE CONSTRAINT ck_account_verification_audits_source;
            ALTER TABLE account_verification_audits VALIDATE CONSTRAINT ck_account_verification_audits_method_source;
        "#).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
SET LOCAL lock_timeout = '5s';

ALTER TABLE account_verification_audits
  DROP CONSTRAINT IF EXISTS ck_account_verification_audits_method_source,
  DROP CONSTRAINT IF EXISTS ck_account_verification_audits_source;

ALTER TABLE account_verification_audits
  ADD CONSTRAINT ck_account_verification_audits_source
    CHECK (source IN ('verify_email', 'establish_email_ownership', 'admin_manual')) NOT VALID,
  ADD CONSTRAINT ck_account_verification_audits_method_source CHECK (
    (method = 'admin_manual'
      AND event_kind = 'account_verified'
      AND source = 'admin_manual'
      AND actor_user_id IS NOT NULL
      AND actor_user_id <> target_user_id)
    OR
    (method = 'email_link'
      AND source = 'verify_email'
      AND event_kind IN ('account_verified', 'ownership_established')
      AND actor_user_id IS NULL
      AND reason IS NULL)
    OR
    (method = 'email_link'
      AND source = 'establish_email_ownership'
      AND event_kind = 'ownership_established'
      AND actor_user_id IS NOT NULL
      AND actor_user_id = target_user_id
      AND reason IS NULL)
  ) NOT VALID;

ALTER TABLE account_verification_audits VALIDATE CONSTRAINT ck_account_verification_audits_source;
ALTER TABLE account_verification_audits VALIDATE CONSTRAINT ck_account_verification_audits_method_source;

DROP INDEX IF EXISTS ix_account_verification_audits_target_time;
DROP INDEX IF EXISTS uq_account_verification_audits_account_once;
ALTER TABLE account_verification_audits
  ADD CONSTRAINT uq_account_verification_audits_target_kind UNIQUE (target_user_id, event_kind);

DROP INDEX IF EXISTS ix_users_email_change_unsent;
DROP INDEX IF EXISTS uq_users_email_change_token_hash;

ALTER TABLE users
  DROP CONSTRAINT IF EXISTS ck_users_email_change_state,
  DROP CONSTRAINT IF EXISTS ck_users_pending_email_valid,
  DROP CONSTRAINT IF EXISTS ck_users_deactivated_at,
  DROP CONSTRAINT IF EXISTS ck_users_counters,
  DROP CONSTRAINT IF EXISTS ck_users_status_reason,
  DROP CONSTRAINT IF EXISTS ck_users_status;

ALTER TABLE users
  ADD CONSTRAINT ck_users_status CHECK (status IN ('active', 'suspended')) NOT VALID,
  ADD CONSTRAINT ck_users_status_reason CHECK (status = 'active' OR status_reason IS NOT NULL) NOT VALID,
  ADD CONSTRAINT ck_users_counters CHECK (
    token_version >= 0
    AND failed_login_attempts >= 0
    AND email_verification_generation >= 0
    AND password_reset_generation >= 0
  ) NOT VALID;

ALTER TABLE users VALIDATE CONSTRAINT ck_users_status;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_status_reason;
ALTER TABLE users VALIDATE CONSTRAINT ck_users_counters;

ALTER TABLE users
  DROP COLUMN IF EXISTS deactivated_at,
  DROP COLUMN IF EXISTS email_change_generation,
  DROP COLUMN IF EXISTS email_change_request_tv,
  DROP COLUMN IF EXISTS email_change_notice_sent_at,
  DROP COLUMN IF EXISTS email_change_sent_at,
  DROP COLUMN IF EXISTS email_change_requested_at,
  DROP COLUMN IF EXISTS email_change_token_hash,
  DROP COLUMN IF EXISTS pending_email;
",
            )
            .await
            .map(|_| ())
    }
}
