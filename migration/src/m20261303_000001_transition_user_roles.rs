//! Transition user roles: migrate `users.role = 'speaker'` to `'user'`, increment `token_version`,
//! and update `ck_users_role` constraint to `('user', 'admin')` (design 6.3, 16.3.3 M3, 19.2.2).

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
UPDATE users SET role = 'user', token_version = token_version + 1, updated_at = now()
 WHERE role = 'speaker';

ALTER TABLE users DROP CONSTRAINT ck_users_role,
  ADD CONSTRAINT ck_users_role CHECK (role IN ('user','admin'));
",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r"
ALTER TABLE users DROP CONSTRAINT ck_users_role,
  ADD CONSTRAINT ck_users_role CHECK (role IN ('user','speaker','admin'));
",
            )
            .await?;
        Ok(())
    }
}
