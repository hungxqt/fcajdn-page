//! Curated Community Resource Library domain model & validation helpers (`P4-F02`).

use std::{fmt, str::FromStr};

use sea_orm::{
    prelude::DateTimeWithTimeZone, ActiveModelBehavior, ActiveModelTrait, ActiveValue::Set,
    ColumnTrait, ConnectionTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
    Statement,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

pub use super::_entities::community_resources::{self, ActiveModel, Column, Entity, Model};
use super::{sponsors::normalize_public_https_url_with_limit, tags};
use crate::errors::AppError;

pub type CommunityResources = Entity;

impl ActiveModelBehavior for ActiveModel {}

pub const MAX_RESOURCE_TITLE_CHARS: usize = 180;
pub const MIN_RESOURCE_TITLE_CHARS: usize = 3;
pub const MAX_RESOURCE_DESCRIPTION_CHARS: usize = 2000;
pub const MAX_RESOURCE_URL_CHARS: usize = 1024;
pub const MAX_RESOURCE_TAGS: usize = 8;

/// Underlying federated source table of a library item (`community_resource_reports.source_kind`
/// and `resource_access_counters.source_kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResourceSourceKind {
    CommunityResource,
    SpeakerSlide,
    SpeakerRecording,
    SpeakerRepo,
    EventRecording,
    EventRecap,
    PhotoAlbum,
}

impl ResourceSourceKind {
    pub const ALL: [Self; 7] = [
        Self::CommunityResource,
        Self::SpeakerSlide,
        Self::SpeakerRecording,
        Self::SpeakerRepo,
        Self::EventRecording,
        Self::EventRecap,
        Self::PhotoAlbum,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CommunityResource => "community_resource",
            Self::SpeakerSlide => "speaker_slide",
            Self::SpeakerRecording => "speaker_recording",
            Self::SpeakerRepo => "speaker_repo",
            Self::EventRecording => "event_recording",
            Self::EventRecap => "event_recap",
            Self::PhotoAlbum => "photo_album",
        }
    }

    /// Whether this source increments `resource_access_counters` instead of `community_resources`.
    #[must_use]
    pub const fn uses_counter_table(self) -> bool {
        !matches!(self, Self::CommunityResource)
    }
}

impl fmt::Display for ResourceSourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ResourceSourceKind {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "community_resource" => Ok(Self::CommunityResource),
            "speaker_slide" => Ok(Self::SpeakerSlide),
            "speaker_recording" => Ok(Self::SpeakerRecording),
            "speaker_repo" => Ok(Self::SpeakerRepo),
            "event_recording" => Ok(Self::EventRecording),
            "event_recap" => Ok(Self::EventRecap),
            "photo_album" => Ok(Self::PhotoAlbum),
            _ => Err(AppError::validation(
                "source_kind",
                "invalid_value",
                "Unsupported resource source kind.",
            )),
        }
    }
}

/// User-facing resource kind displayed on `/resources`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Slide,
    Recording,
    Repo,
    Recap,
    PhotoAlbum,
    Guide,
    ExternalLink,
}

impl ResourceKind {
    pub const ALL: [Self; 7] = [
        Self::Slide,
        Self::Recording,
        Self::Repo,
        Self::Recap,
        Self::PhotoAlbum,
        Self::Guide,
        Self::ExternalLink,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Slide => "slide",
            Self::Recording => "recording",
            Self::Repo => "repo",
            Self::Recap => "recap",
            Self::PhotoAlbum => "photo_album",
            Self::Guide => "guide",
            Self::ExternalLink => "external_link",
        }
    }
}

impl fmt::Display for ResourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ResourceKind {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "slide" => Ok(Self::Slide),
            "recording" => Ok(Self::Recording),
            "repo" => Ok(Self::Repo),
            "recap" => Ok(Self::Recap),
            "photo_album" => Ok(Self::PhotoAlbum),
            "guide" => Ok(Self::Guide),
            "external_link" => Ok(Self::ExternalLink),
            _ => Err(AppError::validation(
                "kind",
                "invalid_value",
                "Resource kind must be slide, recording, repo, recap, photo_album, guide, or external_link.",
            )),
        }
    }
}

