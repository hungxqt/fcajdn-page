use async_trait::async_trait;
use loco_rs::{auth::jwt, hash, prelude::*};
use sea_orm::{ActiveValue::Set, DatabaseTransaction, QueryOrder, QuerySelect};
use serde::Deserialize;
use serde_json::{json, Map};
use uuid::Uuid;

pub use super::_entities::users::{self, ActiveModel, Entity, Model};
use crate::{
    authz::{AccountStatus, Actor, Role},
    errors::AppError,
    extractors::valid_json::{normalized_email, single_line},
};

/// Password bounds (design 7.6). Constants rather than settings: `validator` attributes need
/// literals, and the design's `password_min_length`/`password_max_length` keys would be dead.
pub const PASSWORD_MIN_LENGTH: u64 = 12;
pub const PASSWORD_MAX_LENGTH: u64 = 128;

/// Display-name bounds (design 6.3).
pub const NAME_MIN_LENGTH: u64 = 2;
pub const NAME_MAX_LENGTH: u64 = 100;
pub const HEADLINE_MAX_LENGTH: u64 = 160;
pub const DEFAULT_SPEAKER_BIO_MAX_LENGTH: u64 = 2000;
pub const PROFILE_URL_MAX_LENGTH: u64 = 512;

/// Purpose of the `email_verification_token` challenge on `users` (design 6.15, 7.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerificationPurpose {
    AccountVerification,
    EmailOwnership,
}

impl VerificationPurpose {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AccountVerification => "account_verification",
            Self::EmailOwnership => "email_ownership",
        }
    }
}

/// Body of `POST /api/v1/auth/register`. No `Debug` derive: it holds a password.
#[derive(Deserialize, Validate)]
pub struct RegisterParams {
    #[serde(deserialize_with = "normalized_email")]
    #[validate(email(message = "Email không hợp lệ."), length(max = 254))]
    pub email: String,
    #[validate(length(min = 12, max = 128, message = "Mật khẩu phải từ 12 đến 128 ký tự."))]
    pub password: String,
    #[serde(deserialize_with = "single_line")]
    #[validate(length(min = 2, max = 100, message = "Tên phải từ 2 đến 100 ký tự."))]
    pub name: String,
    /// Explicit opt-in (Q27). Accepted, validated and stored as an enabled
    /// `event_published` preference when true (no row when false).
    #[serde(default)]
    pub subscribe_event_announcements: bool,
}

fn non_blank(value: &str) -> Result<(), validator::ValidationError> {
    if value.trim().is_empty() {
        let mut e = validator::ValidationError::new("length");
        e.message = Some("Value cannot be blank.".into());
        return Err(e);
    }
    Ok(())
}

/// Rules applied by `before_save` to the values being written. Unset or unchanged columns are
/// skipped, so partial updates are safe.
#[derive(Debug, Validate)]
pub struct Validator {
    #[validate(length(
        min = 2,
        max = 100,
        message = "Name must be between 2 and 100 characters long."
    ))]
    pub name: Option<String>,
    #[validate(email(message = "invalid email"))]
    pub email: Option<String>,
    #[validate(
        length(
            min = 1,
            max = 160,
            message = "Headline must be between 1 and 160 characters long."
        ),
        custom(function = "non_blank")
    )]
    pub headline: Option<String>,
    #[validate(
        length(
            min = 1,
            max = 2000,
            message = "Default speaker bio must be between 1 and 2000 characters long."
        ),
        custom(function = "non_blank")
    )]
    pub default_speaker_bio: Option<String>,
    #[validate(
        length(max = 512, message = "GitHub URL must be at most 512 characters long."),
        url(message = "GitHub URL must be a valid URL."),
        custom(function = "crate::extractors::valid_json::https_required")
    )]
    pub github_url: Option<String>,
    #[validate(
        length(
            max = 512,
            message = "LinkedIn URL must be at most 512 characters long."
        ),
        url(message = "LinkedIn URL must be a valid URL."),
        custom(function = "crate::extractors::valid_json::https_required")
    )]
    pub linkedin_url: Option<String>,
    #[validate(
        length(
            max = 512,
            message = "Website URL must be at most 512 characters long."
        ),
        url(message = "Website URL must be a valid URL."),
        custom(function = "crate::extractors::valid_json::https_required")
    )]
    pub website_url: Option<String>,
}

