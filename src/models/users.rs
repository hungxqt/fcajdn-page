use async_trait::async_trait;
use loco_rs::{hash, prelude::*};
use sea_orm::{ActiveValue::Set, DatabaseTransaction, QueryOrder, QuerySelect};
use serde::Deserialize;
use serde_json::{json, Map};
use uuid::Uuid;

use super::profile_links::ProfilePlatform;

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
pub const MEMBER_BIO_MAX_LENGTH: usize = 1000;
pub const MEMBER_INTEREST_TAGS_MAX: usize = 10;
pub const MEMBER_EXPERTISE_TAGS_MAX: usize = 8;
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

/// `users.occupation_status` allowlist (`ck_users_occupation_status`).
pub const OCCUPATION_STATUSES: [&str; 2] = ["student", "working"];
/// `users.cloud_experience_band` allowlist (`ck_users_cloud_experience_band`).
pub const CLOUD_EXPERIENCE_BANDS: [&str; 4] = ["lt_1", "1_3", "3_5", "gt_5"];
pub use super::profile_links::PROFILE_LINK_MAX_LENGTH;
/// Maximum length of `school_name`, `job_title` and `company_name` (`VARCHAR(200)`).
pub const PROFILE_TEXT_MAX_LENGTH: usize = 200;

/// The profile columns of `users` as borrowed values. Columns are nullable in the database and
/// validated here only, so signup, fixtures and tests keep working with an empty profile.
#[derive(Debug, Clone, Copy, Default)]
pub struct ProfileFields<'a> {
    pub occupation_status: Option<&'a str>,
    pub school_name: Option<&'a str>,
    pub cloud_experience_band: Option<&'a str>,
    pub job_title: Option<&'a str>,
    pub company_name: Option<&'a str>,
    pub linkedin_url: Option<&'a str>,
    pub facebook_url: Option<&'a str>,
}

/// One broken profile rule. `code` is `required`, `invalid`, `invalid_url` or `too_long`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProfileViolation {
    pub field: &'static str,
    pub code: &'static str,
}

fn present(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

fn check_text(
    out: &mut Vec<ProfileViolation>,
    field: &'static str,
    value: Option<&str>,
    required: bool,
) {
    match present(value) {
        None if required => out.push(ProfileViolation {
            field,
            code: "required",
        }),
        Some(v) if v.chars().count() > PROFILE_TEXT_MAX_LENGTH => out.push(ProfileViolation {
            field,
            code: "too_long",
        }),
        _ => {}
    }
}

fn check_link(out: &mut Vec<ProfileViolation>, platform: ProfilePlatform, value: Option<&str>) {
    let code = match platform.normalize(value.unwrap_or_default()) {
        Ok(Some(_)) => return,
        Ok(None) => "required",
        Err(error) => error.code(),
    };
    out.push(ProfileViolation {
        field: platform.field(),
        code,
    });
}

fn patch_link(platform: ProfilePlatform, value: Option<&str>) -> Result<Option<String>, AppError> {
    platform
        .normalize(value.unwrap_or_default())
        .map_err(|error| {
            profile_violations_error(&[ProfileViolation {
                field: platform.field(),
                code: error.code(),
            }])
        })
}

/// Validate the applicant profile (plan 2.9): `occupation_status` and `cloud_experience_band`
/// are always required, `school_name` for students, `job_title` for working people, both links
/// are required personal profile URLs of at most 512 characters, `company_name` is optional.
#[must_use]
pub fn validate_profile(profile: &ProfileFields<'_>) -> Vec<ProfileViolation> {
    let mut out = Vec::new();
    let occupation = present(profile.occupation_status);
    match occupation {
        None => out.push(ProfileViolation {
            field: "occupation_status",
            code: "required",
        }),
        Some(v) if !OCCUPATION_STATUSES.contains(&v) => out.push(ProfileViolation {
            field: "occupation_status",
            code: "invalid",
        }),
        Some(_) => {}
    }
    match present(profile.cloud_experience_band) {
        None => out.push(ProfileViolation {
            field: "cloud_experience_band",
            code: "required",
        }),
        Some(v) if !CLOUD_EXPERIENCE_BANDS.contains(&v) => out.push(ProfileViolation {
            field: "cloud_experience_band",
            code: "invalid",
        }),
        Some(_) => {}
    }
    check_text(
        &mut out,
        "school_name",
        profile.school_name,
        occupation == Some("student"),
    );
    check_text(
        &mut out,
        "job_title",
        profile.job_title,
        occupation == Some("working"),
    );
    check_text(&mut out, "company_name", profile.company_name, false);
    check_link(&mut out, ProfilePlatform::LinkedIn, profile.linkedin_url);
    check_link(&mut out, ProfilePlatform::Facebook, profile.facebook_url);
    out
}

/// Unique fields that must be added or fixed to complete the applicant profile.
#[must_use]
pub fn missing_profile_fields(violations: &[ProfileViolation]) -> Vec<&'static str> {
    let mut fields = Vec::new();
    for violation in violations {
        if !fields.contains(&violation.field) {
            fields.push(violation.field);
        }
    }
    fields
}
/// A partial update of the profile columns (`PATCH /api/v1/me`). Each slot is `None` when the
/// field was absent (unchanged), `Some(None)` for `null` and `Some(Some(text))` for a value; `null`,
/// an empty string and whitespace all clear the column. Completeness is not checked here (the
/// gate on `API-17`/`API-21` does that), only the shape of the values that were sent.
#[derive(Debug, Default, Clone)]
pub struct ProfilePatch {
    pub occupation_status: Option<Option<String>>,
    pub school_name: Option<Option<String>>,
    pub cloud_experience_band: Option<Option<String>>,
    pub job_title: Option<Option<String>>,
    pub company_name: Option<Option<String>>,
    pub linkedin_url: Option<Option<String>>,
    pub facebook_url: Option<Option<String>>,
}

