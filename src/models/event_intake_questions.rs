//! Custom per-event registration intake question definitions (`Finding 29`,
//! `API-15`, `API-17`, `API-21`, `API-24`, `API-33`, `API-65`, `API-96`, `API-132`, `API-133`).

use std::{
    collections::{HashMap, HashSet},
    str::FromStr,
};

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    FromQueryResult, IntoActiveModel, QueryFilter, QueryOrder, Statement, Value,
};
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};
use uuid::Uuid;

pub use super::_entities::event_intake_questions::{ActiveModel, Column, Entity, Model};
use super::attendee_application_answers::{IntakeAnswerInput, StoredFallbackAnswer, ValidatedAnswer};
use super::events::{self, EventStatus};
use crate::{
    errors::AppError,
    extractors::valid_json::{clean_single_line, NUL_MARKER},
};

pub const MAX_ACTIVE_INTAKE_QUESTIONS: usize = 10;
pub const INTAKE_LABEL_MAX_CHARS: usize = 200;
pub const INTAKE_HELP_TEXT_MAX_CHARS: usize = 300;
pub const INTAKE_OPTIONS_MIN: usize = 2;
pub const INTAKE_OPTIONS_MAX: usize = 20;
pub const INTAKE_OPTION_MAX_CHARS: usize = 120;
pub const INTAKE_SHORT_TEXT_MAX_CHARS: usize = 500;

/// Supported custom intake question types (`ck_event_intake_questions_field_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntakeFieldType {
    ShortText,
    SingleSelect,
    MultiSelect,
    Boolean,
}

impl IntakeFieldType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ShortText => "short_text",
            Self::SingleSelect => "single_select",
            Self::MultiSelect => "multi_select",
            Self::Boolean => "boolean",
        }
    }

    #[must_use]
    pub const fn uses_options(self) -> bool {
        matches!(self, Self::SingleSelect | Self::MultiSelect)
    }
}

impl FromStr for IntakeFieldType {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "short_text" => Ok(Self::ShortText),
            "single_select" => Ok(Self::SingleSelect),
            "multi_select" => Ok(Self::MultiSelect),
            "boolean" => Ok(Self::Boolean),
            _ => Err(()),
        }
    }
}

/// Lifecycle state of an intake question row (`ck_event_intake_questions_status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntakeQuestionStatus {
    Active,
    Archived,
}

impl IntakeQuestionStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Archived => "archived",
        }
    }
}

/// One submitted question specification for `PUT /api/v1/admin/events/{event_id}/intake-questions`
/// (`API-133`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpsertIntakeQuestionInput {
    #[serde(default)]
    pub id: Option<Uuid>,
    pub label: String,
    #[serde(default)]
    pub help_text: Option<String>,
    pub field_type: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub is_required: bool,
}

#[derive(Debug, Clone)]
pub struct AdminIntakeQuestionRow {
    pub question: Model,
    pub answer_count: i64,
    pub can_change_type: bool,
}

#[derive(Debug, Clone)]
struct CleanQuestionSpec {
    id: Option<Uuid>,
    label: String,
    help_text: Option<String>,
    field_type: IntakeFieldType,
    options: Vec<String>,
    is_required: bool,
}

#[derive(Debug, FromQueryResult)]
struct QuestionAnswerCountRow {
    question_id: i64,
    answer_count: i64,
}

#[derive(Debug, FromQueryResult)]
struct FallbackAnswersJsonRow {
    intake_answers: JsonValue,
}

fn push_field_error(
    fields: &mut serde_json::Map<String, JsonValue>,
    field: impl Into<String>,
    code: &str,
    message: &str,
) {
    let key = field.into();
    let entry = fields
        .entry(key)
        .or_insert_with(|| JsonValue::Array(Vec::new()));
    if let JsonValue::Array(arr) = entry {
        arr.push(json!({
            "code": code,
            "message": message,
        }));
    }
}

fn finish_field_errors(fields: serde_json::Map<String, JsonValue>) -> Result<(), AppError> {
    if fields.is_empty() {
        Ok(())
    } else {
        Err(AppError::ValidationFailed(JsonValue::Object(fields)))
    }
}

