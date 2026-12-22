//! Every refusal the interface makes: a status, a stable code and one plain sentence.

use domain::command::{Refusal, RefusalCode};
use engine::EngineError;
use serde_json::{Map, Value, json};
use store::StoreError;

#[derive(Clone, Debug, PartialEq)]
pub struct ApiError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
    /// More fields of the body (`problems`, `ticket`).
    pub extra: Map<String, Value>,
}

impl ApiError {
    pub fn new(status: u16, code: &'static str, message: impl Into<String>) -> ApiError {
        ApiError {
            status,
            code,
            message: message.into(),
            extra: Map::new(),
        }
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> ApiError {
        ApiError::new(400, "bad_request", message)
    }

    pub(crate) fn not_found(message: impl Into<String>) -> ApiError {
        ApiError::new(404, "not_found", message)
    }

    pub(crate) fn conflict(message: impl Into<String>) -> ApiError {
        ApiError::new(409, "conflict", message)
    }

    pub fn server(message: impl Into<String>) -> ApiError {
        ApiError::new(500, "server_error", message)
    }

    pub(crate) fn forbidden() -> ApiError {
        ApiError::new(403, "forbidden", "That is not allowed with this sign-in.")
    }

    pub(crate) fn too_large() -> ApiError {
        ApiError::new(
            413,
            "bad_request",
            "That is bigger than what is accepted here.",
        )
    }

    /// 422 with each problem against its key.
    pub fn invalid(problems: &[(String, String)]) -> ApiError {
        let mut error = ApiError::new(422, "validation_failed", "Some values are not right.");
        let list: Vec<Value> = problems
            .iter()
            .map(|(key, message)| json!({ "key": key, "message": message }))
            .collect();
        error
            .extra
            .insert("problems".to_string(), Value::Array(list));
        error
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> ApiError {
        self.extra.insert(key.to_string(), value.into());
        self
    }

    pub fn body(&self) -> Value {
        let mut body = self.extra.clone();
        body.insert("code".to_string(), Value::String(self.code.to_string()));
        body.insert("message".to_string(), Value::String(self.message.clone()));
        Value::Object(body)
    }
}

/// A domain refusal in the interface's codes and words.
impl From<&Refusal> for ApiError {
    fn from(refusal: &Refusal) -> ApiError {
        use RefusalCode as R;
        let (status, code, message) = match refusal.code {
            R::UnknownProject => (404, "not_found", "There is no such project."),
            R::UnknownTicket => (404, "not_found", "There is no such request."),
            R::UnknownRun | R::UnknownStep | R::UnknownAttempt => {
                (404, "not_found", "There is no such piece of work.")
            }
            R::UnknownRunner => (404, "not_found", "There is no such worker."),
            R::UnknownEffect => (404, "not_found", "There is no such action."),
            R::UnknownIncident => (404, "not_found", "There is no such problem."),
            R::UnknownService => (404, "not_found", "There is no such service."),
            R::UnknownSchedule => (404, "not_found", "There is no such schedule."),
            R::UnknownDraft => (404, "not_found", "There is no such draft."),
            R::UnknownPipeline => (
                404,
                "not_found",
                "This project has no steps with that name.",
            ),
            R::ProjectExists => (409, "project_exists", "That project is already added."),
            R::NotReady => (
                422,
                "validation_failed",
                "The request is not complete enough to start.",
            ),
            R::InvalidManifest => (422, "validation_failed", "The project setup is not valid."),
            R::InvalidPolicy => (422, "validation_failed", "A setting is not valid."),
            R::InvalidRequest => (400, "bad_request", "That cannot be asked for in this way."),
            R::WrongState => (
                409,
                "conflict",
                "That can no longer be done, because it has moved on.",
            ),
            R::NotAQuestion => (409, "conflict", "That is not a question."),
            R::BadAnswer => (400, "bad_request", "That is not one of the choices."),
            R::NotAnApproval => (409, "conflict", "There is nothing to approve there."),
            R::WrongRunner => (403, "forbidden", "Another worker holds that work."),
            R::AttemptFinished => (409, "conflict", "That work has already ended."),
            R::ReportMismatch => (
                409,
                "conflict",
                "That report does not fit the work that was given.",
            ),
            R::Inconsistent => (
                500,
                "server_error",
                "The records disagree, so nothing was done.",
            ),
        };
        ApiError::new(status, code, message)
    }
}

impl From<EngineError> for ApiError {
    fn from(error: EngineError) -> ApiError {
        let message = error.plain();
        match error {
            EngineError::KeyConflict => ApiError::conflict(message),
            EngineError::Stopped => ApiError::new(503, "kernel_not_ready", message),
            EngineError::NotSaved(_)
            | EngineError::Unreadable(_)
            | EngineError::BadSavedAnswer
            | EngineError::Interrupted => ApiError::server(message),
        }
    }
}

impl From<StoreError> for ApiError {
    fn from(error: StoreError) -> ApiError {
        ApiError::server(error.plain())
    }
}
