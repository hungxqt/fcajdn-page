//! Input normalizers, PID parsers, lock-order helpers, and admin/event guards for attendee participation.

use serde_json::json;
use uuid::Uuid;

use crate::{
    authz::{policies, AccountStatus, Actor},
    errors::AppError,
    extractors::valid_json::clean_multi_line,
    models::{attendee_applications::APPROVAL_OVERRIDE_REASON_MAX_LENGTH, events::EventStatus},
    settings::RegistrationSettings,
};

pub(super) fn parse_pid(raw: &str) -> Result<Uuid, AppError> {
    Uuid::parse_str(raw).map_err(|_| AppError::NotFound)
}

/// Parse an optional `event_id` query filter into a UUID (`400 validation_failed` on malformed UUID).
pub(crate) fn parse_optional_event_id(raw: Option<&str>) -> Result<Option<Uuid>, AppError> {
    raw.map(|value| {
        Uuid::parse_str(value).map_err(|_| {
            AppError::validation(
                "event_id",
                "invalid_event_id",
                "Giá trị event_id không hợp lệ.",
            )
        })
    })
    .transpose()
}

/// `errors.reason` for an event that is not (or no longer) open for attendee applications/actions.
pub(crate) const fn not_open_reason(status: EventStatus) -> &'static str {
    match status {
        EventStatus::Cancelled => "cancelled",
        EventStatus::Completed => "completed",
        EventStatus::Draft | EventStatus::Published => "registration_closed",
    }
}

pub(crate) fn sorted_unique_pair(a: i64, b: i64) -> Vec<i64> {
    match a.cmp(&b) {
        std::cmp::Ordering::Equal => vec![a],
        std::cmp::Ordering::Less => vec![a, b],
        std::cmp::Ordering::Greater => vec![b, a],
    }
}

pub(crate) fn normalize_reason(
    raw: &str,
    settings: &RegistrationSettings,
) -> Result<String, AppError> {
    normalize_reason_for_field(raw, settings, "reason")
}

/// Normalize an attendee reason with the `settings.registration` limits, reporting errors under
/// `field` (`reason` for API-17/65, `attendee_fallback_reason` for API-21/24).
pub(crate) fn normalize_reason_for_field(
    raw: &str,
    settings: &RegistrationSettings,
    field: &str,
) -> Result<String, AppError> {
    let cleaned = clean_multi_line(raw).map_err(|_| {
        AppError::validation(field, "contains_nul", "Giá trị không được chứa ký tự NUL.")
    })?;
    let len = cleaned.chars().count();
    let params = json!({
        "min": settings.reason_min_length,
        "max": settings.reason_max_length,
    });
    if len == 0 {
        return Err(AppError::validation_with_params(
            field,
            "required",
            &format!(
                "Vui lòng nhập lý do tham gia ({} đến {} ký tự).",
                settings.reason_min_length, settings.reason_max_length
            ),
            params,
        ));
    }
    if len < settings.reason_min_length || len > settings.reason_max_length {
        return Err(AppError::validation_with_params(
            field,
            "length",
            &format!(
                "Lý do tham dự phải từ {} đến {} ký tự.",
                settings.reason_min_length, settings.reason_max_length
            ),
            params,
        ));
    }
    Ok(cleaned)
}

pub(super) fn normalize_optional_review_note(
    raw: Option<String>,
    settings: &RegistrationSettings,
) -> Result<Option<String>, AppError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    let cleaned = clean_multi_line(&text).map_err(|_| {
        AppError::validation(
            "review_note",
            "contains_nul",
            "Giá trị không được chứa ký tự NUL.",
        )
    })?;
    if cleaned.is_empty() {
        return Ok(None);
    }
    if cleaned.chars().count() > settings.review_note_max_length {
        return Err(AppError::validation_with_params(
            "review_note",
            "length",
            &format!(
                "Ghi chú đánh giá tối đa {} ký tự.",
                settings.review_note_max_length
            ),
            json!({
                "min": 1,
                "max": settings.review_note_max_length,
            }),
        ));
    }
    Ok(Some(cleaned))
}

pub(crate) fn normalize_required_review_note(
    raw: &str,
    settings: &RegistrationSettings,
) -> Result<String, AppError> {
    let cleaned = clean_multi_line(raw).map_err(|_| {
        AppError::validation(
            "review_note",
            "contains_nul",
            "Giá trị không được chứa ký tự NUL.",
        )
    })?;
    let len = cleaned.chars().count();
    let params = json!({
        "min": 1,
        "max": settings.review_note_max_length,
    });
    if len == 0 {
        return Err(AppError::validation_with_params(
            "review_note",
            "required",
            &format!(
                "Vui lòng nhập lý do từ chối (1 đến {} ký tự).",
                settings.review_note_max_length
            ),
            params,
        ));
    }
    if len > settings.review_note_max_length {
        return Err(AppError::validation_with_params(
            "review_note",
            "length",
            &format!(
                "Ghi chú đánh giá phải từ 1 đến {} ký tự.",
                settings.review_note_max_length
            ),
            params,
        ));
    }
    Ok(cleaned)
}

pub(super) fn normalize_optional_approval_override_reason(
    raw: Option<String>,
) -> Result<Option<String>, AppError> {
    let Some(text) = raw else {
        return Ok(None);
    };
    let cleaned = clean_multi_line(&text).map_err(|_| {
        AppError::validation(
            "override_reason",
            "contains_nul",
            "Giá trị không được chứa ký tự NUL.",
        )
    })?;
    if cleaned.is_empty() {
        return Ok(None);
    }
    if cleaned.chars().count() > APPROVAL_OVERRIDE_REASON_MAX_LENGTH {
        return Err(AppError::validation_with_params(
            "override_reason",
            "length",
            &format!(
                "Lý do duyệt vượt thứ tự ưu tiên tối đa {} ký tự.",
                APPROVAL_OVERRIDE_REASON_MAX_LENGTH
            ),
            json!({
                "min": 1,
                "max": APPROVAL_OVERRIDE_REASON_MAX_LENGTH,
            }),
        ));
    }
    Ok(Some(cleaned))
}

pub(super) fn ensure_active_review_admin(actor: &Actor) -> Result<(), AppError> {
    if !policies::can_review_attendee_applications(actor.role)
        || actor.status != AccountStatus::Active
    {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

pub(super) fn validate_batch_registration_ids(
    ids: &[Uuid],
    settings: &RegistrationSettings,
) -> Result<(), AppError> {
    if ids.is_empty() || ids.len() > settings.max_batch_review {
        return Err(AppError::validation_with_params(
            "registration_ids",
            "length",
            &format!(
                "Số lượng đơn chọn phải từ 1 đến {}.",
                settings.max_batch_review
            ),
            serde_json::json!({ "min": 1, "max": settings.max_batch_review }),
        ));
    }
    let mut seen = std::collections::HashSet::with_capacity(ids.len());
    for id in ids {
        if !seen.insert(*id) {
            return Err(AppError::validation(
                "registration_ids",
                "duplicate_ids",
                "Danh sách đơn chọn không được chứa ID trùng lặp.",
            ));
        }
    }
    Ok(())
}
