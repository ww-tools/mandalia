//! The runner's side of `/runner/v1`. Everything read from the kernel is parsed here.

use adapters::runtime::Seen;
use domain::command::Assignment;
use domain::types::AttemptId;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;
use wire::{Client, ClientLimits, Method, Outgoing, Target};

/// The most attempts one heartbeat may name.
const PER_BEAT: usize = 256;

/// Why a call did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fail {
    /// The kernel could not be asked, or cannot answer now: try again.
    Away(String),
    /// The kernel said no, and asking again will not change that.
    Refused { status: u16, message: String },
}

impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fail::Away(why) => f.write_str(why),
            Fail::Refused { status, message } => write!(f, "{message} ({status})"),
        }
    }
}

/// The progress markers of one attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Progress {
    pub attempt: AttemptId,
    pub log_bytes: u64,
    /// Milliseconds since 1970 of the newest change in the workspace.
    pub workspace_changed: Option<i64>,
    pub seen: Seen,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stop {
    pub cancel: Vec<AttemptId>,
    pub unwanted: Vec<AttemptId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Answered {
    pub accepted: bool,
    #[serde(default)]
    pub code: Option<String>,
}

#[derive(Deserialize)]
struct Registered {
    runner: String,
}

#[derive(Deserialize)]
struct Assignments {
    assignments: Vec<Value>,
}

/// One attempt to stop; the other ids it comes with are for people.
#[derive(Deserialize)]
struct Named {
    attempt: String,
}

#[derive(Deserialize)]
struct Heartbeat {
    #[serde(default)]
    cancel: Vec<Named>,
    #[serde(default)]
    unwanted: Vec<Named>,
}

#[derive(Deserialize)]
struct LogStored {
    stored: u64,
}

#[derive(Deserialize)]
struct Stored {
    hash: String,
}

#[derive(Deserialize)]
struct Problem {
    #[serde(default)]
    message: String,
}

fn decode<T: for<'a> Deserialize<'a>>(body: &[u8]) -> Result<T, Fail> {
    serde_json::from_slice(body)
        .map_err(|_| Fail::Away("the kernel's answer could not be read".to_string()))
}

fn parse_registered(body: &[u8]) -> Result<String, Fail> {
    let found: Registered = decode(body)?;
    let plain = !found.runner.is_empty()
        && found.runner.len() <= 64
        && found
            .runner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if plain {
        Ok(found.runner)
    } else {
        Err(Fail::Away("the kernel gave no usable name".to_string()))
    }
}

/// An assignment that cannot be read is left out: its lease runs out at the kernel.
fn parse_assignments(body: &[u8]) -> Result<Vec<Assignment>, Fail> {
    let found: Assignments = decode(body)?;
    Ok(found
        .assignments
        .into_iter()
        .filter_map(|value| match serde_json::from_value(value) {
            Ok(one) => Some(one),
            Err(e) => {
                crate::note(&format!("a piece of work could not be read: {e}"));
                None
            }
        })
        .collect())
}

fn parse_stop(body: &[u8]) -> Result<Stop, Fail> {
    let found: Heartbeat = decode(body)?;
    let ids = |list: Vec<Named>| {
        list.iter()
            .filter_map(|a| AttemptId::parse(&a.attempt).ok())
            .collect()
    };
    Ok(Stop {
        cancel: ids(found.cancel),
        unwanted: ids(found.unwanted),
    })
}

fn parse_stored(body: &[u8]) -> Result<u64, Fail> {
    decode::<LogStored>(body).map(|s| s.stored)
}

fn parse_hash(body: &[u8]) -> Result<String, Fail> {
    decode::<Stored>(body).map(|s| s.hash)
}

fn parse_answer(body: &[u8]) -> Result<Answered, Fail> {
    decode(body)
}

/// What a status means for the caller.
fn refusal(status: u16, body: &[u8]) -> Fail {
    let message = serde_json::from_slice::<Problem>(body)
        .map(|p| p.message)
        .unwrap_or_default();
    let message: String = message.chars().take(300).collect();
    // A sign-in that is refused may be put right; so may a busy or failing kernel.
    if matches!(status, 401 | 403 | 408 | 429 | 500..=599) {
        Fail::Away(format!("{message} ({status})"))
    } else {
        Fail::Refused { status, message }
    }
}

pub(crate) struct Kernel {
    target: Target,
    bearer: String,
    client: Client,
}

impl Kernel {
    pub fn new(target: Target, token: &str, claim_wait: Duration) -> Result<Kernel, String> {
        let limits = ClientLimits {
            total: claim_wait + Duration::from_secs(15),
            response_bytes: 64 * 1024 * 1024,
            ..ClientLimits::default()
        };
        Ok(Kernel {
            target,
            bearer: format!("Bearer {token}"),
            client: Client::new(limits).map_err(|e| e.to_string())?,
        })
    }

    fn call(
        &self,
        method: Method,
        path: &str,
        body: Vec<u8>,
        kind: &str,
        key: Option<&str>,
    ) -> Result<Vec<u8>, Fail> {
        let mut request = Outgoing::get(path);
        request.method = method;
        request.headers.add("authorization", self.bearer.clone());
        request.headers.add("content-type", kind);
        if let Some(key) = key {
            request.headers.add("idempotency-key", key);
        }
        request.body = body;
        let reply = self
            .client
            .send(&self.target, request)
            .map_err(|e| Fail::Away(e.to_string()))?;
        if (200..300).contains(&reply.status) {
            Ok(reply.body)
        } else {
            Err(refusal(reply.status, &reply.body))
        }
    }

    fn post(&self, path: &str, body: &Value, key: Option<&str>) -> Result<Vec<u8>, Fail> {
        let body = body.to_string().into_bytes();
        self.call(Method::Post, path, body, "application/json", key)
    }

    pub(crate) fn register(
        &self,
        labels: &[String],
        capacity: u32,
        holds_credentials: bool,
    ) -> Result<String, Fail> {
        let body = json!({
            "labels": labels, "capacity": capacity, "modes": ["container"],
            "version": env!("CARGO_PKG_VERSION"), "holds_credentials": holds_credentials,
        });
        parse_registered(&self.post("/runner/v1/register", &body, None)?)
    }

    pub(crate) fn claim(
        &self,
        runner: &str,
        wait: Duration,
        key: &str,
    ) -> Result<Vec<Assignment>, Fail> {
        let wait = u64::try_from(wait.as_millis()).unwrap_or(u64::MAX);
        let body = json!({ "runner": runner, "wait_ms": wait });
        parse_assignments(&self.post("/runner/v1/claim", &body, Some(key))?)
    }

    /// As many calls as it takes: the kernel limits how much one of them may name.
    pub fn heartbeat(
        &self,
        runner: &str,
        progress: &[Progress],
        running: &[AttemptId],
    ) -> Result<Stop, Fail> {
        let mut progress = progress.chunks(PER_BEAT);
        let mut running = running.chunks(PER_BEAT);
        let mut stop = Stop::default();
        loop {
            let (told, asked) = (progress.next(), running.next());
            let one = self.beat(runner, told.unwrap_or(&[]), asked.unwrap_or(&[]))?;
            stop.cancel.extend(one.cancel);
            stop.unwanted.extend(one.unwanted);
            if progress.len() == 0 && running.len() == 0 {
                return Ok(stop);
            }
        }
    }

    fn beat(
        &self,
        runner: &str,
        progress: &[Progress],
        running: &[AttemptId],
    ) -> Result<Stop, Fail> {
        let progress: Vec<Value> = progress
            .iter()
            .map(|p| {
                json!({
                    "attempt": p.attempt.to_string(),
                    "log_bytes": p.log_bytes,
                    "workspace_changed": p.workspace_changed,
                    "tokens_in": p.seen.tokens_in,
                    "tokens_out": p.seen.tokens_out,
                    "cost_micros": p.seen.cost.micros(),
                    "cost_known": p.seen.cost_known,
                })
            })
            .collect();
        let running: Vec<String> = running.iter().map(ToString::to_string).collect();
        let body = json!({ "runner": runner, "progress": progress, "running": running });
        parse_stop(&self.post("/runner/v1/heartbeat", &body, None)?)
    }

    /// How many bytes of the log the kernel now holds.
    pub fn log(&self, attempt: AttemptId, offset: u64, bytes: Vec<u8>) -> Result<u64, Fail> {
        let path = format!("/runner/v1/log?attempt={attempt}&offset={offset}");
        parse_stored(&self.call(Method::Post, &path, bytes, "application/octet-stream", None)?)
    }

    pub(crate) fn put_blob(&self, attempt: AttemptId, bytes: Vec<u8>) -> Result<String, Fail> {
        let path = format!("/runner/v1/blob?attempt={attempt}");
        let kind = "application/octet-stream";
        parse_hash(&self.call(Method::Put, &path, bytes, kind, None)?)
    }

    /// A file an earlier step stored.
    pub(crate) fn get_blob(&self, attempt: AttemptId, hash: &str) -> Result<Vec<u8>, Fail> {
        let path = format!("/runner/v1/blob/{hash}?attempt={attempt}");
        self.call(Method::Get, &path, Vec::new(), "text/plain", None)
    }

    pub fn report(
        &self,
        runner: &str,
        attempt: AttemptId,
        report: &Value,
        files: &[(String, String)],
    ) -> Result<Answered, Fail> {
        let files: Vec<Value> = files
            .iter()
            .map(|(name, blob)| json!({ "name": name, "blob": blob }))
            .collect();
        let body = json!({
            "runner": runner,
            "attempt": attempt.to_string(),
            "report": report,
            "files": files,
        });
        parse_answer(&self.post("/runner/v1/report", &body, None)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Any JSON, a few levels deep.
    fn any_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::from),
            any::<i64>().prop_map(Value::from),
            "[a-z0-9 -]{0,12}".prop_map(Value::from),
        ];
        let key = prop_oneof![
            Just("runner"),
            Just("assignments"),
            Just("cancel"),
            Just("unwanted"),
            Just("stored"),
            Just("hash"),
            Just("accepted"),
            Just("code"),
            Just("message"),
            Just("attempt"),
            Just("work"),
        ];
        leaf.prop_recursive(3, 24, 6, move |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..5).prop_map(Value::from),
                proptest::collection::vec((key.clone(), inner), 0..5).prop_map(|pairs| {
                    Value::Object(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
                }),
            ]
        })
    }

    fn read_everything(body: &[u8]) {
        let _ = parse_registered(body);
        let _ = parse_assignments(body);
        let _ = parse_stop(body);
        let _ = parse_stored(body);
        let _ = parse_hash(body);
        let _ = parse_answer(body);
        let _ = refusal(409, body);
    }

    proptest! {
        #[test]
        fn fuzz_protocol_bytes(body in proptest::collection::vec(any::<u8>(), 0..300)) {
            read_everything(&body);
        }

        #[test]
        fn fuzz_protocol_json(value in any_json()) {
            read_everything(value.to_string().as_bytes());
        }

        #[test]
        fn fuzz_assignment_with_a_part_replaced(value in any_json(), at in 0_usize..12) {
            let mut good = serde_json::json!({
                "attempt": "a-1", "step": "s-1", "run": "r-1", "ticket": "APP-1",
                "project": "app", "lease_expires": 1, "hard_deadline": 2,
                "no_progress_timeout": 3, "weight": 1,
                "work": { "command": { "run": "true", "env": {"source": "Unspecified",
                    "caches": [], "setup": []}, "network": "none", "inputs": [],
                    "outputs": [], "workspace": null } },
            });
            let body = |v: &Value| json!({ "assignments": [v] }).to_string();
            prop_assert_eq!(parse_assignments(body(&good).as_bytes()).unwrap().len(), 1);
            let keys: Vec<String> = good.as_object().unwrap().keys().cloned().collect();
            good[&keys[at % keys.len()]] = value;
            prop_assert!(parse_assignments(body(&good).as_bytes()).unwrap().len() <= 1);
        }
    }

    #[test]
    fn a_status_says_whether_to_try_again() {
        for status in [401, 403, 429, 500, 503] {
            assert!(matches!(refusal(status, b""), Fail::Away(_)), "{status}");
        }
        for status in [400, 404, 409, 413, 422] {
            assert!(
                matches!(refusal(status, b""), Fail::Refused { .. }),
                "{status}"
            );
        }
    }

    #[test]
    fn odd_names_and_ids_from_the_kernel_are_not_used() {
        assert!(parse_registered(br#"{"runner":"../x"}"#).is_err());
        let stop = parse_stop(br#"{"cancel":[{"attempt":"a-2","ticket":"APP-1"},{"attempt":"x"}],"unwanted":[{"attempt":"a-3"}]}"#).unwrap();
        assert_eq!(stop.cancel, [AttemptId::new(2)]);
        assert_eq!(stop.unwanted, [AttemptId::new(3)]);
    }
}
