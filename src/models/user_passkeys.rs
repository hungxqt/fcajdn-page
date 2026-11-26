use chrono::Utc;
use sea_orm::{
    entity::prelude::*, ActiveValue::Set, ConnectionTrait, DbBackend, EntityTrait, QueryFilter,
    QueryOrder, Statement,
};

pub use super::_entities::user_passkeys::{ActiveModel, Column, Entity, Model};
pub type UserPasskeys = Entity;

pub const MAX_PASSKEYS_PER_USER: usize = 20;

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = Set(Utc::now().into());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

impl Model {
    /// List active (non-revoked) passkeys for `user_id`, newest first.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn list_active_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> Result<Vec<Self>, DbErr> {
        Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::RevokedAt.is_null())
            .order_by_desc(Column::CreatedAt)
            .order_by_desc(Column::Id)
            .all(db)
            .await
    }

    /// Count active (non-revoked) passkeys for `user_id`.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn count_active_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> Result<usize, DbErr> {
        let count = Entity::find()
            .filter(Column::UserId.eq(user_id))
            .filter(Column::RevokedAt.is_null())
            .count(db)
            .await?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    /// Find an active passkey by raw WebAuthn credential ID bytes.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn find_active_by_credential_id<C: ConnectionTrait>(
        db: &C,
        credential_id: &[u8],
    ) -> Result<Option<Self>, DbErr> {
        Entity::find()
            .filter(Column::CredentialId.eq(credential_id.to_vec()))
            .filter(Column::RevokedAt.is_null())
            .one(db)
            .await
    }

    /// Revoke every active passkey for `user_id` (used on account deactivation).
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn revoke_all_for_user<C: ConnectionTrait>(
        db: &C,
        user_id: i64,
    ) -> Result<u64, DbErr> {
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE user_passkeys \
                 SET revoked_at = now(), updated_at = now() \
                 WHERE user_id = $1 AND revoked_at IS NULL",
                [user_id.into()],
            ))
            .await?;
        Ok(res.rows_affected())
    }

    /// Map known AAGUIDs to user-friendly authenticator provider labels (server-side per WebAuthn guidance).
    #[must_use]
    pub fn provider_name(&self) -> Option<&'static str> {
        let uuid_str = self.aaguid?.to_string();
        match uuid_str.as_str() {
            "ea9b8d66-4d01-1d21-3ce4-b6b48cb575d4" => Some("Google Password Manager"),
            "fbfc3007-154e-4ecc-8c0b-6e020557d7bd" => Some("iCloud Keychain"),
            "dd4be289-e8a0-4050-a91f-b7a2a8981b44" | "adce0002-35bc-c60a-648b-0b25f1f05503" => {
                Some("Chrome Profile Passkey")
            }
            "9ddd1817-af5a-4672-a2b9-3e3dd95000a9" => Some("Windows Hello"),
            "08987058-cadc-4b81-b6e1-30de50dcbe96" | "6028b017-b1d4-4c02-b4b3-afcdafc96bb2" => {
                Some("Windows Hello Authenticator")
            }
            "bada5566-a7aa-401f-bd96-45619a55120d" => Some("1Password"),
            "d548826e-79b4-db40-a3d8-11116f7e8349" => Some("Bitwarden"),
            "2fc0579f-8113-47ea-b116-bb5a8db9202a" => Some("YubiKey 5 Series"),
            "f8a011f3-8c0a-4d15-8006-17111f9edc7f" => Some("YubiKey Bio"),
            "00000000-0000-0000-0000-000000000000" => Some("Synced Passkey"),
            _ => None,
        }
    }
}

impl ActiveModel {}
impl Entity {}
