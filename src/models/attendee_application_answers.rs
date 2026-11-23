//! Immutable attendee application answers (`Finding 29`) plus zero-N+1 batch loading and
//! speaker fallback answer materialization (`API-17`, `API-18..25`, `API-36`, `API-39..41`,
//! `API-50..53`, `API-65..69`, `API-97`).

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait,
    FromQueryResult, QueryFilter, Statement, Value,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use uuid::Uuid;

pub use super::_entities::attendee_application_answers::{ActiveModel, Column, Entity, Model};
use super::{
    _entities::{event_intake_questions as q_entity, speaker_submission_fallbacks},
    event_intake_questions::IntakeFieldType,
};
use crate::{errors::AppError, views::intake_questions::ApplicationAnswerView};

/// Incoming answer payload item on `API-17`, `API-65`, `API-21`, and `API-24`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntakeAnswerInput {
    pub question_id: Uuid,
    pub value: JsonValue,
}

/// Validated typed answer ready for DB persistence or JSONB fallback storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedAnswer {
    pub question_id: i64,
    pub question_pid: Uuid,
    pub field_type: String,
    pub answer_text: Option<String>,
    pub answer_options: Option<Vec<String>>,
    pub answer_bool: Option<bool>,
}

impl ValidatedAnswer {
    #[must_use]
    pub fn to_stored_fallback(&self) -> StoredFallbackAnswer {
        StoredFallbackAnswer {
            question_id: self.question_id,
            question_pid: self.question_pid,
            field_type: self.field_type.clone(),
            answer_text: self.answer_text.clone(),
            answer_options: self.answer_options.clone(),
            answer_bool: self.answer_bool,
        }
    }
}

/// Pre-validated snapshot element persisted inside `speaker_submission_fallbacks.intake_answers`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredFallbackAnswer {
    pub question_id: i64,
    pub question_pid: Uuid,
    pub field_type: String,
    pub answer_text: Option<String>,
    pub answer_options: Option<Vec<String>>,
    pub answer_bool: Option<bool>,
}

#[derive(Debug, FromQueryResult)]
struct JoinedAnswerRow {
    application_id: i64,
    question_pid: Uuid,
    label: String,
    field_type: String,
    is_required: bool,
    status: String,
    answer_text: Option<String>,
    answer_options: Option<Vec<String>>,
    answer_bool: Option<bool>,
}

fn to_json_answer_value(
    field_type: &str,
    answer_text: Option<String>,
    answer_options: Option<Vec<String>>,
    answer_bool: Option<bool>,
) -> Option<JsonValue> {
    match field_type {
        "short_text" => answer_text.map(JsonValue::String),
        "single_select" => answer_options
            .and_then(|mut opts| opts.drain(..).next())
            .map(JsonValue::String),
        "multi_select" => answer_options.map(|opts| {
            JsonValue::Array(opts.into_iter().map(JsonValue::String).collect())
        }),
        "boolean" => answer_bool.map(JsonValue::Bool),
        _ => None,
    }
}

