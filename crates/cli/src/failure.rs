//! How a command ends when it does not succeed. Exit codes: 0 done, 1 a check failed or the
//! kernel said no, 2 the command was wrong or broke, 3 a restart is needed to finish setup.

pub const FAILED: u8 = 1;
pub const BROKE: u8 = 2;
pub const RESTART: u8 = 3;

#[derive(Debug)]
pub struct Failure {
    pub code: u8,
    /// Empty when what there was to say has been printed already.
    pub message: String,
}

impl Failure {
    pub fn refused(message: impl Into<String>) -> Failure {
        Failure {
            code: FAILED,
            message: message.into(),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Failure {
        Failure {
            code: BROKE,
            message,
        }
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Failure {
        Failure::from(message.to_string())
    }
}