impl Validatable for ActiveModel {
    fn validator(&self) -> Box<dyn Validate> {
        Box::new(Validator {
            name: self.name.is_set().then(|| self.name.as_ref().clone()),
            email: self.email.is_set().then(|| self.email.as_ref().clone()),
            headline: self
                .headline
                .is_set()
                .then(|| self.headline.as_ref().clone())
                .flatten(),
            default_speaker_bio: self
                .default_speaker_bio
                .is_set()
                .then(|| self.default_speaker_bio.as_ref().clone())
                .flatten(),
            github_url: self
                .github_url
                .is_set()
                .then(|| self.github_url.as_ref().clone())
                .flatten(),
            linkedin_url: self
                .linkedin_url
                .is_set()
                .then(|| self.linkedin_url.as_ref().clone())
                .flatten(),
            website_url: self
                .website_url
                .is_set()
                .then(|| self.website_url.as_ref().clone())
                .flatten(),
        })
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for super::_entities::users::ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        self.validate()?;
        let mut this = self;
        if insert {
            this.pid = ActiveValue::Set(Uuid::new_v4());
            this.api_key = ActiveValue::Set(format!("lo-{}", Uuid::new_v4()));
        } else {
            // V3: neither Loco's schema DSL nor SeaORM maintains `updated_at` on update
            // (`created_at`/`updated_at` only get `DEFAULT CURRENT_TIMESTAMP`; there is no
            // trigger), so every ActiveModel update stamps it here. Raw SQL and `update_many`
            // statements on `users` set `updated_at = now()` themselves.
            this.updated_at = ActiveValue::Set(chrono::Utc::now().into());
        }
        Ok(this)
    }
}

#[async_trait]
impl Authenticable for Model {
    async fn find_by_api_key(db: &DatabaseConnection, api_key: &str) -> ModelResult<Self> {
        Self::find_by_api_key(db, api_key).await
    }

    async fn find_by_claims_key(db: &DatabaseConnection, claims_key: &str) -> ModelResult<Self> {
        Self::find_by_pid(db, claims_key).await
    }
}

