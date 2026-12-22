//! The engine's log stream: frames of eight bytes of header (which stream, then the length
//! as four bytes, big end first) and that many bytes of output.

use super::{ContainerError, refusal};
use wire::StreamReply;

const HEADER: usize = 8;
/// A frame longer than this is not one the engine sends.
const LONGEST: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogPiece {
    /// From the error output rather than the ordinary one.
    pub from_errors: bool,
    pub bytes: Vec<u8>,
}

/// Takes the first whole frame off the front of `buffer`, when there is one.
fn take_frame(buffer: &mut Vec<u8>) -> Result<Option<LogPiece>, ContainerError> {
    let Some(header) = buffer.first_chunk::<HEADER>() else {
        return Ok(None);
    };
    let [stream, 0, 0, 0, a, b, c, d] = *header else {
        return Err(super::unreadable("a log header"));
    };
    let length = usize::try_from(u32::from_be_bytes([a, b, c, d])).unwrap_or(usize::MAX);
    if stream > 2 || length > LONGEST {
        return Err(super::unreadable("a log header"));
    }
    if buffer.len() < HEADER + length {
        return Ok(None);
    }
    let bytes = buffer.drain(..HEADER + length).skip(HEADER).collect();
    Ok(Some(LogPiece {
        from_errors: stream == 2,
        bytes,
    }))
}

pub struct LogStream {
    reply: StreamReply,
    buffer: Vec<u8>,
}

impl std::fmt::Debug for LogStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogStream").finish_non_exhaustive()
    }
}

impl LogStream {
    pub(super) fn new(mut reply: StreamReply) -> Result<LogStream, ContainerError> {
        if reply.status != 200 {
            let body = reply.next_chunk().ok().flatten().unwrap_or_default();
            return Err(refusal(reply.status, &body));
        }
        Ok(LogStream {
            reply,
            buffer: Vec::new(),
        })
    }

    /// The next piece of output, `None` when the container's output has ended. Blocks.
    pub fn next_piece(&mut self) -> Result<Option<LogPiece>, ContainerError> {
        loop {
            if let Some(piece) = take_frame(&mut self.buffer)? {
                return Ok(Some(piece));
            }
            match self.reply.next_chunk() {
                Ok(Some(more)) => self.buffer.extend_from_slice(&more),
                Ok(None) if self.buffer.is_empty() => return Ok(None),
                Ok(None) => return Err(ContainerError::Cut("part of a line is missing".into())),
                Err(e) => return Err(ContainerError::Cut(e.to_string())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn fuzz_log_frames(bytes in proptest::collection::vec(any::<u8>(), 0..600)) {
            let mut buffer = bytes.clone();
            while let Ok(Some(piece)) = take_frame(&mut buffer) {
                prop_assert!(piece.bytes.len() <= bytes.len());
            }
        }

        #[test]
        fn fuzz_log_frames_split_anywhere(
            parts in proptest::collection::vec((0_u8..3, proptest::collection::vec(any::<u8>(), 0..40)), 0..6),
            step in 1_usize..20,
        ) {
            let mut stream = Vec::new();
            for (kind, data) in &parts {
                stream.extend([*kind, 0, 0, 0]);
                stream.extend(u32::try_from(data.len()).unwrap().to_be_bytes());
                stream.extend(data);
            }
            let mut buffer = Vec::new();
            let mut seen = Vec::new();
            for chunk in stream.chunks(step) {
                buffer.extend_from_slice(chunk);
                while let Some(piece) = take_frame(&mut buffer).unwrap() {
                    seen.push(piece.bytes);
                }
            }
            let sent: Vec<_> = parts.into_iter().map(|(_, data)| data).collect();
            prop_assert_eq!(seen, sent);
        }
    }
}
