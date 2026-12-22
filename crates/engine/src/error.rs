//! What can go wrong in the engine, in words a person can read (spec 11-app.md U2, U3).
//! A refusal by the domain is not an error: it comes back as `Reply::Refused`, unchanged.

use std::fmt;
use store::StoreError;

#[derive(Debug)]
pub enum EngineError {
    /// The command was understood but could not be saved, so it was not done and the
    /// working copy was read back from the disk.
    NotSaved(StoreError),
    /// The saved records could not be read.
    Unreadable(StoreError),
    /// The request number was used before for a different request.
    KeyConflict,
    /// A saved answer to an earlier request could not be understood.
    BadSavedAnswer,
    /// The engine has been stopped (or, in a simulation, crashed).
    Stopped,
    /// The rules of the program stopped half way through the command (a fault of the program,
    /// not of the request). Nothing was done and nothing was saved; an incident was recorded.
    Interrupted,
}

impl EngineError {
    /// One sentence in plain words.
    pub fn plain(&self) -> String {
        match self {
            EngineError::NotSaved(e) => {
                format!(
                    "Nothing was done, because it could not be saved. {}",
                    e.plain()
                )
            }
            EngineError::Unreadable(e) => e.plain(),
            EngineError::KeyConflict => {
                "That request number was already used for a different request, so nothing was done."
                    .to_string()
            }
            EngineError::BadSavedAnswer => {
                "That request was carried out before, but its saved answer cannot be read."
                    .to_string()
            }
            EngineError::Stopped => "The program is stopping, so nothing was done.".to_string(),
            EngineError::Interrupted => "The program hit a fault of its own while doing that, so nothing was done. The fault was kept for a person to look at.".to_string(),
        }
    }

    /// The technical part, for logs.
    pub fn detail(&self) -> Option<String> {
        match self {
            EngineError::NotSaved(e) | EngineError::Unreadable(e) => e.detail(),
            EngineError::KeyConflict
            | EngineError::BadSavedAnswer
            | EngineError::Stopped
            | EngineError::Interrupted => None,
        }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.plain())
    }
}

impl std::error::Error for EngineError {}

pub type Result<T> = std::result::Result<T, EngineError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_reads_as_one_plain_sentence() {
        let all = [
            EngineError::NotSaved(StoreError::DiskFull),
            EngineError::Unreadable(StoreError::NotOurs),
            EngineError::KeyConflict,
            EngineError::BadSavedAnswer,
            EngineError::Stopped,
            EngineError::Interrupted,
        ];
        for e in all {
            let text = e.to_string();
            assert!(text.ends_with('.'), "{text}");
            for banned in ["transaction", "SQL", "persist", "mutex", "panic", "outbox"] {
                assert!(!text.contains(banned), "{text}");
            }
        }
    }
}