/// Curated supplemental resource kind stored in `community_resources`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CuratedResourceKind {
    Guide,
    ExternalLink,
}

impl CuratedResourceKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Guide => "guide",
            Self::ExternalLink => "external_link",
        }
    }
}

impl fmt::Display for CuratedResourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CuratedResourceKind {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "guide" => Ok(Self::Guide),
            "external_link" => Ok(Self::ExternalLink),
            _ => Err(AppError::validation(
                "resource_kind",
                "invalid_value",
                "Resource kind must be guide or external_link.",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResourceStatus {
    Published,
    Archived,
}

impl ResourceStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Published => "published",
            Self::Archived => "archived",
        }
    }
}

impl fmt::Display for ResourceStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ResourceStatus {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "published" => Ok(Self::Published),
            "archived" => Ok(Self::Archived),
            _ => Err(AppError::validation(
                "status",
                "invalid_value",
                "Status must be published or archived.",
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ResourceHealthStatus {
    Healthy,
    NeedsReview,
    Outdated,
    Broken,
}

impl ResourceHealthStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::NeedsReview => "needs_review",
            Self::Outdated => "outdated",
            Self::Broken => "broken",
        }
    }
}

impl fmt::Display for ResourceHealthStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ResourceHealthStatus {
    type Err = AppError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        match raw.trim() {
            "healthy" => Ok(Self::Healthy),
            "needs_review" => Ok(Self::NeedsReview),
            "outdated" => Ok(Self::Outdated),
            "broken" => Ok(Self::Broken),
            _ => Err(AppError::validation(
                "health_status",
                "invalid_value",
                "Health status must be healthy, needs_review, outdated, or broken.",
            )),
        }
    }
}

/// Access tier exposed for slide entries in `GET /api/v1/resources`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SlideAccessTier {
    ParticipantOnly,
    PublicAfterEvent,
}

/// Validate and trim a curated resource title (`3..=180` chars, single line, no control chars).
///
/// # Errors
/// Returns `400 validation_failed` on `"title"`.
pub fn normalize_title(raw: &str) -> Result<String, AppError> {
    let trimmed = raw.trim();
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::validation(
            "title",
            "invalid_characters",
            "Title cannot contain line breaks or control characters.",
        ));
    }
    let len = trimmed.chars().count();
    if !(MIN_RESOURCE_TITLE_CHARS..=MAX_RESOURCE_TITLE_CHARS).contains(&len) {
        return Err(AppError::validation(
            "title",
            "length",
            "Title must be between 3 and 180 characters.",
        ));
    }
    Ok(trimmed.to_string())
}

/// Validate and normalize optional multi-line description (`<= 2000` chars).
///
/// # Errors
/// Returns `400 validation_failed` on `"description"`.
pub fn normalize_description(raw: Option<String>) -> Result<Option<String>, AppError> {
    let Some(val) = raw else {
        return Ok(None);
    };
    if val
        .chars()
        .any(|c| c == '\0' || (c.is_control() && c != '\n' && c != '\r' && c != '\t'))
    {
        return Err(AppError::validation(
            "description",
            "invalid_characters",
            "Description contains disallowed control characters.",
        ));
    }
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > MAX_RESOURCE_DESCRIPTION_CHARS {
        return Err(AppError::validation(
            "description",
            "length",
            "Description must not exceed 2000 characters.",
        ));
    }
    Ok(Some(trimmed.to_string()))
}

/// Normalize a PATCH description (`None` = unchanged, `Some(None)` / blank = clear).
///
/// # Errors
/// Returns `400 validation_failed` on `"description"`.
pub fn normalize_description_patch(
    raw: Option<Option<String>>,
) -> Result<Option<Option<String>>, AppError> {
    match raw {
        None => Ok(None),
        Some(None) => Ok(Some(None)),
        Some(Some(val)) => normalize_description(Some(val)).map(Some),
    }
}

