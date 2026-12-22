//! The one error type of the crate. Each variant says which side failed.

use std::fmt;

/// What went wrong, and on whose side.
#[derive(Debug)]
pub enum WireError {
    /// This process could not start listening (address in use, no permission, bad path).
    Listen(String),
    /// This process could not reach the other side.
    Connect(String),
    /// The secure handshake failed or the other side's certificate was refused.
    Tls(String),
    /// A time limit ran out. The text names which step was waiting.
    Timeout(&'static str),
    /// The other side sent something that is not valid HTTP, or hung up early.
    Remote(String),
    /// What the caller handed in cannot be sent (bad method, header or address).
    Input(String),
    /// A message went over a size limit. The number is the limit in bytes.
    TooLarge(usize),
    /// This transport does not exist on this kind of computer.
    Unsupported(&'static str),
    /// The server's own machinery failed (thread, runtime).
    Internal(String),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Listen(m) => write!(f, "could not start listening: {m}"),
            Self::Connect(m) => write!(f, "could not connect: {m}"),
            Self::Tls(m) => write!(f, "the secure connection failed: {m}"),
            Self::Timeout(step) => write!(f, "timed out while {step}"),
            Self::Remote(m) => write!(f, "the other side failed: {m}"),
            Self::Input(m) => write!(f, "cannot send this: {m}"),
            Self::TooLarge(n) => write!(f, "the message is larger than the limit of {n} bytes"),
            Self::Unsupported(m) => write!(f, "not available here: {m}"),
            Self::Internal(m) => write!(f, "internal failure: {m}"),
        }
    }
}

impl std::error::Error for WireError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_reads_as_a_sentence_that_names_the_side() {
        let all = [
            WireError::Listen("a".into()),
            WireError::Connect("a".into()),
            WireError::Tls("a".into()),
            WireError::Timeout("waiting for the answer"),
            WireError::Remote("a".into()),
            WireError::Input("a".into()),
            WireError::TooLarge(5),
            WireError::Unsupported("pipes"),
            WireError::Internal("a".into()),
        ];
        for e in all {
            let text = e.to_string();
            assert!(text.len() > 10, "{text}");
            assert!(!text.contains("hyper") && !text.contains("tokio"), "{text}");
        }
    }
}