/// Trimmed value to store: empty becomes `None` (NULL).
fn cleaned(slot: &Option<String>) -> Option<String> {
    slot.as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

impl ProfilePatch {
    /// `true` when no profile field was sent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.occupation_status.is_none()
            && self.school_name.is_none()
            && self.cloud_experience_band.is_none()
            && self.job_title.is_none()
            && self.company_name.is_none()
            && self.linkedin_url.is_none()
            && self.facebook_url.is_none()
    }

    fn pick<'a>(slot: &'a Option<Option<String>>, current: &'a Option<String>) -> Option<&'a str> {
        match slot {
            Some(sent) => sent.as_deref(),
            None => current.as_deref(),
        }
    }

    /// Rule violations of the fields that were sent, judged against the profile the user would
    /// have after the patch. `required` is never reported here (clearing is allowed).
    #[must_use]
    pub fn violations(&self, user: &Model) -> Vec<ProfileViolation> {
        let merged = ProfileFields {
            occupation_status: Self::pick(&self.occupation_status, &user.occupation_status),
            school_name: Self::pick(&self.school_name, &user.school_name),
            cloud_experience_band: Self::pick(
                &self.cloud_experience_band,
                &user.cloud_experience_band,
            ),
            job_title: Self::pick(&self.job_title, &user.job_title),
            company_name: Self::pick(&self.company_name, &user.company_name),
            linkedin_url: Self::pick(&self.linkedin_url, &user.linkedin_url),
            facebook_url: Self::pick(&self.facebook_url, &user.facebook_url),
        };
        let sent = |field: &str| match field {
            "occupation_status" => self.occupation_status.is_some(),
            "school_name" => self.school_name.is_some(),
            "cloud_experience_band" => self.cloud_experience_band.is_some(),
            "job_title" => self.job_title.is_some(),
            "company_name" => self.company_name.is_some(),
            "linkedin_url" => self.linkedin_url.is_some(),
            "facebook_url" => self.facebook_url.is_some(),
            _ => false,
        };
        validate_profile(&merged)
            .into_iter()
            .filter(|v| v.code != "required" && sent(v.field))
            .collect()
    }

    /// Write the sent fields (trimmed; empty clears) into `am`.
    ///
    /// # Errors
    ///
    /// Returns field validation errors if a supplied profile link is invalid.
    pub fn apply(&self, am: &mut ActiveModel) -> Result<(), AppError> {
        let linkedin = self
            .linkedin_url
            .as_ref()
            .map(|value| patch_link(ProfilePlatform::LinkedIn, value.as_deref()))
            .transpose()?;
        let facebook = self
            .facebook_url
            .as_ref()
            .map(|value| patch_link(ProfilePlatform::Facebook, value.as_deref()))
            .transpose()?;
        if let Some(v) = &self.occupation_status {
            am.occupation_status = Set(cleaned(v));
        }
        if let Some(v) = &self.school_name {
            am.school_name = Set(cleaned(v));
        }
        if let Some(v) = &self.cloud_experience_band {
            am.cloud_experience_band = Set(cleaned(v));
        }
        if let Some(v) = &self.job_title {
            am.job_title = Set(cleaned(v));
        }
        if let Some(v) = &self.company_name {
            am.company_name = Set(cleaned(v));
        }
        if let Some(value) = linkedin {
            am.linkedin_url = Set(value);
        }
        if let Some(value) = facebook {
            am.facebook_url = Set(value);
        }
        Ok(())
    }
}