/// Validate required curated resource URL (`https://`, public domain host, `<= 1024` chars).
///
/// # Errors
/// Returns `400 validation_failed` on `"url"`.
pub fn normalize_resource_url(raw: &str) -> Result<String, AppError> {
    match normalize_public_https_url_with_limit(
        "url",
        Some(raw.to_string()),
        MAX_RESOURCE_URL_CHARS,
    )? {
        Some(url) => Ok(url),
        None => Err(AppError::validation(
            "url",
            "required",
            "Resource URL is required.",
        )),
    }
}

/// Normalize curated resource tags using the canonical AWS tag registry (`<= 8` tags).
///
/// # Errors
/// Returns `400 validation_failed` on `"tags"`.
pub fn normalize_resource_tags(raw: Vec<String>) -> Result<Vec<String>, AppError> {
    tags::normalize_tag_list_for_field(raw, MAX_RESOURCE_TAGS, "tags")
}

/// Parameters for inserting a new curated `community_resources` row.
#[derive(Debug, Clone)]
pub struct NewCuratedResourceParams {
    pub title: String,
    pub description: Option<String>,
    pub resource_kind: CuratedResourceKind,
    pub url: String,
    pub tags: Vec<String>,
    pub event_id: Option<i64>,
    pub series_id: Option<i64>,
    pub is_featured: bool,
    pub created_by: i64,
    pub now: DateTimeWithTimeZone,
}

/// Parameters for updating a curated `community_resources` row.
#[derive(Debug, Clone, Default)]
pub struct UpdateCuratedResourceParams {
    pub title: Option<String>,
    pub description: Option<Option<String>>,
    pub resource_kind: Option<CuratedResourceKind>,
    pub url: Option<String>,
    pub tags: Option<Vec<String>>,
    pub event_id: Option<Option<i64>>,
    pub series_id: Option<Option<i64>>,
    pub status: Option<ResourceStatus>,
    pub health_status: Option<ResourceHealthStatus>,
    pub is_featured: Option<bool>,
    pub updated_by: i64,
}

impl Model {
    pub fn resource_kind_enum(&self) -> Result<CuratedResourceKind, AppError> {
        self.resource_kind.parse()
    }

    pub fn status_enum(&self) -> Result<ResourceStatus, AppError> {
        self.status.parse()
    }

    pub fn health_status_enum(&self) -> Result<ResourceHealthStatus, AppError> {
        self.health_status.parse()
    }

