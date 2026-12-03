use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct AppError {
    pub message: String,
}

/// Centralized mechanism responsible for collecting, cataloging,
/// and dispatching application errors to the user interface.
#[derive(Clone)]
pub struct ErrorHandler {
    errors: Arc<Mutex<BTreeMap<usize, AppError>>>,
    next_id: Arc<Mutex<usize>>,
}

impl ErrorHandler {
    pub fn new() -> Self {
        Self {
            errors: Arc::new(Mutex::new(BTreeMap::new())),
            next_id: Arc::new(Mutex::new(1)),
        }
    }

    /// Logs a new error with an auto-incrementing ID.
    pub fn report_simple(&self, message: impl Into<String>) -> usize {
        let mut next = self.next_id.lock();
        let id = *next;
        *next += 1;

        let msg = message.into();

        tracing::error!("[Error #{id}] {msg}");

        let err = AppError { message: msg };

        self.errors.lock().insert(id, err);
        id
    }

    /// Dismisses a specific error by ID.
    pub fn dismiss(&self, id: usize) {
        self.errors.lock().remove(&id);
    }

    /// Clears all cataloged errors.
    pub fn clear_all(&self) {
        self.errors.lock().clear();
    }

    /// Retrieves a snapshot of all current active errors.
    pub fn get_all_errors(&self) -> Vec<AppError> {
        self.errors.lock().values().cloned().collect()
    }

    /// Checks if any errors are actively unaddressed.
    pub fn has_errors(&self) -> bool {
        !self.errors.lock().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::ErrorHandler;

    #[test]
    fn errors_can_be_reported_and_dismissed_individually() {
        let handler = ErrorHandler::new();
        let first = handler.report_simple("first");
        let second = handler.report_simple("second");
        assert_ne!(first, second);
        handler.dismiss(first);
        assert_eq!(handler.get_all_errors()[0].message, "second");
        handler.clear_all();
        assert!(!handler.has_errors());
    }
}
