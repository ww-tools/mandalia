//! Testing a credential with its provider. What to ask and where is declared
//! by the option (`providers`).

use crate::model::{OptionKind, ProbeOutcome, SecretValue};
use providers::{Probe, SecretField};

/// Said for a test this program cannot make.
const NOT_HERE: &str = "This is not tested here: the program that signs in does that.";

/// The name an account's credential has in the secret store.
pub(crate) fn secret_name(kind: OptionKind, account: &str, field: &SecretField) -> String {
    format!("{}.{}.{}", kind.as_str(), account, field.name)
}

/// Tests a credential against its provider. The value goes only to the
/// address the option declares, and never into the outcome.
pub fn run_probe(probe: &Probe, value: &SecretValue) -> ProbeOutcome {
    match probe {
        Probe::Program { .. } | Probe::None => ProbeOutcome::Unproven {
            reason: NOT_HERE.to_string(),
        },
        Probe::Http {
            url,
            auth_header,
            auth_prefix,
            headers,
            identity_pointer,
            list_pointer,
            list_key,
            scopes_header,
        } => {
            let mut lines: Vec<(&str, String)> = vec![(
                auth_header.as_str(),
                format!("{auth_prefix}{}", value.expose()),
            )];
            for [name, text] in headers {
                lines.push((name.as_str(), text.clone()));
            }
            let lines: Vec<(&str, &str)> = lines.iter().map(|(n, v)| (*n, v.as_str())).collect();
            // Nothing is followed: the credential goes to the one declared address.
            match crate::fetch::get(url, &lines) {
                Ok(response) if (200..300).contains(&response.status) => {
                    let scopes = if scopes_header.is_empty() {
                        None
                    } else {
                        response.headers.get(scopes_header).map(str::to_string)
                    };
                    let body: serde_json::Value =
                        serde_json::from_slice(&response.body).unwrap_or(serde_json::Value::Null);
                    let identity = body
                        .pointer(identity_pointer)
                        .filter(|_| !identity_pointer.is_empty())
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let reach = body
                        .pointer(list_pointer)
                        .filter(|_| !list_pointer.is_empty())
                        .and_then(|v| v.as_array())
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| item.get(list_key).and_then(|v| v.as_str()))
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    let note = match scopes {
                        Some(text) if !text.trim().is_empty() => format!("Permissions: {text}"),
                        Some(_) | None => String::new(),
                    };
                    ProbeOutcome::Proven {
                        identity,
                        reach,
                        note,
                    }
                }
                Ok(response) if response.status == 403 => ProbeOutcome::NoAccess {
                    reason: "The provider knows this key, and does not allow it to do what is needed. Check what the key and its account are allowed to do. Nothing was stored."
                        .to_string(),
                },
                Ok(response) if response.status == 401 => {
                    let code = response.status;
                    ProbeOutcome::Rejected {
                        reason: format!(
                            "The provider refused this credential (HTTP {code}). Check that it was copied whole and has not expired or been revoked. Nothing was stored."
                        ),
                    }
                }
                Ok(response) => ProbeOutcome::Unreachable {
                    reason: format!(
                        "The provider gave an unexpected answer (HTTP {}), so the credential could not be tested. Nothing was stored.",
                        response.status
                    ),
                },
                Err(reason) => ProbeOutcome::Unreachable {
                    reason: format!(
                        "The provider could not be reached ({reason}), so the credential could not be tested. Nothing was stored."
                    ),
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    /// A stand-in provider: accepts one key, refuses every other.
    fn stub(good_key: &'static str) -> String {
        let handler = move |request: wire::Request| {
            let key = request.headers.get("x-test-key").unwrap_or_default();
            if key == format!("Bearer {good_key}") {
                wire::Response::bytes(
                    200,
                    "application/json",
                    r#"{"login":"octo","data":[{"id":"model-a"},{"id":"model-b"}]}"#,
                )
            } else {
                wire::Response::bytes(401, "application/json", r#"{"error":"no"}"#)
            }
        };
        let server = wire::serve(
            wire::Listen::Tcp("127.0.0.1:0".parse().unwrap()),
            wire::Limits::default(),
            std::sync::Arc::new(handler),
        )
        .unwrap();
        let wire::Bound::Tcp(address) = server.address() else {
            panic!("not a TCP address");
        };
        // The stand-in lives as long as the test program.
        thread::spawn(move || {
            let _server = server;
            loop {
                thread::park();
            }
        });
        format!("http://{address}/probe")
    }

    fn http_probe(url: String) -> Probe {
        Probe::Http {
            url,
            auth_header: "x-test-key".to_string(),
            auth_prefix: "Bearer ".to_string(),
            headers: Vec::new(),
            identity_pointer: "/login".to_string(),
            list_pointer: "/data".to_string(),
            list_key: "id".to_string(),
            scopes_header: String::new(),
        }
    }

    #[test]
    fn a_good_credential_is_proven_and_a_bad_one_rejected() {
        let probe = http_probe(stub("good-key"));
        let good = run_probe(&probe, &SecretValue::new("good-key".to_string()));
        assert_eq!(
            good,
            ProbeOutcome::Proven {
                identity: "octo".to_string(),
                reach: vec!["model-a".to_string(), "model-b".to_string()],
                note: String::new(),
            }
        );
        let bad = run_probe(
            &probe,
            &SecretValue::new("sk-canary-0123456789".to_string()),
        );
        assert!(matches!(bad, ProbeOutcome::Rejected { .. }));
        assert!(!bad.sentence().contains("sk-canary-0123456789"));
        assert!(!bad.storable());
    }

    #[test]
    fn an_unreachable_provider_is_not_a_rejection() {
        let probe = http_probe("http://127.0.0.1:9/probe".to_string());
        let outcome = run_probe(&probe, &SecretValue::new("k".to_string()));
        assert!(
            matches!(outcome, ProbeOutcome::Unreachable { .. }),
            "{outcome:?}"
        );
    }
}
