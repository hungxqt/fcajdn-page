//! Scoped capture of SQL completed by one SeaORM connection and its transactions.

use std::sync::{Arc, Mutex};

use sea_orm::DatabaseConnection;

#[derive(Debug)]
pub struct RecordedStatement {
    pub sql: String,
    pub failed: bool,
}

pub struct SqlCounter {
    statements: Arc<Mutex<Option<Vec<RecordedStatement>>>>,
}

impl SqlCounter {
    /// Attach to the connection handle before building the measured request router.
    /// Other handles cloned before attachment continue using the same pool without this callback.
    pub fn attach(db: &mut DatabaseConnection) -> Self {
        let counter = Self {
            statements: Arc::new(Mutex::new(None)),
        };
        let statements = Arc::clone(&counter.statements);
        db.set_metric_callback(move |info| {
            if let Some(recorded) = statements.lock().unwrap().as_mut() {
                recorded.push(RecordedStatement {
                    sql: info.statement.sql.clone(),
                    failed: info.failed,
                });
            }
        });
        counter
    }

    pub fn start(&self) {
        let mut guard = self.statements.lock().unwrap();
        assert!(guard.is_none(), "SQL measurement already active");
        *guard = Some(Vec::new());
    }

    pub fn stop(&self) -> Vec<RecordedStatement> {
        self.statements
            .lock()
            .unwrap()
            .take()
            .expect("SQL measurement must be active")
    }
}