impl Model {
    /// Finds a user by an already normalized (trimmed, lowercase) email.
    ///
    /// # Errors
    ///
    /// `EntityNotFound` when there is no such user, or a DB error.
    pub async fn find_by_email<C: ConnectionTrait>(db: &C, email: &str) -> ModelResult<Self> {
        users::Entity::find()
            .filter(users::Column::Email.eq(email))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// Finds a user by public id.
    ///
    /// # Errors
    ///
    /// `EntityNotFound` when the pid is not a UUID or no user has it, or a DB error.
    pub async fn find_by_pid<C: ConnectionTrait>(db: &C, pid: &str) -> ModelResult<Self> {
        let Ok(pid) = Uuid::parse_str(pid) else {
            return Err(ModelError::EntityNotFound);
        };
        users::Entity::find()
            .filter(users::Column::Pid.eq(pid))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// Finds a user by API key (required by `Authenticable`; unused by the MVP API).
    ///
    /// # Errors
    ///
    /// `EntityNotFound` when there is no such user, or a DB error.
    pub async fn find_by_api_key<C: ConnectionTrait>(db: &C, api_key: &str) -> ModelResult<Self> {
        users::Entity::find()
            .filter(users::Column::ApiKey.eq(api_key))
            .one(db)
            .await?
            .ok_or(ModelError::EntityNotFound)
    }

    /// `SELECT ... FOR UPDATE` on the user row (design 5.6).
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_id_for_update(
        tx: &DatabaseTransaction,
        id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find_by_id(id)
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// `SELECT ... FOR NO KEY UPDATE` on the user row: serializes concurrent writers updating
    /// non-key columns (e.g. `default_speaker_bio`) without conflicting with `FOR KEY SHARE`
    /// foreign-key checks from child inserts (avoiding `40P01` lock-upgrade deadlocks).
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_id_for_no_key_update(
        tx: &DatabaseTransaction,
        id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find_by_id(id)
            .lock(sea_orm::sea_query::LockType::NoKeyUpdate)
            .one(tx)
            .await?)
    }

    /// `SELECT ... FOR SHARE` on the user row: blocks a concurrent role/status change until this
    /// transaction ends, without blocking other `FOR SHARE` readers (design 7.10.1).
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_id_for_share(
        tx: &DatabaseTransaction,
        id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find_by_id(id).lock_shared().one(tx).await?)
    }

    /// `SELECT ... FOR SHARE` on several user rows: ids are de-duplicated and locked in ascending
    /// id order (design 5.6), so two transactions never take them in opposite order. Missing ids
    /// are simply absent from the result.
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_ids_for_share(
        tx: &DatabaseTransaction,
        ids: &[i64],
    ) -> ModelResult<Vec<Self>> {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        Ok(users::Entity::find()
            .filter(users::Column::Id.is_in(ids))
            .order_by_asc(users::Column::Id)
            .lock_shared()
            .all(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by public id. `None` when no user has this pid. Parsing a path id
    /// into a `Uuid` (malformed -> `NotFound`) is the caller's job.
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_pid_for_update(
        tx: &DatabaseTransaction,
        pid: Uuid,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find()
            .filter(users::Column::Pid.eq(pid))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// `SELECT ... FOR UPDATE` by normalized email.
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn find_by_email_for_update(
        tx: &DatabaseTransaction,
        email: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find()
            .filter(users::Column::Email.eq(email))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Finds the user holding this SHA-256 hex of an email verification token.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_verification_token_hash<C: ConnectionTrait>(
        db: &C,
        hash: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find()
            .filter(users::Column::EmailVerificationToken.eq(hash))
            .one(db)
            .await?)
    }

    /// Finds the user holding this SHA-256 hex of a password reset token.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_reset_token_hash<C: ConnectionTrait>(
        db: &C,
        hash: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find()
            .filter(users::Column::ResetToken.eq(hash))
            .one(db)
            .await?)
    }

    /// Finds the user holding this SHA-256 hex of an email change token.
    ///
    /// # Errors
    ///
    /// A DB error.
    pub async fn find_by_email_change_token_hash<C: ConnectionTrait>(
        db: &C,
        hash: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find()
            .filter(users::Column::EmailChangeTokenHash.eq(hash))
            .one(db)
            .await?)
    }

    /// Look up a user by their hashed MFA login challenge token.
    ///
    /// # Errors
    /// Returns a database error if the query fails.
    pub async fn find_by_mfa_challenge_hash(
        db: &impl sea_orm::ConnectionTrait,
        hash: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find()
            .filter(users::Column::MfaChallengeTokenHash.eq(hash))
            .one(db)
            .await?)
    }

    /// Lock a user row `FOR UPDATE` by their hashed MFA login challenge token.
    ///
    /// # Errors
    /// Returns a database error if the query fails.
    pub async fn find_by_mfa_challenge_hash_for_update(
        tx: &DatabaseTransaction,
        hash: &str,
    ) -> ModelResult<Option<Self>> {
        Ok(users::Entity::find()
            .filter(users::Column::MfaChallengeTokenHash.eq(hash))
            .lock_exclusive()
            .one(tx)
            .await?)
    }

    /// Clear both fields of the active MFA challenge pair to satisfy `ck_users_mfa_challenge_pair`.
    pub fn clear_mfa_challenge(am: &mut ActiveModel) {
        am.mfa_challenge_token_hash = sea_orm::ActiveValue::Set(None);
        am.mfa_challenge_expires_at = sea_orm::ActiveValue::Set(None);
    }

    /// Lock every active `Admin` row plus `self_id` in ascending `id` order `FOR UPDATE` (`V52`).
    ///
    /// # Errors
    ///
    /// A DB error, including `55P03` when `lock_timeout` expires.
    pub async fn lock_active_admins_and_self_for_update(
        tx: &DatabaseTransaction,
        self_id: i64,
    ) -> ModelResult<Vec<Self>> {
        use sea_orm::Condition;
        Ok(users::Entity::find()
            .filter(
                Condition::any()
                    .add(
                        Condition::all()
                            .add(users::Column::Role.eq(Role::Admin.as_str()))
                            .add(users::Column::Status.eq(AccountStatus::Active.as_str())),
                    )
                    .add(users::Column::Id.eq(self_id)),
            )
            .order_by_asc(users::Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?)
    }

    /// Clear all in-flight email-change challenge fields on an `ActiveModel` and advance
    /// `email_change_generation` to satisfy `ck_users_email_change_state`.
    pub fn clear_email_change_challenge(am: &mut ActiveModel, next_generation: i32) {
        am.pending_email = Set(None);
        am.email_change_token_hash = Set(None);
        am.email_change_requested_at = Set(None);
        am.email_change_sent_at = Set(None);
        am.email_change_notice_sent_at = Set(None);
        am.email_change_request_tv = Set(None);
        am.email_change_generation = Set(next_generation);
    }

    /// Expiry timestamp for an active pending email-change challenge, or `None` when absent or
    /// already expired relative to `ttl_hours`.
    #[must_use]
    pub fn active_pending_email_change_expiry(
        &self,
        ttl_hours: i64,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Option<chrono::DateTime<chrono::FixedOffset>> {
        self.pending_email.as_ref()?;
        let basis = self
            .email_change_sent_at
            .or(self.email_change_requested_at)?;
        let expires_at = basis + chrono::Duration::hours(ttl_hours);
        if expires_at.to_utc() <= now {
            None
        } else {
            Some(expires_at)
        }
    }

    /// Verifies whether the provided plain password matches the stored Argon2id hash.
    #[must_use]
    pub fn verify_password(&self, password: &str) -> bool {
        hash::verify_password(password, &self.password)
    }

    /// # Errors
    ///
    /// `Internal` when the stored role is not a known value.
    pub fn role(&self) -> Result<Role, AppError> {
        self.role.parse()
    }

    /// # Errors
    ///
    /// `Internal` when the stored status is not a known value.
    pub fn account_status(&self) -> Result<AccountStatus, AppError> {
        self.status.parse()
    }

    /// # Errors
    ///
    /// `Internal` when the stored role or status is not a known value.
    pub fn to_actor(&self) -> Result<Actor, AppError> {
        Ok(Actor {
            id: self.id,
            pid: self.pid,
            role: self.role()?,
            status: self.account_status()?,
        })
    }

    /// Creates a JWT carrying `pid`, `exp` and the revocation counter `tv` (design 7.3).
    ///
    /// # Errors
    ///
    /// When the JWT secret is invalid or the claims cannot be encoded.
    pub fn generate_jwt(&self, secret: &str, expiration: u64) -> ModelResult<String> {
        let mut claims = Map::new();
        claims.insert("tv".to_string(), json!(self.token_version));
        jwt::JWT::new(secret)
            .generate_token(expiration, self.pid.to_string(), claims)
            .map_err(ModelError::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn am_with_profile() -> ActiveModel {
        ActiveModel {
            headline: Set(Some("Rust Engineer".to_string())),
            default_speaker_bio: Set(Some("Builds async systems.".to_string())),
            github_url: Set(Some("https://github.com/rust-lang".to_string())),
            linkedin_url: Set(Some("https://www.linkedin.com/in/rustacean".to_string())),
            website_url: Set(Some("https://example.com".to_string())),
            ..Default::default()
        }
    }

    #[test]
    fn speaker_profile_validator_accepts_valid_and_none_values() {
        assert!(am_with_profile().validate().is_ok());

        let cleared = ActiveModel {
            headline: Set(None),
            default_speaker_bio: Set(None),
            github_url: Set(None),
            linkedin_url: Set(None),
            website_url: Set(None),
            ..Default::default()
        };
        assert!(cleared.validate().is_ok());
    }

    #[test]
    fn speaker_profile_validator_enforces_lengths_and_https_urls() {
        let mut am = am_with_profile();
        am.headline = Set(Some("x".repeat(161)));
        assert!(am.validate().is_err());

        let mut am = am_with_profile();
        am.headline = Set(Some("   ".to_string()));
        assert!(am.validate().is_err());

        let mut am = am_with_profile();
        am.default_speaker_bio = Set(Some("x".repeat(2001)));
        assert!(am.validate().is_err());

        let mut am = am_with_profile();
        am.github_url = Set(Some("http://github.com/rust-lang".to_string()));
        assert!(am.validate().is_err());

        let mut am = am_with_profile();
        am.linkedin_url = Set(Some("javascript:alert(1)".to_string()));
        assert!(am.validate().is_err());

        let mut am = am_with_profile();
        am.website_url = Set(Some(format!("https://example.com/{}", "a".repeat(500))));
        assert!(am.validate().is_err());
    }
}