    /// Find a curated resource by its public UUID.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn find_by_pid<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
    ) -> Result<Option<Self>, AppError> {
        Ok(Entity::find().filter(Column::Pid.eq(pid)).one(db).await?)
    }

    /// Lock and fetch a curated resource `FOR UPDATE` by public UUID.
    ///
    /// # Errors
    /// Returns `AppError::ResourceNotFound` when missing.
    pub async fn lock_by_pid<C: ConnectionTrait>(db: &C, pid: Uuid) -> Result<Self, AppError> {
        Entity::find()
            .filter(Column::Pid.eq(pid))
            .lock_exclusive()
            .one(db)
            .await?
            .ok_or(AppError::ResourceNotFound)
    }

    /// Insert a new published curated resource.
    ///
    /// # Errors
    /// Propagates database constraint errors mapped through `AppError`.
    pub async fn insert_curated<C: ConnectionTrait>(
        db: &C,
        params: NewCuratedResourceParams,
    ) -> Result<Self, AppError> {
        let model = ActiveModel {
            pid: Set(Uuid::new_v4()),
            title: Set(params.title),
            description: Set(params.description),
            resource_kind: Set(params.resource_kind.as_str().to_string()),
            url: Set(params.url),
            tags: Set(params.tags),
            event_id: Set(params.event_id),
            series_id: Set(params.series_id),
            status: Set(ResourceStatus::Published.as_str().to_string()),
            health_status: Set(ResourceHealthStatus::Healthy.as_str().to_string()),
            is_featured: Set(params.is_featured),
            access_count: Set(0),
            created_by: Set(params.created_by),
            updated_by: Set(Some(params.created_by)),
            published_at: Set(params.now),
            created_at: Set(params.now),
            updated_at: Set(params.now),
            ..Default::default()
        };
        model.insert(db).await.map_err(Into::into)
    }

    /// Atomically increment `access_count` on a published curated resource.
    ///
    /// # Errors
    /// Propagates database errors; returns `None` when not found or archived.
    pub async fn increment_published_access_count<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
    ) -> Result<Option<i64>, AppError> {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE community_resources \
                 SET access_count = access_count + 1, updated_at = now() \
                 WHERE pid = $1 AND status = 'published' \
                 RETURNING access_count",
                [pid.into()],
            ))
            .await?;
        match row {
            Some(r) => Ok(Some(r.try_get("", "access_count")?)),
            None => Ok(None),
        }
    }

    /// Mark a `healthy` curated resource as `needs_review` when a community broken-link report
    /// arrives; returns `true` if a row transitioned.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn flag_needs_review_if_healthy<C: ConnectionTrait>(
        db: &C,
        pid: Uuid,
        now: DateTimeWithTimeZone,
    ) -> Result<bool, AppError> {
        let res = db
            .execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "UPDATE community_resources \
                 SET health_status = 'needs_review', updated_at = $2 \
                 WHERE pid = $1 AND status = 'published' AND health_status = 'healthy'",
                [pid.into(), now.into()],
            ))
            .await?;
        Ok(res.rows_affected() > 0)
    }
}

impl ActiveModel {
    /// Apply mutable fields on a locked `community_resources` row.
    ///
    /// # Errors
    /// Propagates database errors.
    pub async fn apply_patch<C: ConnectionTrait>(
        mut self,
        db: &C,
        patch: UpdateCuratedResourceParams,
        now: DateTimeWithTimeZone,
    ) -> Result<Model, AppError> {
        if let Some(title) = patch.title {
            self.title = Set(title);
        }
        if let Some(desc) = patch.description {
            self.description = Set(desc);
        }
        if let Some(kind) = patch.resource_kind {
            self.resource_kind = Set(kind.as_str().to_string());
        }
        if let Some(url) = patch.url {
            self.url = Set(url);
        }
        if let Some(tags) = patch.tags {
            self.tags = Set(tags);
        }
        if let Some(event_id) = patch.event_id {
            self.event_id = Set(event_id);
        }
        if let Some(series_id) = patch.series_id {
            self.series_id = Set(series_id);
        }
        if let Some(status) = patch.status {
            self.status = Set(status.as_str().to_string());
        }
        if let Some(health) = patch.health_status {
            self.health_status = Set(health.as_str().to_string());
        }
        if let Some(featured) = patch.is_featured {
            self.is_featured = Set(featured);
        }
        self.updated_by = Set(Some(patch.updated_by));
        self.updated_at = Set(now);
        self.update(db).await.map_err(Into::into)
    }
}

/// List curated resources ordered newest-first for organizer management (`event_id` optional).
pub async fn list_for_admin<C: ConnectionTrait>(
    db: &C,
    event_id_filter: Option<i64>,
    status_filter: Option<ResourceStatus>,
) -> Result<Vec<Model>, AppError> {
    let mut query = Entity::find();
    if let Some(eid) = event_id_filter {
        query = query.filter(Column::EventId.eq(eid));
    }
    if let Some(status) = status_filter {
        query = query.filter(Column::Status.eq(status.as_str()));
    }
    Ok(query
        .order_by_desc(Column::UpdatedAt)
        .order_by_desc(Column::Id)
        .all(db)
        .await?)
}