fn violation_message(v: &ProfileViolation) -> &'static str {
    match (v.code, v.field) {
        ("invalid", "occupation_status") => "The status must be student or working.",
        ("invalid", _) => "The value is invalid.",
        ("invalid_url", "linkedin_url") => ProfilePlatform::LinkedIn.invalid_message(),
        ("invalid_url", "facebook_url") => ProfilePlatform::Facebook.invalid_message(),
        ("too_long", "linkedin_url" | "facebook_url") => "The link must not exceed 512 characters.",
        ("too_long", _) => "The value must not exceed 200 characters.",
        _ => "This field is required.",
    }
}

/// `400 validation_failed` carrying every violation, grouped by field.
#[must_use]
pub fn profile_violations_error(violations: &[ProfileViolation]) -> AppError {
    let mut fields = Map::new();
    for v in violations {
        let entry = fields
            .entry(v.field.to_string())
            .or_insert_with(|| json!([]));
        if let Some(list) = entry.as_array_mut() {
            list.push(json!({ "code": v.code, "message": violation_message(v) }));
        }
    }
    AppError::ValidationFailed(serde_json::Value::Object(fields))
}

/// Body of `POST /api/v1/auth/register`. No `Debug` derive: it holds a password.
#[derive(Deserialize, Validate)]
pub struct RegisterParams {
    #[serde(deserialize_with = "normalized_email")]
    #[validate(email(message = "The email address is invalid."), length(max = 254))]
    pub email: String,
    #[validate(length(
        min = 12,
        max = 128,
        message = "The password must be between 12 and 128 characters."
    ))]
    pub password: String,
    #[serde(deserialize_with = "single_line")]
    #[validate(length(
        min = 2,
        max = 100,
        message = "The name must be between 2 and 100 characters."
    ))]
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
fn validate_linkedin(value: &str) -> Result<(), validator::ValidationError> {
    ProfilePlatform::LinkedIn.validate(value)
}

fn validate_facebook(value: &str) -> Result<(), validator::ValidationError> {
    ProfilePlatform::Facebook.validate(value)
}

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
    #[validate(custom(function = "validate_linkedin"))]
    pub linkedin_url: Option<String>,
    #[validate(custom(function = "validate_facebook"))]
    pub facebook_url: Option<String>,
    #[validate(
        length(
            max = 512,
            message = "Website URL must be at most 512 characters long."
        ),
        url(message = "Website URL must be a valid URL."),
        custom(function = "crate::extractors::valid_json::https_required")
    )]
    pub website_url: Option<String>,
    #[validate(
        length(
            max = 1000,
            message = "Member bio must be at most 1000 characters long."
        ),
        custom(function = "non_blank")
    )]
    pub member_bio: Option<String>,
}

/// Per-section visibility flags for a member's public community profile (`P4-F01`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MemberProfileVisibilityPatch {
    pub show_bio_and_tags: Option<bool>,
    pub show_professional_info: Option<bool>,
    pub show_links: Option<bool>,
    pub show_attendance_history: Option<bool>,
    pub show_speaking_history: Option<bool>,
    pub show_certificates: Option<bool>,
    pub show_badges: Option<bool>,
    pub show_volunteering: Option<bool>,
}

impl MemberProfileVisibilityPatch {
    /// Returns `true` when no section visibility toggle was supplied.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.show_bio_and_tags.is_none()
            && self.show_professional_info.is_none()
            && self.show_links.is_none()
            && self.show_attendance_history.is_none()
            && self.show_speaking_history.is_none()
            && self.show_certificates.is_none()
            && self.show_badges.is_none()
            && self.show_volunteering.is_none()
    }
}

