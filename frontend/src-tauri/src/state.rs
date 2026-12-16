use ru_meet_storage::{Error, MigrateError, Storage};
use serde::Serialize;
use std::sync::Mutex;

pub struct AppState {
    pub db_manager: Storage,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DatabaseStartupError {
    IncompatibleSchema { migration: i64 },
    Unavailable { message: String },
}

impl From<Error> for DatabaseStartupError {
    fn from(error: Error) -> Self {
        if let Error::Migrate(migration_error) = &error {
            if let MigrateError::VersionMissing(migration) | MigrateError::VersionTooNew(migration, _) =
                migration_error.as_ref()
            {
                return Self::IncompatibleSchema {
                    migration: *migration,
                };
            }
        }
        Self::Unavailable {
            message: error.to_string(),
        }
    }
}

#[derive(Default)]
pub struct DatabaseStartupStatus {
    error: Mutex<Option<DatabaseStartupError>>,
}

impl DatabaseStartupStatus {
    pub fn set_error(&self, error: DatabaseStartupError) {
        if let Ok(mut value) = self.error.lock() {
            *value = Some(error);
        }
    }

    pub fn error(&self) -> Option<DatabaseStartupError> {
        self.error.lock().ok().and_then(|value| value.clone())
    }

    pub fn clear(&self) {
        if let Ok(mut value) = self.error.lock() {
            *value = None;
        }
    }
}
