//! A container with a terminal: a program that asks a person something runs in one. Its
//! output is read as it comes, input is written while it does, and it is always removed.

use super::{
    ContainerEngine, ContainerError, ContainerId, ContainerSpec, Created, Method, decode, refusal,
};
use std::time::Duration;
use wire::{Client, Duplex, DuplexSender, Outgoing, Piece, Target, Upgrade};

/// What [`Terminal::output`] found. `Quiet` means it is still running.
pub type TerminalOutput = Piece;

/// The running container. Dropping it removes the container, whatever state it is in.
#[derive(Debug)]
pub struct Terminal {
    made: Made,
    stream: Duplex,
}

/// The writing side of a terminal, usable from another thread. What is typed is in no error
/// and no debug text.
#[derive(Clone, Debug)]
pub struct TerminalInput(DuplexSender);

impl TerminalInput {
    /// Types these bytes; a line is ended with `\r`.
    pub fn write(&self, bytes: &[u8]) -> Result<(), ContainerError> {
        self.0
            .send(bytes)
            .map_err(|e| ContainerError::Cut(e.to_string()))
    }
}

/// A container that exists; removed when dropped.
#[derive(Debug)]
struct Made {
    calls: Client,
    target: Target,
    id: ContainerId,
    removed: bool,
}

impl Made {
    fn remove(&mut self) -> Result<(), ContainerError> {
        let path = format!("/containers/{}?force=true&v=true", self.id.as_str());
        let mut request = Outgoing::get(&ContainerEngine::versioned(&path));
        request.method = Method::Delete;
        let reply = self
            .calls
            .send(&self.target, request)
            .map_err(|e| ContainerError::Unreachable(e.to_string()))?;
        if !matches!(reply.status, 204 | 404) {
            return Err(refusal(reply.status, &reply.body));
        }
        self.removed = true;
        Ok(())
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // A container that stays behind carries the labels the clean-up looks for.
        if !self.removed {
            let _ = self.remove();
        }
    }
}

impl ContainerEngine {
    /// Makes a container with a terminal, attaches to it and starts it, so that no output is
    /// missed. A container that was made is removed again when a later step fails.
    pub fn open_terminal(&self, spec: &ContainerSpec) -> Result<Terminal, ContainerError> {
        let body = spec.terminal_request(&self.data, &self.instance)?;
        let (_, answer) = self.call(Method::Post, "/containers/create", Some(body), &[201])?;
        let created: Created = decode(&answer, "a new container")?;
        let made = Made {
            calls: self.calls.clone(),
            target: self.target.clone(),
            id: ContainerId::parse(&created.id)?,
            removed: false,
        };
        let stream = self.attach(&made.id)?;
        self.start(&made.id)?;
        Ok(Terminal { made, stream })
    }

    fn attach(&self, id: &ContainerId) -> Result<Duplex, ContainerError> {
        let path = format!(
            "/containers/{}/attach?stream=true&stdin=true&stdout=true&stderr=true",
            id.as_str()
        );
        let mut request = Outgoing::get(&Self::versioned(&path));
        request.method = Method::Post;
        request.headers.add("connection", "Upgrade");
        request.headers.add("upgrade", "tcp");
        match self.calls.upgrade(&self.target, request) {
            Ok(Upgrade::Open(stream)) => Ok(stream),
            Ok(Upgrade::Refused(reply)) => Err(refusal(reply.status, &reply.body)),
            Err(e) => Err(ContainerError::Unreachable(e.to_string())),
        }
    }
}

impl Terminal {
    /// For [`ContainerEngine::wait`], which tells how the program ended.
    pub fn id(&self) -> &ContainerId {
        &self.made.id
    }

    pub fn input(&self) -> TerminalInput {
        TerminalInput(self.stream.sender())
    }

    /// The next output, waiting at most `wait`. The error output is mixed into it.
    pub fn output(&mut self, wait: Duration) -> Result<TerminalOutput, ContainerError> {
        self.stream
            .next_piece(wait)
            .map_err(|e| ContainerError::Cut(e.to_string()))
    }

    /// Stops and removes the container, and says whether that worked.
    pub fn end(mut self) -> Result<(), ContainerError> {
        self.made.remove()
    }
}