fn fallback_answer_satisfies_shape(
    question: &q_entity::Model,
    item: &StoredFallbackAnswer,
) -> Option<(Option<String>, Option<Vec<String>>, Option<bool>)> {
    let ft = question.field_type.parse::<IntakeFieldType>().ok()?;
    match ft {
        IntakeFieldType::ShortText => {
            let text = item.answer_text.as_deref()?.trim();
            if text.is_empty() || text.chars().count() > 500 {
                return None;
            }
            Some((Some(text.to_string()), None, None))
        }
        IntakeFieldType::SingleSelect => {
            let opts = item.answer_options.as_ref()?;
            if opts.len() != 1 || opts[0].is_empty() {
                return None;
            }
            Some((None, Some(opts.clone()), None))
        }
        IntakeFieldType::MultiSelect => {
            let opts = item.answer_options.as_ref()?;
            if opts.is_empty() || opts.len() > 20 || opts.iter().any(String::is_empty) {
                return None;
            }
            Some((None, Some(opts.clone()), None))
        }
        IntakeFieldType::Boolean => {
            let b = item.answer_bool?;
            Some((None, None, Some(b)))
        }
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Insert validated answers inside the same transaction as `attendee_applications`
    /// (`API-17`, `API-65`). Executes zero queries when `answers` is empty.
    ///
    /// # Errors
    /// A database error.
    pub async fn insert_batch_in_tx(
        tx: &DatabaseTransaction,
        application_id: i64,
        answers: &[ValidatedAnswer],
    ) -> Result<(), AppError> {
        if answers.is_empty() {
            return Ok(());
        }
        let now = Utc::now().fixed_offset();
        let models: Vec<ActiveModel> = answers
            .iter()
            .map(|ans| ActiveModel {
                application_id: ActiveValue::Set(application_id),
                question_id: ActiveValue::Set(ans.question_id),
                answer_text: ActiveValue::Set(ans.answer_text.clone()),
                answer_options: ActiveValue::Set(ans.answer_options.clone()),
                answer_bool: ActiveValue::Set(ans.answer_bool),
                created_at: ActiveValue::Set(now),
                ..Default::default()
            })
            .collect();
        Entity::insert_many(models).exec(tx).await?;
        Ok(())
    }

    /// Materialize stored speaker fallback answers when `API-41` (`admin_reject`) activates
    /// an attendee application. Loads both `active` and `archived` questions on `event_pid`
    /// and ignores out-of-event/archived requirements so mid-event question edits never fail
    /// fallback activation.
    ///
    /// # Errors
    /// A database error on insert.
    pub async fn materialize_from_fallback(
        tx: &DatabaseTransaction,
        application_id: i64,
        event_pid: Uuid,
        intake_answers: &JsonValue,
    ) -> Result<usize, AppError> {
        let Ok(stored) = serde_json::from_value::<Vec<StoredFallbackAnswer>>(intake_answers.clone())
        else {
            return Ok(0);
        };
        if stored.is_empty() {
            return Ok(0);
        }

        let mut seen_qids = HashSet::with_capacity(stored.len());
        let mut unique_items = Vec::with_capacity(stored.len());
        for item in stored {
            if seen_qids.insert(item.question_id) {
                unique_items.push(item);
            }
        }
        let q_ids: Vec<i64> = seen_qids.into_iter().collect();
        let questions_by_id: HashMap<i64, q_entity::Model> = q_entity::Entity::find()
            .filter(q_entity::Column::EventPid.eq(event_pid))
            .filter(q_entity::Column::Id.is_in(q_ids))
            .all(tx)
            .await?
            .into_iter()
            .map(|q| (q.id, q))
            .collect();

        let now = Utc::now().fixed_offset();
        let mut models = Vec::new();
        for item in unique_items {
            let Some(question) = questions_by_id.get(&item.question_id) else {
                continue;
            };
            if let Some((answer_text, answer_options, answer_bool)) =
                fallback_answer_satisfies_shape(question, &item)
            {
                models.push(ActiveModel {
                    application_id: ActiveValue::Set(application_id),
                    question_id: ActiveValue::Set(question.id),
                    answer_text: ActiveValue::Set(answer_text),
                    answer_options: ActiveValue::Set(answer_options),
                    answer_bool: ActiveValue::Set(answer_bool),
                    created_at: ActiveValue::Set(now),
                    ..Default::default()
                });
            }
        }

        let inserted = models.len();
        if inserted == 0 {
            return Ok(0);
        }
        Entity::insert_many(models)
            .on_conflict_do_nothing()
            .exec(tx)
            .await?;
        Ok(inserted)
    }

    /// Batch-load `ApplicationAnswerView` vectors for a slice of `attendee_applications.id` in
    /// **1 SQL `JOIN` query** (`0` N+1 queries). Returns empty map immediately if `application_ids`
    /// is empty.
    ///
    /// # Errors
    /// A database error.
    pub async fn find_views_by_application_ids<C: ConnectionTrait>(
        db: &C,
        application_ids: &[i64],
    ) -> Result<HashMap<i64, Vec<ApplicationAnswerView>>, AppError> {
        if application_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = JoinedAnswerRow::find_by_statement(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT aaa.application_id,
                    q.pid AS question_pid,
                    q.label,
                    q.field_type,
                    q.is_required,
                    q.status,
                    aaa.answer_text,
                    aaa.answer_options,
                    aaa.answer_bool
               FROM attendee_application_answers aaa
               JOIN event_intake_questions q ON q.id = aaa.question_id
              WHERE aaa.application_id = ANY($1::bigint[])
              ORDER BY aaa.application_id ASC,
                       CASE WHEN q.status = 'active' THEN 0 ELSE 1 END ASC,
                       q.display_order ASC,
                       q.id ASC",
            vec![Value::from(application_ids.to_vec())],
        ))
        .all(db)
        .await?;

        let mut map: HashMap<i64, Vec<ApplicationAnswerView>> = HashMap::new();
        for row in rows {
            if let Some(value) = to_json_answer_value(
                &row.field_type,
                row.answer_text,
                row.answer_options,
                row.answer_bool,
            ) {
                map.entry(row.application_id)
                    .or_default()
                    .push(ApplicationAnswerView {
                        question_id: row.question_pid,
                        label: row.label,
                        field_type: row.field_type,
                        is_required: row.is_required,
                        status: row.status,
                        value,
                    });
            }
        }
        Ok(map)
    }

    /// Batch-resolve stored fallback answers into display `ApplicationAnswerView` vectors keyed by
    /// `submission_id` in at most **1 SQL query** (`API-21..25`, `API-39..41`).
    ///
    /// # Errors
    /// A database error.
    pub async fn find_fallback_views_by_fallbacks<C: ConnectionTrait>(
        db: &C,
        fallbacks: &[&speaker_submission_fallbacks::Model],
    ) -> Result<HashMap<i64, Vec<ApplicationAnswerView>>, AppError> {
        if fallbacks.is_empty() {
            return Ok(HashMap::new());
        }

        let mut parsed_by_sub: Vec<(i64, Vec<StoredFallbackAnswer>)> =
            Vec::with_capacity(fallbacks.len());
        let mut q_ids = Vec::new();
        let mut seen_qids = HashSet::new();

        for fb in fallbacks {
            if let Ok(items) =
                serde_json::from_value::<Vec<StoredFallbackAnswer>>(fb.intake_answers.clone())
            {
                if !items.is_empty() {
                    for item in &items {
                        if seen_qids.insert(item.question_id) {
                            q_ids.push(item.question_id);
                        }
                    }
                    parsed_by_sub.push((fb.submission_id, items));
                }
            }
        }

        if parsed_by_sub.is_empty() {
            return Ok(HashMap::new());
        }

        let questions_by_id: HashMap<i64, q_entity::Model> = q_entity::Entity::find()
            .filter(q_entity::Column::Id.is_in(q_ids))
            .all(db)
            .await?
            .into_iter()
            .map(|q| (q.id, q))
            .collect();

        let mut map = HashMap::with_capacity(parsed_by_sub.len());
        for (sub_id, items) in parsed_by_sub {
            let mut sortable: Vec<(bool, i16, i64, ApplicationAnswerView)> =
                Vec::with_capacity(items.len());
            for item in items {
                let Some(q) = questions_by_id.get(&item.question_id) else {
                    continue;
                };
                if let Some(value) = to_json_answer_value(
                    &q.field_type,
                    item.answer_text,
                    item.answer_options,
                    item.answer_bool,
                ) {
                    sortable.push((
                        q.status != "active",
                        q.display_order,
                        q.id,
                        ApplicationAnswerView {
                            question_id: q.pid,
                            label: q.label.clone(),
                            field_type: q.field_type.clone(),
                            is_required: q.is_required,
                            status: q.status.clone(),
                            value,
                        },
                    ));
                }
            }
            sortable.sort_by_key(|(archived, order, id, _)| (*archived, *order, *id));
            map.insert(
                sub_id,
                sortable.into_iter().map(|(_, _, _, v)| v).collect(),
            );
        }
        Ok(map)
    }
}