/// Normalized patch payload for `PATCH /api/v1/me/member-profile` (`P4-F01-T03`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MemberProfilePatch {
    pub public_profile_enabled: Option<bool>,
    pub member_bio: Option<Option<String>>,
    pub interest_tags: Option<Vec<String>>,
    pub expertise_tags: Option<Vec<String>>,
    pub visibility: MemberProfileVisibilityPatch,
}

impl MemberProfilePatch {
    /// Returns `true` when the patch carries no changes.
    #[must_use]
    pub const fn is_noop(&self) -> bool {
        self.public_profile_enabled.is_none()
            && self.member_bio.is_none()
            && self.interest_tags.is_none()
            && self.expertise_tags.is_none()
            && self.visibility.is_empty()
    }

    /// Trims/bounds `member_bio` and normalizes `interest_tags` / `expertise_tags`.
    ///
    /// # Errors
    ///
    /// Returns [`AppError::ValidationFailed`] when `member_bio` exceeds
    /// [`MEMBER_BIO_MAX_LENGTH`] characters or tags fail normalization/bounds.
    pub fn normalize(raw: Self) -> Result<Self, AppError> {
        let member_bio = match raw.member_bio {
            None => None,
            Some(None) => Some(None),
            Some(Some(bio)) => {
                let trimmed = bio.trim();
                if trimmed.is_empty() {
                    Some(None)
                } else if trimmed.chars().count() > MEMBER_BIO_MAX_LENGTH {
                    return Err(AppError::validation(
                        "member_bio",
                        "length",
                        "Member bio must be at most 1000 characters long.",
                    ));
                } else {
                    Some(Some(trimmed.to_string()))
                }
            }
        };

        let interest_tags = raw
            .interest_tags
            .map(|tags| {
                crate::models::tags::normalize_tag_list_for_field(
                    tags,
                    MEMBER_INTEREST_TAGS_MAX,
                    "interest_tags",
                )
            })
            .transpose()?;

        let expertise_tags = raw
            .expertise_tags
            .map(|tags| {
                crate::models::tags::normalize_tag_list_for_field(
                    tags,
                    MEMBER_EXPERTISE_TAGS_MAX,
                    "expertise_tags",
                )
            })
            .transpose()?;

        Ok(Self {
            public_profile_enabled: raw.public_profile_enabled,
            member_bio,
            interest_tags,
            expertise_tags,
            visibility: raw.visibility,
        })
    }

