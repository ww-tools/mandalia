//! The provider catalogue: which credentials setup can take, how each is
//! proven, and where a person revokes it. All of it is data.

use crate::model::{OptionKind, ProbeOutcome, SecretValue};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Probe {
    /// One read-only request with the credential in a header.
    Http {
        url: String,
        auth_header: String,
        #[serde(default)]
        auth_prefix: String,
        #[serde(default)]
        headers: Vec<[String; 2]>,
        /// Where the answer names the account, as a JSON pointer.
        #[serde(default)]
        identity_pointer: String,
        /// Where the answer lists what the credential can use.
        #[serde(default)]
        list_pointer: String,
        #[serde(default)]
        list_key: String,
        /// A response header that lists the credential's permissions.
        #[serde(default)]
        scopes_header: String,
    },
    /// No test exists in this version. The credential is stored and says so.
    Unproven { reason: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthOption {
    pub id: String,
    pub kind: OptionKind,
    pub adapter: String,
    pub provider: String,
    pub mode: String,
    pub label: String,
    pub summary: String,
    #[serde(default)]
    pub terms_note: String,
    pub field_label: String,
    pub how_to: String,
    /// The last part of the secret's name in the store.
    pub secret_name: String,
    /// The config key that holds the reference.
    pub config_key: String,
    /// The variable an agent step will receive the credential in.
    pub env_var: String,
    pub revoke_hint: String,
    pub expiry: String,
    pub probe: Probe,
}

/// Something a page should say this version does not offer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Note {
    pub kind: OptionKind,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub checked: String,
    #[serde(default)]
    pub note: Vec<Note>,
    pub option: Vec<AuthOption>,
}

impl Catalogue {
    pub fn load() -> Result<Catalogue, String> {
        Catalogue::from_toml(include_str!("../data/catalogue.toml"))
    }

    pub fn from_toml(text: &str) -> Result<Catalogue, String> {
        toml::from_str(text).map_err(|e| format!("provider catalogue: {e}"))
    }

    pub fn find(&self, id: &str) -> Option<&AuthOption> {
        self.option.iter().find(|option| option.id == id)
    }
}

/// The name an account's credential has in the secret store.
pub(crate) fn secret_name(kind: OptionKind, account: &str, option: &AuthOption) -> String {
    format!("{}.{}.{}", kind.as_str(), account, option.secret_name)
}

/// Tests a credential against its provider. The value goes only to the
/// address in the catalogue row, and never into the outcome.
pub fn run_probe(probe: &Probe, value: &SecretValue) -> ProbeOutcome {
    match probe {
        Probe::Unproven { reason } => ProbeOutcome::Unproven {
            reason: reason.clone(),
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
            // Nothing is followed: the credential goes to the one address in the row.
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
                Ok(response) if response.status == 401 || response.status == 403 => {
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

    #[test]
    fn every_option_has_a_probe_a_revoke_hint_and_a_unique_id() {
        let catalogue = Catalogue::load().unwrap();
        assert!(!catalogue.option.is_empty());
        for option in &catalogue.option {
            assert!(!option.revoke_hint.is_empty(), "{}", option.id);
            assert!(!option.field_label.is_empty(), "{}", option.id);
            assert!(crate::model::valid_secret_name(&option.secret_name));
            let same = catalogue
                .option
                .iter()
                .filter(|o| o.id == option.id)
                .count();
            assert_eq!(same, 1, "{}", option.id);
            match &option.probe {
                Probe::Http { url, .. } => assert!(url.starts_with("https://"), "{}", option.id),
                Probe::Unproven { reason } => assert!(!reason.is_empty()),
            }
        }
        for kind in [OptionKind::Runtime, OptionKind::Forge] {
            assert!(catalogue.option.iter().any(|o| o.kind == kind));
        }
    }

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
