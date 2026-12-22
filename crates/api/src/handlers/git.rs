//! Git over HTTP for workers of their own (ADR 0014). Who may do what is decided here from
//! the store, before git starts: a worker reads the saved code of a project only while it
//! holds work in it, and writes only the branch of a request it holds work for.

use super::worker::token;
use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use adapters::repos::Repos;
use adapters::smart_http::{GitRequest, serve_git};
use domain::types::{ProjectId, RunnerId, TicketId};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

/// Requests of git answered at the same time: each may hold a few hundred MiB.
pub(crate) const GIT_AT_ONCE: usize = 2;
/// Requests that may wait for a turn. Each holds one of the listener's threads, which the
/// heartbeats of every worker need too.
pub(crate) const GIT_WAITING: usize = 16;
/// How long a request waits for its turn.
const TURN_WAIT: Duration = Duration::from_secs(60);
/// How long one request of git may take.
const GIT_LIMIT: Duration = Duration::from_secs(600);

/// A fixed number of places, and a short line of those who wait for one.
pub struct Slots {
    /// Places free, and requests waiting.
    free: Mutex<(usize, usize)>,
    freed: Condvar,
    line: usize,
}

/// One taken place, given back when dropped.
struct Slot<'a>(&'a Slots);

impl Slots {
    pub fn new(places: usize, line: usize) -> Self {
        Self {
            free: Mutex::new((places, 0)),
            freed: Condvar::new(),
            line,
        }
    }

    fn take(&self, wait: Duration) -> Option<Slot<'_>> {
        let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        if free.0 == 0 {
            if free.1 >= self.line {
                return None;
            }
            free.1 += 1;
            (free, _) = self
                .freed
                .wait_timeout_while(free, wait, |free| free.0 == 0)
                .unwrap_or_else(PoisonError::into_inner);
            free.1 -= 1;
        }
        free.0 = free.0.checked_sub(1)?;
        Some(Slot(self))
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.free.lock().unwrap_or_else(PoisonError::into_inner).0 += 1;
        self.0.freed.notify_one();
    }
}

/// The requests this worker holds work for in the project; refused when it holds none.
/// Adds the ids of that work to the log line.
fn held(
    app: &App,
    call: &mut Call,
    project: &ProjectId,
    runner: &RunnerId,
) -> Result<Vec<TicketId>, ApiError> {
    let work = app.engine.read(|s| {
        s.attempts()
            .values()
            .filter(|a| a.runner == *runner && a.project == *project)
            .filter(|a| a.is_live() && !a.cancel)
            .map(|a| (a.id, a.step, a.run, a.ticket.clone()))
            .collect::<Vec<_>>()
    });
    if work.is_empty() {
        return Err(ApiError::forbidden());
    }
    let mut tickets = Vec::new();
    for (attempt, step, run, ticket) in work {
        call.concerns("attempt", attempt);
        call.concerns("step", step);
        call.concerns("run", run);
        if let Some(ticket) = ticket {
            call.concerns("ticket", &ticket);
            tickets.push(ticket);
        }
    }
    Ok(tickets)
}

/// The worker that calls and the project it names.
fn asked(call: &mut Call) -> Result<(RunnerId, ProjectId), ApiError> {
    let runner = token(call)?.runner.ok_or_else(ApiError::forbidden)?;
    call.concerns("runner", &runner);
    let repository = call.param("repository").to_string();
    let project = repository
        .strip_suffix(".git")
        .and_then(|name| ProjectId::parse(name).ok())
        .ok_or_else(|| ApiError::not_found("There is no such project."))?;
    Ok((runner, project))
}

/// Asked before anything of the request is read from the worker.
pub fn may(app: &App, call: &mut Call) -> Result<(), ApiError> {
    let (runner, project) = asked(call)?;
    held(app, call, &project, &runner).map(|_| ())
}

fn serve(app: &App, call: &mut Call, method: &str, rest: &str) -> Result<Answer, ApiError> {
    let (runner, project) = asked(call)?;
    let _turn = app
        .git
        .take(TURN_WAIT)
        .ok_or_else(|| ApiError::new(503, "busy", "The server is busy. Try again in a moment."))?;
    // Looked at after the wait: the work may have ended while the body arrived or waited.
    let push = held(app, call, &project, &runner)?;
    let repos = Repos::new(&app.config.root, GIT_LIMIT);
    let path = format!("/{project}.git/{rest}");
    let query = call
        .query
        .get("service")
        .map_or_else(String::new, |s| format!("service={s}"));
    let body = std::mem::take(&mut call.body);
    let request = GitRequest {
        method,
        path: &path,
        query: &query,
        content_type: call.headers.get("content-type"),
        content_encoding: call.headers.get("content-encoding"),
        protocol: call.headers.get("git-protocol"),
        body,
    };
    Ok(Answer::Git(serve_git(&repos, request, &push)))
}

pub(crate) fn advertise(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    serve(app, call, "GET", "info/refs")
}

pub(crate) fn fetch(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    serve(app, call, "POST", "git-upload-pack")
}

pub fn push(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    serve(app, call, "POST", "git-receive-pack")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_are_counted_and_given_back() {
        let slots = Slots::new(1, 1);
        let first = slots.take(Duration::ZERO);
        assert!(first.is_some());
        assert!(slots.take(Duration::from_millis(5)).is_none());
        drop(first);
        assert!(slots.take(Duration::ZERO).is_some());
    }

    #[test]
    fn no_more_than_the_line_waits_for_a_place() {
        let slots = Slots::new(1, 1);
        let first = slots.take(Duration::ZERO);
        assert!(first.is_some());
        std::thread::scope(|scope| {
            let waiting = scope.spawn(|| slots.take(Duration::from_secs(20)).is_some());
            while slots.free.lock().unwrap_or_else(PoisonError::into_inner).1 == 0 {
                std::thread::yield_now();
            }
            // The line is full: the next one is told at once.
            let began = std::time::Instant::now();
            assert!(slots.take(Duration::from_secs(20)).is_none());
            assert!(began.elapsed() < Duration::from_secs(5));
            drop(first);
            assert!(matches!(waiting.join(), Ok(true)));
        });
    }
}