    /// Applies this normalized patch onto a user `ActiveModel`.
    pub fn apply_to(&self, am: &mut ActiveModel) {
        if let Some(enabled) = self.public_profile_enabled {
            am.public_profile_enabled = Set(enabled);
        }
        if let Some(bio) = &self.member_bio {
            am.member_bio = Set(bio.clone());
        }
        if let Some(tags) = &self.interest_tags {
            am.interest_tags = Set(tags.clone());
        }
        if let Some(tags) = &self.expertise_tags {
            am.expertise_tags = Set(tags.clone());
        }
        if let Some(v) = self.visibility.show_bio_and_tags {
            am.profile_show_bio_and_tags = Set(v);
        }
        if let Some(v) = self.visibility.show_professional_info {
            am.profile_show_professional_info = Set(v);
        }
        if let Some(v) = self.visibility.show_links {
            am.profile_show_links = Set(v);
        }
        if let Some(v) = self.visibility.show_attendance_history {
            am.profile_show_attendance_history = Set(v);
        }
        if let Some(v) = self.visibility.show_speaking_history {
            am.profile_show_speaking_history = Set(v);
        }
        if let Some(v) = self.visibility.show_certificates {
            am.profile_show_certificates = Set(v);
        }
        if let Some(v) = self.visibility.show_badges {
            am.profile_show_badges = Set(v);
        }
        if let Some(v) = self.visibility.show_volunteering {
            am.profile_show_volunteering = Set(v);
        }
    }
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
            facebook_url: self
                .facebook_url
                .is_set()
                .then(|| self.facebook_url.as_ref().clone())
                .flatten(),
            website_url: self
                .website_url
                .is_set()
                .then(|| self.website_url.as_ref().clone())
                .flatten(),
            member_bio: self
                .member_bio
                .is_set()
                .then(|| self.member_bio.as_ref().clone())
                .flatten(),
        })
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for super::_entities::users::ActiveModel {
    async fn before_save<C>(mut self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        self.validate()?;
        for (platform, link) in [
            (ProfilePlatform::LinkedIn, &mut self.linkedin_url),
            (ProfilePlatform::Facebook, &mut self.facebook_url),
        ] {
            if let Set(Some(value)) = link {
                *link = Set(platform.normalize(value).map_err(|error| {
                    DbErr::Custom(format!("{}: {}", platform.field(), error.code()))
                })?);
            }
        }
        if self.interest_tags.is_set()
            && self.interest_tags.as_ref().len() > MEMBER_INTEREST_TAGS_MAX
        {
            return Err(DbErr::Custom(format!(
                "interest_tags cannot exceed {MEMBER_INTEREST_TAGS_MAX} items"
            )));
        }
        if self.expertise_tags.is_set()
            && self.expertise_tags.as_ref().len() > MEMBER_EXPERTISE_TAGS_MAX
        {
            return Err(DbErr::Custom(format!(
                "expertise_tags cannot exceed {MEMBER_EXPERTISE_TAGS_MAX} items"
            )));
        }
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
    /// The profile columns as borrowed values.
    #[must_use]
    pub fn profile_fields(&self) -> ProfileFields<'_> {
        ProfileFields {
            occupation_status: self.occupation_status.as_deref(),
            school_name: self.school_name.as_deref(),
            cloud_experience_band: self.cloud_experience_band.as_deref(),
            job_title: self.job_title.as_deref(),
            company_name: self.company_name.as_deref(),
            linkedin_url: self.linkedin_url.as_deref(),
            facebook_url: self.facebook_url.as_deref(),
        }
    }

    /// The gate of `API-17` and `API-21`.
    ///
    /// # Errors
    ///
    /// `ProfileIncomplete` listing every field that must be added or fixed.
    pub fn ensure_profile_complete(&self) -> Result<(), AppError> {
        let violations = validate_profile(&self.profile_fields());
        if violations.is_empty() {
            return Ok(());
        }
        Err(AppError::ProfileIncomplete {
            missing_fields: missing_profile_fields(&violations),
        })
    }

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

    /// Clear all fields of the active MFA challenge tuple to satisfy
    /// `ck_users_mfa_challenge_pair` and `ck_users_mfa_challenge_aux_requires_token`.
    pub fn clear_mfa_challenge(am: &mut ActiveModel) {
        am.mfa_challenge_token_hash = sea_orm::ActiveValue::Set(None);
        am.mfa_challenge_expires_at = sea_orm::ActiveValue::Set(None);
        am.mfa_challenge_auth_method = sea_orm::ActiveValue::Set(None);
        am.mfa_challenge_binding_hash = sea_orm::ActiveValue::Set(None);
        am.mfa_challenge_oauth_identity_id = sea_orm::ActiveValue::Set(None);
        am.mfa_challenge_token_version = sea_orm::ActiveValue::Set(None);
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

    /// Returns `true` when the account has a configured local password.
    #[must_use]
    pub const fn has_password(&self) -> bool {
        self.password.is_some()
    }

    /// Verifies whether the provided plain password matches the stored Argon2id hash.
    #[must_use]
    pub fn verify_password(&self, password: &str) -> bool {
        self.password
            .as_deref()
            .is_some_and(|hashed| hash::verify_password(password, hashed))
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

#[cfg(test)]
mod profile_tests {
    use super::*;

    fn student() -> ProfileFields<'static> {
        ProfileFields {
            occupation_status: Some("student"),
            school_name: Some("Đại học Bách Khoa"),
            cloud_experience_band: Some("lt_1"),
            job_title: None,
            company_name: None,
            linkedin_url: Some("https://www.linkedin.com/in/someone"),
            facebook_url: Some("https://www.facebook.com/someone"),
        }
    }

    fn working() -> ProfileFields<'static> {
        ProfileFields {
            occupation_status: Some("working"),
            school_name: None,
            cloud_experience_band: Some("3_5"),
            job_title: Some("Cloud engineer"),
            company_name: None,
            linkedin_url: Some("https://www.linkedin.com/in/someone"),
            facebook_url: Some("https://www.facebook.com/someone"),
        }
    }

    fn fields(violations: &[ProfileViolation]) -> Vec<(&'static str, &'static str)> {
        let mut v: Vec<_> = violations.iter().map(|x| (x.field, x.code)).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn complete_profiles_pass_and_company_is_optional() {
        assert!(validate_profile(&student()).is_empty());
        assert!(validate_profile(&working()).is_empty());
        let mut p = working();
        p.company_name = Some("FCAJ");
        assert!(validate_profile(&p).is_empty());
        // A student may also give a job title and a working person a school.
        let mut p = student();
        p.job_title = Some("Intern");
        assert!(validate_profile(&p).is_empty());
        let mut p = working();
        p.school_name = Some("Old school");
        assert!(validate_profile(&p).is_empty());
    }

    #[test]
    fn an_empty_profile_lists_every_always_required_field() {
        let v = validate_profile(&ProfileFields::default());
        assert_eq!(
            fields(&v),
            vec![
                ("cloud_experience_band", "required"),
                ("facebook_url", "required"),
                ("linkedin_url", "required"),
                ("occupation_status", "required"),
            ]
        );
    }

    #[test]
    fn occupation_status_is_student_or_working() {
        let mut p = student();
        p.occupation_status = Some("retired");
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("occupation_status", "invalid")]
        );
        p.occupation_status = Some("Student");
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("occupation_status", "invalid")]
        );
    }

    #[test]
    fn school_name_is_required_for_students_only() {
        let mut p = student();
        p.school_name = None;
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("school_name", "required")]
        );
        p.school_name = Some("   ");
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("school_name", "required")]
        );
        let mut p = working();
        p.school_name = None;
        assert!(validate_profile(&p).is_empty());
    }

    #[test]
    fn job_title_is_required_for_working_people_only() {
        let mut p = working();
        p.job_title = None;
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("job_title", "required")]
        );
        p.job_title = Some("\t ");
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("job_title", "required")]
        );
        let mut p = student();
        p.job_title = None;
        assert!(validate_profile(&p).is_empty());
    }

    #[test]
    fn cloud_experience_band_allowlist() {
        for band in ["lt_1", "1_3", "3_5", "gt_5"] {
            let mut p = student();
            p.cloud_experience_band = Some(band);
            assert!(validate_profile(&p).is_empty(), "{band}");
        }
        for band in ["0", "lt1", "gt_10", "", "LT_1"] {
            let mut p = student();
            p.cloud_experience_band = Some(band);
            let v = fields(&validate_profile(&p));
            let expected = if band.is_empty() {
                "required"
            } else {
                "invalid"
            };
            assert_eq!(v, vec![("cloud_experience_band", expected)], "{band:?}");
        }
    }

    #[test]
    fn links_must_be_https_and_at_most_512_characters() {
        for url in [
            "http://www.linkedin.com/in/x",
            "ftp://example.test/x",
            "javascript:alert(1)",
            "www.linkedin.com/in/x",
            "https://",
            "https:///path",
            "https://exa mple.test/x",
            "https://example.test/x\ny",
        ] {
            let mut p = student();
            p.linkedin_url = Some(url);
            assert_eq!(
                fields(&validate_profile(&p)),
                vec![("linkedin_url", "invalid_url")],
                "{url:?}"
            );
            let mut p = student();
            p.facebook_url = Some(url);
            assert_eq!(
                fields(&validate_profile(&p)),
                vec![("facebook_url", "invalid_url")],
                "{url:?}"
            );
        }
        let prefix = "https://www.linkedin.com/in/";
        let exact = format!("{prefix}{}", "a".repeat(512 - prefix.len()));
        assert_eq!(exact.chars().count(), 512);
        let mut p = student();
        p.linkedin_url = Some(&exact);
        assert!(validate_profile(&p).is_empty());
        let too_long = format!("{exact}a");
        p.linkedin_url = Some(&too_long);
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("linkedin_url", "too_long")]
        );
        // The scheme check is case-insensitive.
        let mut p = student();
        p.facebook_url = Some("HTTPS://FACEBOOK.COM/x");
        assert!(validate_profile(&p).is_empty());
    }

    #[test]
    fn free_text_fields_have_a_length_cap() {
        let long = "a".repeat(PROFILE_TEXT_MAX_LENGTH + 1);
        let mut p = student();
        p.school_name = Some(&long);
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("school_name", "too_long")]
        );
        let mut p = working();
        p.job_title = Some(&long);
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("job_title", "too_long")]
        );
        let mut p = working();
        p.company_name = Some(&long);
        assert_eq!(
            fields(&validate_profile(&p)),
            vec![("company_name", "too_long")]
        );
        let ok = "a".repeat(PROFILE_TEXT_MAX_LENGTH);
        let mut p = working();
        p.company_name = Some(&ok);
        assert!(validate_profile(&p).is_empty());
    }

    #[test]
    fn missing_fields_helper_lists_missing_and_invalid_fields() {
        let mut p = working();
        p.job_title = None;
        p.linkedin_url = Some("http://x.test");
        let v = validate_profile(&p);
        assert_eq!(
            missing_profile_fields(&v),
            vec!["job_title", "linkedin_url"]
        );
    }

    #[test]
    fn member_profile_patch_validation_and_bounds() {
        let valid_bio = "b".repeat(MEMBER_BIO_MAX_LENGTH);
        let patch = MemberProfilePatch::normalize(MemberProfilePatch {
            public_profile_enabled: Some(true),
            member_bio: Some(Some(format!("  {valid_bio}  "))),
            interest_tags: Some(
                (0..MEMBER_INTEREST_TAGS_MAX)
                    .map(|i| format!("  Tag-{i} "))
                    .collect(),
            ),
            expertise_tags: Some(
                (0..MEMBER_EXPERTISE_TAGS_MAX)
                    .map(|i| format!("Skill-{i}"))
                    .collect(),
            ),
            visibility: MemberProfileVisibilityPatch {
                show_links: Some(false),
                ..Default::default()
            },
        })
        .expect("valid member profile patch");

        assert_eq!(patch.member_bio, Some(Some(valid_bio)));
        assert_eq!(
            patch.interest_tags.as_ref().map(Vec::len),
            Some(MEMBER_INTEREST_TAGS_MAX)
        );
        assert_eq!(
            patch.expertise_tags.as_ref().map(Vec::len),
            Some(MEMBER_EXPERTISE_TAGS_MAX)
        );
        assert!(!patch.is_noop());

        let cleared = MemberProfilePatch::normalize(MemberProfilePatch {
            member_bio: Some(Some("   \n\t  ".to_string())),
            ..Default::default()
        })
        .expect("blank bio clears");
        assert_eq!(cleared.member_bio, Some(None));

        let too_long = MemberProfilePatch::normalize(MemberProfilePatch {
            member_bio: Some(Some("x".repeat(MEMBER_BIO_MAX_LENGTH + 1))),
            ..Default::default()
        })
        .unwrap_err();
        assert!(matches!(too_long, AppError::ValidationFailed(_)));

        let too_many_interests = MemberProfilePatch::normalize(MemberProfilePatch {
            interest_tags: Some(
                (0..=MEMBER_INTEREST_TAGS_MAX)
                    .map(|i| format!("int-{i}"))
                    .collect(),
            ),
            ..Default::default()
        })
        .unwrap_err();
        assert!(matches!(too_many_interests, AppError::ValidationFailed(_)));

        let too_many_expertise = MemberProfilePatch::normalize(MemberProfilePatch {
            expertise_tags: Some(
                (0..=MEMBER_EXPERTISE_TAGS_MAX)
                    .map(|i| format!("exp-{i}"))
                    .collect(),
            ),
            ..Default::default()
        })
        .unwrap_err();
        assert!(matches!(too_many_expertise, AppError::ValidationFailed(_)));

        let mut am = ActiveModel {
            member_bio: Set(Some("   ".to_string())),
            ..Default::default()
        };
        assert!(am.validate().is_err());

        am.member_bio = Set(Some("a".repeat(MEMBER_BIO_MAX_LENGTH + 1)));
        assert!(am.validate().is_err());

        am.member_bio = Set(Some("a".repeat(MEMBER_BIO_MAX_LENGTH)));
        assert!(am.validate().is_ok());

        am.member_bio = Set(None);
        assert!(am.validate().is_ok());
    }
}