fn validate_question_specs(
    items: &[UpsertIntakeQuestionInput],
) -> Result<Vec<CleanQuestionSpec>, AppError> {
    let mut fields = serde_json::Map::new();
    if items.len() > MAX_ACTIVE_INTAKE_QUESTIONS {
        push_field_error(
            &mut fields,
            "questions",
            "too_many_questions",
            "Mỗi sự kiện chỉ được cấu hình tối đa 10 câu hỏi đang hoạt động.",
        );
        return Err(AppError::ValidationFailed(JsonValue::Object(fields)));
    }

    let mut seen_ids = HashSet::new();
    let mut cleaned = Vec::with_capacity(items.len());

    for (idx, item) in items.iter().enumerate() {
        if let Some(id) = item.id {
            if !seen_ids.insert(id) {
                push_field_error(
                    &mut fields,
                    format!("questions.{idx}.id"),
                    "duplicate_question_id",
                    "Mã câu hỏi bị trùng lặp trong danh sách gửi lên.",
                );
            }
        }

        let label = match clean_single_line(&item.label) {
            Err(_) => {
                push_field_error(
                    &mut fields,
                    format!("questions.{idx}.label"),
                    "contains_nul",
                    "Nhãn câu hỏi không được chứa ký tự NUL.",
                );
                String::new()
            }
            Ok(s) => {
                let len = s.chars().count();
                if len == 0 || len > INTAKE_LABEL_MAX_CHARS {
                    push_field_error(
                        &mut fields,
                        format!("questions.{idx}.label"),
                        "label",
                        "Nhãn câu hỏi phải từ 1 đến 200 ký tự.",
                    );
                }
                s
            }
        };

        let help_text = match item.help_text.as_deref() {
            None => None,
            Some(raw) => match clean_single_line(raw) {
                Err(_) => {
                    push_field_error(
                        &mut fields,
                        format!("questions.{idx}.help_text"),
                        "contains_nul",
                        "Gợi ý câu hỏi không được chứa ký tự NUL.",
                    );
                    None
                }
                Ok(s) if s.is_empty() => None,
                Ok(s) => {
                    if s.chars().count() > INTAKE_HELP_TEXT_MAX_CHARS {
                        push_field_error(
                            &mut fields,
                            format!("questions.{idx}.help_text"),
                            "help_text",
                            "Gợi ý câu hỏi tối đa 300 ký tự.",
                        );
                    }
                    Some(s)
                }
            },
        };

        let field_type = match item.field_type.parse::<IntakeFieldType>() {
            Ok(ft) => ft,
            Err(()) => {
                push_field_error(
                    &mut fields,
                    format!("questions.{idx}.field_type"),
                    "invalid_field_type",
                    "Loại câu hỏi phải là short_text, single_select, multi_select hoặc boolean.",
                );
                IntakeFieldType::ShortText
            }
        };

        let clean_options = if field_type.uses_options() {
            let mut opts = Vec::with_capacity(item.options.len());
            let mut seen_opt_keys = HashSet::new();
            for (opt_idx, raw_opt) in item.options.iter().enumerate() {
                match clean_single_line(raw_opt) {
                    Err(_) => {
                        push_field_error(
                            &mut fields,
                            format!("questions.{idx}.options.{opt_idx}"),
                            "contains_nul",
                            "Phương án lựa chọn không được chứa ký tự NUL.",
                        );
                    }
                    Ok(opt) => {
                        let opt_len = opt.chars().count();
                        if opt_len == 0 || opt_len > INTAKE_OPTION_MAX_CHARS {
                            push_field_error(
                                &mut fields,
                                format!("questions.{idx}.options.{opt_idx}"),
                                "options",
                                "Mỗi phương án lựa chọn phải từ 1 đến 120 ký tự.",
                            );
                        } else {
                            let lower = opt.to_lowercase();
                            if !seen_opt_keys.insert(lower) {
                                push_field_error(
                                    &mut fields,
                                    format!("questions.{idx}.options"),
                                    "duplicate_option",
                                    "Các phương án lựa chọn không được trùng lặp (không phân biệt hoa thường).",
                                );
                            }
                            opts.push(opt);
                        }
                    }
                }
            }
            if opts.len() < INTAKE_OPTIONS_MIN || opts.len() > INTAKE_OPTIONS_MAX {
                push_field_error(
                    &mut fields,
                    format!("questions.{idx}.options"),
                    "options",
                    "Câu hỏi chọn một hoặc nhiều phương án phải có từ 2 đến 20 lựa chọn.",
                );
            }
            opts
        } else {
            if !item.options.is_empty() {
                push_field_error(
                    &mut fields,
                    format!("questions.{idx}.options"),
                    "options",
                    "Loại câu hỏi này không chấp nhận danh sách phương án.",
                );
            }
            Vec::new()
        };

        cleaned.push(CleanQuestionSpec {
            id: item.id,
            label,
            help_text,
            field_type,
            options: clean_options,
            is_required: item.is_required,
        });
    }

    finish_field_errors(fields)?;
    Ok(cleaned)
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    #[must_use]
    pub fn field_type_enum(&self) -> Result<IntakeFieldType, AppError> {
        self.field_type
            .parse::<IntakeFieldType>()
            .map_err(|()| AppError::Internal(format!("unknown intake field_type: {}", self.field_type)))
    }

    /// Fetch active questions of one event in canonical display order (`API-15`, validation, CSV).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_active_for_event<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<Vec<Self>, AppError> {
        Ok(Entity::find()
            .filter(Column::EventId.eq(event_id))
            .filter(Column::Status.eq(IntakeQuestionStatus::Active.as_str()))
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    async fn response_counts_by_question_id<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
        question_ids: &[i64],
    ) -> Result<(HashMap<i64, i64>, HashMap<i64, i64>), AppError> {
        if question_ids.is_empty() {
            return Ok((HashMap::new(), HashMap::new()));
        }

        let answer_rows = QuestionAnswerCountRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT question_id, COUNT(*)::bigint AS answer_count
               FROM attendee_application_answers
              WHERE question_id = ANY($1::bigint[])
              GROUP BY question_id",
            vec![Value::from(question_ids.to_vec())],
        ))
        .all(db)
        .await?;
        let mut answer_counts = HashMap::with_capacity(answer_rows.len());
        for row in answer_rows {
            answer_counts.insert(row.question_id, row.answer_count);
        }

        let fb_rows = FallbackAnswersJsonRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT f.intake_answers
               FROM speaker_submission_fallbacks f
               JOIN speaker_submissions s ON s.id = f.submission_id
               JOIN event_participations p ON p.id = s.participation_id
              WHERE p.event_id = $1::bigint
                AND p.participation_type = 'speaker'
                AND f.intent_status = 'requested'
                AND jsonb_array_length(f.intake_answers) > 0",
            vec![event_id.into()],
        ))
        .all(db)
        .await?;

        let mut pending_fb_counts: HashMap<i64, i64> = HashMap::new();
        for row in fb_rows {
            if let Ok(items) = serde_json::from_value::<Vec<StoredFallbackAnswer>>(row.intake_answers)
            {
                let mut per_fb_seen = HashSet::new();
                for item in items {
                    if per_fb_seen.insert(item.question_id) {
                        *pending_fb_counts.entry(item.question_id).or_insert(0) += 1;
                    }
                }
            }
        }

        Ok((answer_counts, pending_fb_counts))
    }

    /// Load active and archived questions with per-question response counts (`API-132`, `API-133`).
    ///
    /// # Errors
    /// A database error.
    pub async fn list_for_admin_builder<C: ConnectionTrait>(
        db: &C,
        event_id: i64,
    ) -> Result<(Vec<AdminIntakeQuestionRow>, Vec<AdminIntakeQuestionRow>), AppError> {
        let all = Entity::find()
            .filter(Column::EventId.eq(event_id))
            .order_by_asc(Column::DisplayOrder)
            .order_by_asc(Column::Id)
            .all(db)
            .await?;

        let all_ids: Vec<i64> = all.iter().map(|q| q.id).collect();
        let (answer_counts, pending_fb_counts) =
            Self::response_counts_by_question_id(db, event_id, &all_ids).await?;

        let mut active = Vec::new();
        let mut archived = Vec::new();
        for q in all {
            let answer_count = answer_counts.get(&q.id).copied().unwrap_or(0);
            let pending_fb = pending_fb_counts.get(&q.id).copied().unwrap_or(0);
            let can_change_type = answer_count == 0 && pending_fb == 0;
            let row = AdminIntakeQuestionRow {
                question: q,
                answer_count,
                can_change_type,
            };
            if row.question.status == IntakeQuestionStatus::Active.as_str() {
                active.push(row);
            } else {
                archived.push(row);
            }
        }
        archived.sort_by(|a, b| {
            b.question
                .updated_at
                .cmp(&a.question.updated_at)
                .then_with(|| b.question.id.cmp(&a.question.id))
        });
        Ok((active, archived))
    }

    /// Declaratively replace active intake questions for an event inside a locking transaction
    /// (`API-133`). Caller holds `events FOR UPDATE`.
    ///
    /// # Errors
    /// `invalid_state_transition`, `validation_failed`, `invalid_intake_questions`, database errors.
    pub async fn replace_for_event_in_tx(
        tx: &DatabaseTransaction,
        event: &events::Model,
        items: &[UpsertIntakeQuestionInput],
    ) -> Result<(Vec<AdminIntakeQuestionRow>, Vec<AdminIntakeQuestionRow>), AppError> {
        let status = event.status_enum()?;
        if !matches!(status, EventStatus::Draft | EventStatus::Published) {
            return Err(AppError::InvalidStateTransition {
                from: event.status.clone(),
                to: event.status.clone(),
            });
        }

        let specs = validate_question_specs(items)?;

        let existing_active = Entity::find()
            .filter(Column::EventId.eq(event.id))
            .filter(Column::Status.eq(IntakeQuestionStatus::Active.as_str()))
            .order_by_asc(Column::Id)
            .lock_exclusive()
            .all(tx)
            .await?;

        let active_by_pid: HashMap<Uuid, Self> =
            existing_active.into_iter().map(|q| (q.pid, q)).collect();
        let unknown_pids: Vec<Uuid> = specs
            .iter()
            .filter_map(|s| s.id)
            .filter(|pid| !active_by_pid.contains_key(pid))
            .collect();
        if !unknown_pids.is_empty() {
            return Err(AppError::InvalidIntakeQuestions {
                question_ids: unknown_pids,
            });
        }

        let locked_ids: Vec<i64> = active_by_pid.values().map(|q| q.id).collect();
        let (answer_counts, pending_fb_counts) =
            Self::response_counts_by_question_id(tx, event.id, &locked_ids).await?;

        let now = Utc::now().fixed_offset();
        let mut active_remaining = active_by_pid;

        for (idx, spec) in specs.into_iter().enumerate() {
            let display_order = i16::try_from(idx).unwrap_or(99);
            match spec.id.and_then(|pid| active_remaining.remove(&pid)) {
                None => {
                    ActiveModel {
                        pid: ActiveValue::Set(Uuid::new_v4()),
                        event_id: ActiveValue::Set(Some(event.id)),
                        event_pid: ActiveValue::Set(event.pid),
                        label: ActiveValue::Set(spec.label),
                        help_text: ActiveValue::Set(spec.help_text),
                        field_type: ActiveValue::Set(spec.field_type.as_str().to_string()),
                        options: ActiveValue::Set(spec.options),
                        is_required: ActiveValue::Set(spec.is_required),
                        display_order: ActiveValue::Set(display_order),
                        status: ActiveValue::Set(IntakeQuestionStatus::Active.as_str().to_string()),
                        created_at: ActiveValue::Set(now),
                        updated_at: ActiveValue::Set(now),
                        ..Default::default()
                    }
                    .insert(tx)
                    .await?;
                }
                Some(existing) => {
                    let has_responses = answer_counts.get(&existing.id).copied().unwrap_or(0) > 0
                        || pending_fb_counts.get(&existing.id).copied().unwrap_or(0) > 0;
                    if existing.field_type != spec.field_type.as_str() && has_responses {
                        let mut archive_am = existing.into_active_model();
                        archive_am.status =
                            ActiveValue::Set(IntakeQuestionStatus::Archived.as_str().to_string());
                        archive_am.updated_at = ActiveValue::Set(now);
                        archive_am.update(tx).await?;

                        ActiveModel {
                            pid: ActiveValue::Set(Uuid::new_v4()),
                            event_id: ActiveValue::Set(Some(event.id)),
                            event_pid: ActiveValue::Set(event.pid),
                            label: ActiveValue::Set(spec.label),
                            help_text: ActiveValue::Set(spec.help_text),
                            field_type: ActiveValue::Set(spec.field_type.as_str().to_string()),
                            options: ActiveValue::Set(spec.options),
                            is_required: ActiveValue::Set(spec.is_required),
                            display_order: ActiveValue::Set(display_order),
                            status: ActiveValue::Set(
                                IntakeQuestionStatus::Active.as_str().to_string(),
                            ),
                            created_at: ActiveValue::Set(now),
                            updated_at: ActiveValue::Set(now),
                            ..Default::default()
                        }
                        .insert(tx)
                        .await?;
                    } else {
                        let mut update_am = existing.into_active_model();
                        update_am.label = ActiveValue::Set(spec.label);
                        update_am.help_text = ActiveValue::Set(spec.help_text);
                        update_am.field_type =
                            ActiveValue::Set(spec.field_type.as_str().to_string());
                        update_am.options = ActiveValue::Set(spec.options);
                        update_am.is_required = ActiveValue::Set(spec.is_required);
                        update_am.display_order = ActiveValue::Set(display_order);
                        update_am.updated_at = ActiveValue::Set(now);
                        update_am.update(tx).await?;
                    }
                }
            }
        }

        let mut leftover: Vec<Self> = active_remaining.into_values().collect();
        leftover.sort_by_key(|q| q.id);
        for removed in leftover {
            let mut am = removed.into_active_model();
            am.status = ActiveValue::Set(IntakeQuestionStatus::Archived.as_str().to_string());
            am.updated_at = ActiveValue::Set(now);
            am.update(tx).await?;
        }

        Self::list_for_admin_builder(tx, event.id).await
    }

    /// Archive and detach all intake questions on `event_id` prior to `events` deletion
    /// (`API-33`), compatible with `REVOKE DELETE` on `event_intake_questions`.
    ///
    /// # Errors
    /// A database error.
    pub async fn archive_for_draft_delete(
        tx: &DatabaseTransaction,
        event_id: i64,
    ) -> Result<(), AppError> {
        tx.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "UPDATE event_intake_questions
                SET status = 'archived',
                    event_id = NULL,
                    updated_at = now()
              WHERE event_id = $1::bigint",
            vec![event_id.into()],
        ))
        .await?;
        Ok(())
    }

    /// Copy all `active` intake questions from `source_event_id` onto `target_event_id` inside
    /// `clone_event` (`API-96`). Assigns fresh `pid`s and copies `0` archived questions or answers.
    ///
    /// # Errors
    /// A database error.
    pub async fn clone_active_for_event(
        tx: &DatabaseTransaction,
        source_event_id: i64,
        target_event_id: i64,
        target_event_pid: Uuid,
    ) -> Result<usize, AppError> {
        let active = Self::find_active_for_event(tx, source_event_id).await?;
        let count = active.len();
        if count == 0 {
            return Ok(0);
        }
        let now = Utc::now().fixed_offset();
        for q in active {
            ActiveModel {
                pid: ActiveValue::Set(Uuid::new_v4()),
                event_id: ActiveValue::Set(Some(target_event_id)),
                event_pid: ActiveValue::Set(target_event_pid),
                label: ActiveValue::Set(q.label),
                help_text: ActiveValue::Set(q.help_text),
                field_type: ActiveValue::Set(q.field_type),
                options: ActiveValue::Set(q.options),
                is_required: ActiveValue::Set(q.is_required),
                display_order: ActiveValue::Set(q.display_order),
                status: ActiveValue::Set(IntakeQuestionStatus::Active.as_str().to_string()),
                created_at: ActiveValue::Set(now),
                updated_at: ActiveValue::Set(now),
                ..Default::default()
            }
            .insert(tx)
            .await?;
        }
        Ok(count)
    }

    /// Validate submitted intake answers against the active questions for an event
    /// (`API-17`, `API-65`, `API-21`, `API-24`).
    ///
    /// - Unknown/archived/foreign `question_id`s fail immediately with `422 invalid_intake_questions`.
    /// - Value shape/required/option violations fail with `400 validation_failed` keyed by
    ///   `"{field_prefix}{question_pid}"`.
    pub fn validate_submission_answers(
        active_questions: &[Self],
        submitted: &[IntakeAnswerInput],
        field_prefix: &str,
    ) -> Result<Vec<ValidatedAnswer>, AppError> {
        let parent_field = field_prefix.trim_end_matches('.');
        let mut fields = serde_json::Map::new();
        let active_by_pid: HashMap<Uuid, &Self> =
            active_questions.iter().map(|q| (q.pid, q)).collect();

        let mut submitted_by_pid: HashMap<Uuid, &JsonValue> =
            HashMap::with_capacity(submitted.len());
        let mut unknown_pids = Vec::new();
        for item in submitted {
            if !active_by_pid.contains_key(&item.question_id) {
                unknown_pids.push(item.question_id);
                continue;
            }
            if submitted_by_pid
                .insert(item.question_id, &item.value)
                .is_some()
            {
                push_field_error(
                    &mut fields,
                    parent_field,
                    "duplicate_question_id",
                    "Không được gửi nhiều câu trả lời cho cùng một câu hỏi.",
                );
            }
        }

        if !unknown_pids.is_empty() {
            return Err(AppError::InvalidIntakeQuestions {
                question_ids: unknown_pids,
            });
        }
        finish_field_errors(std::mem::take(&mut fields))?;

        let mut validated = Vec::with_capacity(active_questions.len());
        for q in active_questions {
            let field_key = format!("{field_prefix}{}", q.pid);
            let field_type = q.field_type_enum()?;
            let raw_value = submitted_by_pid.get(&q.pid).copied();

            match field_type {
                IntakeFieldType::ShortText => match raw_value {
                    None | Some(JsonValue::Null) => {
                        if q.is_required {
                            push_field_error(
                                &mut fields,
                                field_key,
                                "required",
                                "Vui lòng trả lời câu hỏi bắt buộc này.",
                            );
                        }
                    }
                    Some(JsonValue::String(raw)) => match clean_single_line(raw) {
                        Err(err_code) => {
                            let code = if err_code == NUL_MARKER {
                                "contains_nul"
                            } else {
                                "invalid_type"
                            };
                            push_field_error(
                                &mut fields,
                                field_key,
                                code,
                                "Câu trả lời không được chứa ký tự NUL.",
                            );
                        }
                        Ok(cleaned) if cleaned.is_empty() => {
                            if q.is_required {
                                push_field_error(
                                    &mut fields,
                                    field_key,
                                    "required",
                                    "Vui lòng trả lời câu hỏi bắt buộc này.",
                                );
                            }
                        }
                        Ok(cleaned) => {
                            if cleaned.chars().count() > INTAKE_SHORT_TEXT_MAX_CHARS {
                                push_field_error(
                                    &mut fields,
                                    field_key,
                                    "length",
                                    "Câu trả lời tối đa 500 ký tự.",
                                );
                            } else {
                                validated.push(ValidatedAnswer {
                                    question_id: q.id,
                                    question_pid: q.pid,
                                    field_type: q.field_type.clone(),
                                    answer_text: Some(cleaned),
                                    answer_options: None,
                                    answer_bool: None,
                                });
                            }
                        }
                    },
                    Some(_) => {
                        push_field_error(
                            &mut fields,
                            field_key,
                            "invalid_type",
                            "Giá trị trả lời phải là chuỗi văn bản.",
                        );
                    }
                },
                IntakeFieldType::SingleSelect => match raw_value {
                    None | Some(JsonValue::Null) => {
                        if q.is_required {
                            push_field_error(
                                &mut fields,
                                field_key,
                                "required",
                                "Vui lòng chọn một phương án.",
                            );
                        }
                    }
                    Some(JsonValue::String(raw)) => {
                        if raw.trim().is_empty() {
                            if q.is_required {
                                push_field_error(
                                    &mut fields,
                                    field_key,
                                    "required",
                                    "Vui lòng chọn một phương án.",
                                );
                            }
                        } else if q.options.iter().any(|opt| opt == raw) {
                            validated.push(ValidatedAnswer {
                                question_id: q.id,
                                question_pid: q.pid,
                                field_type: q.field_type.clone(),
                                answer_text: None,
                                answer_options: Some(vec![raw.clone()]),
                                answer_bool: None,
                            });
                        } else {
                            push_field_error(
                                &mut fields,
                                field_key,
                                "invalid_option",
                                "Phương án đã chọn không nằm trong danh sách hợp lệ.",
                            );
                        }
                    }
                    Some(_) => {
                        push_field_error(
                            &mut fields,
                            field_key,
                            "invalid_type",
                            "Giá trị trả lời phải là một chuỗi phương án.",
                        );
                    }
                },
                IntakeFieldType::MultiSelect => match raw_value {
                    None | Some(JsonValue::Null) => {
                        if q.is_required {
                            push_field_error(
                                &mut fields,
                                field_key,
                                "required",
                                "Vui lòng chọn ít nhất một phương án.",
                            );
                        }
                    }
                    Some(JsonValue::Array(items)) => {
                        if items.is_empty() {
                            if q.is_required {
                                push_field_error(
                                    &mut fields,
                                    field_key,
                                    "required",
                                    "Vui lòng chọn ít nhất một phương án.",
                                );
                            }
                        } else {
                            let mut selected_set = HashSet::new();
                            let mut has_error = false;
                            for elem in items {
                                let Some(s) = elem.as_str() else {
                                    push_field_error(
                                        &mut fields,
                                        &field_key,
                                        "invalid_type",
                                        "Mỗi phương án được chọn phải là chuỗi.",
                                    );
                                    has_error = true;
                                    break;
                                };
                                if !q.options.iter().any(|opt| opt == s) {
                                    push_field_error(
                                        &mut fields,
                                        &field_key,
                                        "invalid_option",
                                        "Có phương án không nằm trong danh sách hợp lệ.",
                                    );
                                    has_error = true;
                                    break;
                                }
                                selected_set.insert(s);
                            }
                            if !has_error {
                                let canonical: Vec<String> = q
                                    .options
                                    .iter()
                                    .filter(|opt| selected_set.contains(opt.as_str()))
                                    .cloned()
                                    .collect();
                                if canonical.len() > INTAKE_OPTIONS_MAX {
                                    push_field_error(
                                        &mut fields,
                                        field_key,
                                        "invalid_option",
                                        "Số lượng phương án vượt quá giới hạn cho phép.",
                                    );
                                } else {
                                    validated.push(ValidatedAnswer {
                                        question_id: q.id,
                                        question_pid: q.pid,
                                        field_type: q.field_type.clone(),
                                        answer_text: None,
                                        answer_options: Some(canonical),
                                        answer_bool: None,
                                    });
                                }
                            }
                        }
                    }
                    Some(_) => {
                        push_field_error(
                            &mut fields,
                            field_key,
                            "invalid_type",
                            "Giá trị trả lời phải là danh sách phương án.",
                        );
                    }
                },
                IntakeFieldType::Boolean => match raw_value {
                    None | Some(JsonValue::Null) => {
                        if q.is_required {
                            push_field_error(
                                &mut fields,
                                field_key,
                                "prerequisite_required",
                                "Bạn cần đánh dấu xác nhận điều kiện tham dự bắt buộc này.",
                            );
                        }
                    }
                    Some(JsonValue::Bool(b)) => {
                        if q.is_required && !b {
                            push_field_error(
                                &mut fields,
                                field_key,
                                "prerequisite_required",
                                "Bạn cần đánh dấu xác nhận điều kiện tham dự bắt buộc này.",
                            );
                        } else {
                            validated.push(ValidatedAnswer {
                                question_id: q.id,
                                question_pid: q.pid,
                                field_type: q.field_type.clone(),
                                answer_text: None,
                                answer_options: None,
                                answer_bool: Some(*b),
                            });
                        }
                    }
                    Some(_) => {
                        push_field_error(
                            &mut fields,
                            field_key,
                            "invalid_type",
                            "Giá trị trả lời phải là true hoặc false.",
                        );
                    }
                },
            }
        }

        finish_field_errors(fields)?;
        Ok(validated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_q(
        id: i64,
        pid: Uuid,
        field_type: &str,
        options: Vec<&str>,
        is_required: bool,
    ) -> Model {
        let now = Utc::now().fixed_offset();
        Model {
            id,
            pid,
            event_id: Some(1),
            event_pid: Uuid::new_v4(),
            label: format!("Question {id}"),
            help_text: None,
            field_type: field_type.to_string(),
            options: options.into_iter().map(str::to_string).collect(),
            is_required,
            display_order: i16::try_from(id).unwrap_or(0),
            status: "active".to_string(),
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn validate_submission_answers_handles_types_prerequisites_and_422() {
        let q_text = sample_q(1, Uuid::new_v4(), "short_text", vec![], false);
        let q_single = sample_q(2, Uuid::new_v4(), "single_select", vec!["A", "B"], true);
        let q_multi = sample_q(
            3,
            Uuid::new_v4(),
            "multi_select",
            vec!["Rust", "Docker", "SQL"],
            true,
        );
        let q_bool = sample_q(4, Uuid::new_v4(), "boolean", vec![], true);
        let questions = vec![
            q_text.clone(),
            q_single.clone(),
            q_multi.clone(),
            q_bool.clone(),
        ];

        // Unknown question -> 422 invalid_intake_questions.
        let unknown_pid = Uuid::new_v4();
        let err_422 = Model::validate_submission_answers(
            &questions,
            &[IntakeAnswerInput {
                question_id: unknown_pid,
                value: json!("x"),
            }],
            "answers.",
        )
        .unwrap_err();
        assert!(matches!(
            err_422,
            AppError::InvalidIntakeQuestions { question_ids } if question_ids == vec![unknown_pid]
        ));

        // Required boolean = false -> 400 prerequisite_required.
        let err_bool = Model::validate_submission_answers(
            &questions,
            &[
                IntakeAnswerInput {
                    question_id: q_single.pid,
                    value: json!("B"),
                },
                IntakeAnswerInput {
                    question_id: q_multi.pid,
                    value: json!(["SQL", "Rust", "SQL"]),
                },
                IntakeAnswerInput {
                    question_id: q_bool.pid,
                    value: json!(false),
                },
            ],
            "answers.",
        )
        .unwrap_err();
        match err_bool {
            AppError::ValidationFailed(val) => {
                let key = format!("answers.{}", q_bool.pid);
                assert_eq!(val[&key][0]["code"], "prerequisite_required");
            }
            other => panic!("unexpected: {other:?}"),
        }

        // Valid submission preserves canonical option order for multi_select and omits empty optional short_text.
        let ok = Model::validate_submission_answers(
            &questions,
            &[
                IntakeAnswerInput {
                    question_id: q_text.pid,
                    value: json!("   "),
                },
                IntakeAnswerInput {
                    question_id: q_single.pid,
                    value: json!("A"),
                },
                IntakeAnswerInput {
                    question_id: q_multi.pid,
                    value: json!(["SQL", "Rust", "SQL"]),
                },
                IntakeAnswerInput {
                    question_id: q_bool.pid,
                    value: json!(true),
                },
            ],
            "answers.",
        )
        .unwrap();
        assert_eq!(ok.len(), 3);
        assert_eq!(
            ok[1].answer_options.as_deref(),
            Some(["Rust".to_string(), "SQL".to_string()].as_slice())
        );
    }
}
