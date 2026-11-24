//! Immutable attendee application answers (`Finding 29`) plus zero-N+1 batch loading
//! (`API-17`, `API-18..25`, `API-50..53`, `API-97`).

use std::collections::HashMap;

use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, FromQueryResult,
    Statement, Value,
};
use serde::Deserialize;
use serde_json::Value as JsonValue;
use uuid::Uuid;

pub use super::_entities::attendee_application_answers::{ActiveModel, Column, Entity, Model};
use crate::{errors::AppError, views::intake_questions::ApplicationAnswerView};

/// Incoming answer payload item on `API-17`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IntakeAnswerInput {
    pub question_id: Uuid,
    pub value: JsonValue,
}

/// Validated typed answer ready for DB persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedAnswer {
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
        "multi_select" => answer_options
            .map(|opts| JsonValue::Array(opts.into_iter().map(JsonValue::String).collect())),
        "boolean" => answer_bool.map(JsonValue::Bool),
        _ => None,
    }
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Insert validated answers inside the same transaction as `attendee_applications`
    /// (`API-17`). Executes zero queries when `answers` is empty.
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
}
