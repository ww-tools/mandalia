//! The AI step of setup: a key is tried before anything is kept, a sign-in is driven through
//! a stand-in, and a typed code is found nowhere.

use crate::support::{As, Got, Kit};
use adapters::sign_in::{Phase, SignInView};
use domain::types::{AccountId, sha256_hex};
use providers::{Catalogue, Mode, Probe};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const CODE: &str = "canary-code-5b1e9d";
const KEY: &str = "canary-key-account-91ac";
/// How long the stand-in takes over the key that is slow to answer.
const SLOW: std::time::Duration = std::time::Duration::from_millis(1500);

/// A stand-in provider whose answer depends on the key. `revoked` makes it refuse all.
fn provider(revoked: Arc<AtomicBool>) -> (wire::Server, String) {
    let server = wire::serve(
        wire::Listen::Tcp("127.0.0.1:0".parse().unwrap()),
        wire::Limits::default(),
        Arc::new(move |request: wire::Request| {
            let key = request.headers.get("x-api-key");
            let key = key.or_else(|| request.headers.get("x-test-key"));
            let key = key.unwrap_or_default();
            if key == "canary-key-lazy" {
                std::thread::sleep(SLOW / 5);
            }
            if key == "canary-key-slow" && revoked.load(Ordering::SeqCst) {
                std::thread::sleep(SLOW);
            }
            let (status, body) = if revoked.load(Ordering::SeqCst) {
                (401, "{}")
            } else if key.starts_with("canary-key") {
                (
                    200,
                    r#"{"data":[{"id":"x-haiku-1"},{"id":"x-sonnet-1"},{"id":"x-opus-1"}]}"#,
                )
            } else if key == "no-access-key" {
                (403, "{}")
            } else if key == "empty-key" {
                (200, r#"{"data":[]}"#)
            } else {
                (401, "{}")
            };
            wire::Response::bytes(status, "application/json", body.as_bytes().to_vec())
        }),
    )
    .unwrap();
    let wire::Bound::Tcp(address) = server.address() else {
        panic!("the stand-in listens on loopback");
    };
    let url = format!("http://{address}/models");
    (server, url)
}

/// What the release ships for the AI program, asking `url`; with `installable`, the program
/// has a size and the checksum of the bytes `program`.
fn catalogue(url: &str, installable: bool) -> Catalogue {
    let mut catalogue = Catalogue::load().unwrap();
    catalogue.adapters.retain(|a| a.program.is_some());
    for adapter in &mut catalogue.adapters {
        for option in &mut adapter.options {
            if let Probe::Http { url: asked, .. } = &mut option.probe {
                *asked = url.to_string();
            }
        }
        let rows = adapter.program.iter_mut().flat_map(|p| &mut p.platforms);
        for row in rows.filter(|_| installable) {
            (row.size, row.sha256) = (Some(7), Some(sha256_hex(b"program")));
        }
    }
    catalogue
}

/// The shipped option that signs in this way.
fn option(mode: Mode) -> String {
    let catalogue = catalogue("", false);
    let found = catalogue.options().find(|o| o.mode == mode);
    found.unwrap().id.clone()
}

#[derive(Default)]
struct Desk {
    views: Mutex<BTreeMap<AccountId, SignInView>>,
    codes: Mutex<Vec<String>>,
    root: std::path::PathBuf,
}

impl api::SignInDesk for Desk {
    fn start(&self, account: &AccountId) -> Result<(), String> {
        let view = SignInView {
            phase: Phase::Waiting,
            link: Some("https://example.com/oauth/stand-in".to_string()),
            text: String::new(),
        };
        self.views.lock().unwrap().insert(account.clone(), view);
        Ok(())
    }
    fn view(&self, account: &AccountId) -> Option<SignInView> {
        self.views.lock().unwrap().get(account).cloned()
    }
    fn enter_code(&self, account: &AccountId, code: &str) -> Result<(), String> {
        let mut views = self.views.lock().unwrap();
        let view = views
            .get_mut(account)
            .ok_or("No sign-in is waiting for a code.")?;
        view.phase = Phase::SignedIn;
        self.codes.lock().unwrap().push(code.to_string());
        let logins = self.root.join("logins");
        std::fs::create_dir_all(&logins).unwrap();
        std::fs::write(
            logins.join(format!("{account}.state.json")),
            r#"{"since":1,"ends":null}"#,
        )
        .unwrap();
        Ok(())
    }
    fn cancel(&self, account: &AccountId) {
        if let Some(view) = self.views.lock().unwrap().get_mut(account) {
            view.phase = Phase::Cancelled;
        }
    }
    fn probe(&self, account: &AccountId) -> Result<bool, engine::AdapterError> {
        let marker = format!("{account}.state.json");
        Ok(self.root.join("logins").join(marker).is_file())
    }
}

fn step(kit: &Kit, body: Value) -> Got {
    kit.post("/api/v1/setup/runtime", &body)
}

fn add(kit: &Kit, key: &str, accept: bool) -> Got {
    step(
        kit,
        json!({ "action": "add_account", "option": option(Mode::ApiKey),
            "fields": { "api_key": key }, "accept_terms": accept }),
    )
}

fn setup(kit: &Kit) -> Value {
    kit.get("/api/v1/setup").ok()
}

fn config_text(kit: &Kit) -> String {
    std::fs::read_to_string(kit.dir.join("data/config.toml")).unwrap()
}

fn nothing_was_kept(kit: &Kit) {
    let secrets = kit.dir.join("data/secrets/runtime.main.api_key");
    assert!(!secrets.exists(), "a key was stored");
    assert!(!config_text(kit).contains("runtime_account"));
    assert!(kit.engine.read(|s| s.credentials().is_empty()));
}

#[test]
fn a_key_refused_without_access_or_unreachable_is_said_plainly_and_not_stored() {
    let mut kit = Kit::new();
    let (_provider, url) = provider(Arc::default());
    kit.restart_api_using(catalogue(&url, false));
    for (key, status, code) in [
        ("wrong-key", 422, "key_refused"),
        ("no-access-key", 422, "no_model_access"),
        ("empty-key", 422, "no_model_access"),
    ] {
        let got = add(&kit, key, true);
        assert_eq!((got.status, got.code().as_str()), (status, code));
        assert!(!String::from_utf8_lossy(&got.body).contains(key));
        nothing_was_kept(&kit);
    }
    let unasked = add(&kit, KEY, false);
    assert_eq!(unasked.status, 422);
    nothing_was_kept(&kit);
    kit.restart_api_using(catalogue("http://127.0.0.1:9/models", false));
    let got = add(&kit, KEY, true);
    assert_eq!((got.status, got.code().as_str()), (503, "no_connection"));
    nothing_was_kept(&kit);
}

#[test]
fn an_added_account_is_recorded_proposed_chosen_and_tried_again() {
    let mut kit = Kit::new();
    let revoked = Arc::new(AtomicBool::new(false));
    let (_provider, url) = provider(revoked.clone());
    kit.restart_api_using(catalogue(&url, false));
    let after = add(&kit, KEY, true).ok();
    let account = &after["accounts"][0];
    assert_eq!(account["id"], "main");
    assert_eq!(account["standing"]["state"], "ok");
    assert_eq!(account["probe"]["ok"], true);
    assert_eq!(account["proposed"]["large"], "x-opus-1");
    assert_eq!(account["models_checked"], true);
    assert!(config_text(&kit).contains("secret:runtime.main.api_key"));
    kit.engine.read(|s| {
        let names: Vec<&str> = s.credentials().keys().map(String::as_str).collect();
        assert_eq!(names, ["runtime.main.api_key"]);
        assert_eq!(s.terms().len(), 1);
    });

    let mapping = json!({ "small": "x-haiku-1", "reviewer": "x-opus-1" });
    step(
        &kit,
        json!({ "action": "map_effort", "account": "main", "mapping": mapping }),
    )
    .ok();
    let values = kit.get("/api/v1/config").ok()["values"].clone();
    assert_eq!(values["profiles.small.account"], "main");
    assert_eq!(values["profiles.small.model"], "x-haiku-1");
    assert_eq!(values["profiles.reviewer.model"], "x-opus-1");
    assert_eq!(setup(&kit)["steps"][0]["status"]["state"], "done");

    revoked.store(true, Ordering::SeqCst);
    let after = step(&kit, json!({ "action": "probe", "account": "main" })).ok();
    assert_eq!(after["accounts"][0]["standing"]["state"], "refused");
    assert_eq!(after["accounts"][0]["probe"]["ok"], false);
    // A replaced key is tried first, then lifts the hold.
    revoked.store(false, Ordering::SeqCst);
    let put = |value: &str| {
        let path = "/api/v1/secrets/runtime.main.api_key";
        kit.request("PUT", path, &As::Admin, &[], value.as_bytes())
    };
    assert_eq!(put("wrong-key").code(), "key_refused");
    assert_eq!(setup(&kit)["accounts"][0]["standing"]["state"], "refused");
    // What a test of a stored key says is not about storing it.
    let said = after["accounts"][0]["probe"]["message"].as_str().unwrap();
    assert!(!said.contains("Nothing was stored"), "{said}");
    put("canary-key-second").ok();
    let account = setup(&kit)["accounts"][0].clone();
    assert_eq!(account["standing"]["state"], "ok");
    assert_eq!(account["probe"]["ok"], true, "{account}");

    let mut found = Vec::new();
    holding(&kit.dir, "canary-key-second", &mut found);
    found.retain(|path| !path.contains("secrets"));
    assert_eq!(found, Vec::<String>::new());
    assert!(!kit.log.lock().unwrap().join("\n").contains("canary-key"));

    let path = "/api/v1/secrets/runtime.main.api_key";
    kit.request("DELETE", path, &As::Admin, &[], b"").ok();
    let account = setup(&kit)["accounts"][0].clone();
    assert_eq!(account["standing"]["state"], "refused", "{account}");
}

#[test]
fn a_stop_between_the_settings_and_the_record_is_made_good_by_a_probe() {
    let mut kit = Kit::new();
    let (_provider, url) = provider(Arc::default());
    kit.restart_api_using(catalogue(&url, false));
    add(&kit, KEY, true).ok();
    let name = "runtime.main.api_key".to_string();
    kit.engine
        .submit(domain::command::Command::CredentialRemoved { name: name.clone() })
        .unwrap();
    step(&kit, json!({ "action": "probe", "account": "main" })).ok();
    assert!(kit.engine.read(|s| s.credentials().contains_key(&name)));
}

#[test]
fn a_slow_test_delays_no_cancel_and_does_not_hold_a_key_put_meanwhile() {
    let mut kit = Kit::new();
    let slow = Arc::new(AtomicBool::new(false));
    let (_provider, url) = provider(slow.clone());
    let desk = Arc::new(Desk::default());
    kit.restart_api_signing_in(catalogue(&url, false), desk);
    add(&kit, "canary-key-slow", true).ok();
    // From now that key is slow to answer, and refused.
    slow.store(true, Ordering::SeqCst);
    let kit = &kit;
    std::thread::scope(|scope| {
        let probing =
            scope.spawn(|| step(kit, json!({ "action": "probe", "account": "main" })).ok());
        std::thread::sleep(SLOW / 5);
        let asked = std::time::Instant::now();
        let cancel = json!({ "action": "cancel_sign_in", "account": "main" });
        step(kit, cancel).ok();
        assert!(asked.elapsed() < SLOW / 2, "a cancel waited for a test");
        // The stand-in refuses every key while `slow` is set.
        std::thread::sleep(SLOW / 5);
        slow.store(false, Ordering::SeqCst);
        let path = "/api/v1/secrets/runtime.main.api_key";
        kit.request("PUT", path, &As::Admin, &[], b"canary-key-new")
            .ok();
        probing.join().unwrap();
    });
    let account = setup(kit)["accounts"][0].clone();
    assert_eq!(account["standing"]["state"], "ok", "{account}");
}

#[test]
fn a_connection_key_without_access_is_not_said_to_be_about_models() {
    let mut kit = Kit::new();
    let (_provider, url) = provider(Arc::default());
    kit.restart_api_using(crate::support::catalogue(&url));
    let path = "/api/v1/secrets/forge.local.token";
    let got = kit.request("PUT", path, &As::Admin, &[], b"no-access-key");
    assert_eq!(got.status, 422);
    let said = String::from_utf8_lossy(&got.body).into_owned();
    assert!(!said.contains("model"), "{said}");
    assert!(said.contains("Nothing was stored"), "{said}");
}

#[test]
fn one_request_sent_twice_at_once_adds_one_account() {
    let mut kit = Kit::new();
    let (_provider, url) = provider(Arc::default());
    kit.restart_api_using(catalogue(&url, false));
    let body = json!({ "action": "add_account", "option": option(Mode::ApiKey),
        "fields": { "api_key": "canary-key-lazy" }, "accept_terms": true })
    .to_string();
    let kit = &kit;
    let send = || {
        kit.request(
            "POST",
            "/api/v1/setup/runtime",
            &As::Admin,
            &[("idempotency-key", "one-click")],
            body.as_bytes(),
        )
        .ok()
    };
    let (first, second) = std::thread::scope(|scope| {
        let other = scope.spawn(send);
        (send(), other.join().unwrap())
    });
    assert_eq!(first, second);
    assert_eq!(setup(kit)["accounts"].as_array().unwrap().len(), 1);
}

#[test]
fn what_cannot_be_a_key_is_said_to_be_so_and_is_not_sent_anywhere() {
    let mut kit = Kit::new();
    // Nobody listens there: a value that was sent would be answered with "no connection".
    kit.restart_api_using(catalogue("http://127.0.0.1:9/models", false));
    let long = "k".repeat(20 * 1024);
    for key in [
        "canary-key two",
        "canary-key\nsecond-line",
        "canary-key\u{2026}",
        "canary-key\u{7}",
        long.as_str(),
    ] {
        let path = "/api/v1/secrets/runtime.main.api_key";
        for got in [
            add(&kit, key, true),
            kit.request("PUT", path, &As::Admin, &[], key.as_bytes()),
        ] {
            assert_eq!(got.status, 422, "{}", String::from_utf8_lossy(&got.body));
            assert!(!String::from_utf8_lossy(&got.body).contains("canary-key"));
            nothing_was_kept(&kit);
        }
    }
}

fn holding(dir: &Path, needle: &str, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            holding(&path, needle, found);
        } else if std::fs::read(&path)
            .unwrap()
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
        {
            found.push(path.display().to_string());
        }
    }
}

#[test]
fn a_sign_in_shows_the_link_takes_the_code_and_the_code_is_nowhere() {
    let mut kit = Kit::new();
    let desk = Arc::new(Desk {
        root: kit.dir.join("data"),
        ..Desk::default()
    });
    kit.restart_api_signing_in(catalogue("http://127.0.0.1:9/models", true), desk.clone());
    let sign_in = |accept: bool| json!({ "action": "sign_in", "option": option(Mode::Subscription), "accept_terms": accept });
    // No terms, no sign-in; no program, no sign-in. Neither makes an account.
    assert_eq!(step(&kit, sign_in(false)).status, 422);
    assert_eq!(step(&kit, sign_in(true)).status, 409);
    assert!(!config_text(&kit).contains("runtime_account"));
    let shipped = catalogue("", false);
    let row = shipped.adapters[0].program.as_ref().unwrap();
    let file = providers::Program::file_name(&row.platforms[0].url);
    let folder = row.folder();
    let program = kit.dir.join("data").join(folder);
    std::fs::create_dir_all(&program).unwrap();
    std::fs::write(program.join(file), "program").unwrap();

    let waiting = step(&kit, sign_in(true)).ok();
    assert_eq!(waiting["sign_ins"][0]["state"], "waiting");
    assert_eq!(
        waiting["sign_ins"][0]["link"],
        "https://example.com/oauth/stand-in"
    );
    assert_eq!(waiting["accounts"][0]["standing"]["state"], "refused");
    assert_eq!(waiting["accounts"][0]["models_checked"], false);
    assert_eq!(waiting["accounts"][0]["proposed"]["small"], "haiku");
    assert_eq!(waiting["programs"][0]["state"], "installed");

    let cancelled = step(
        &kit,
        json!({ "action": "cancel_sign_in", "account": "main" }),
    )
    .ok();
    assert_eq!(cancelled["sign_ins"][0]["state"], "cancelled");
    // Trying a sign-in that was never made holds nothing and opens no incident.
    let tried = step(&kit, json!({ "action": "probe", "account": "main" })).ok();
    assert_eq!(tried["accounts"][0]["probe"]["ok"], false);
    assert!(kit.engine.read(|s| s.incidents().is_empty()));
    // Signing in again takes the account that never signed in, not a second one.
    step(&kit, sign_in(true)).ok();
    let mut answers = Vec::new();
    let done = step(
        &kit,
        json!({ "action": "sign_in_code", "account": "main", "code": CODE }),
    );
    answers.extend(done.body.clone());
    let done = done.ok();
    assert_eq!(done["sign_ins"][0]["state"], "done");
    assert_eq!(done["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(done["accounts"][0]["standing"]["state"], "ok");
    assert_eq!(*desk.codes.lock().unwrap(), [CODE]);
    let lost = step(
        &kit,
        json!({ "action": "sign_in_code", "account": "nobody", "code": CODE }),
    );
    assert_eq!(lost.status, 404);
    answers.extend(lost.body);
    let odd = step(
        &kit,
        json!({ "action": "sign_in_code", "code": CODE, "more": 1 }),
    );
    assert_eq!(odd.status, 400);
    answers.extend(odd.body);
    for path in ["/api/v1/setup", "/api/v1/activity"] {
        answers.extend(kit.get(path).body);
    }
    assert!(!String::from_utf8_lossy(&answers).contains(CODE));
    assert!(!kit.log.lock().unwrap().join("\n").contains(CODE));
    let mut found = Vec::new();
    holding(&kit.dir, CODE, &mut found);
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn a_program_is_installed_after_its_terms_and_says_why_when_it_cannot_be() {
    let mut kit = Kit::new();
    let install = |accept: bool| json!({ "action": "install_program", "option": option(Mode::ApiKey), "accept_terms": accept });
    kit.restart_api_using(catalogue("http://127.0.0.1:9/models", false));
    assert_eq!(setup(&kit)["programs"][0]["state"], "unnamed");
    let got = step(&kit, install(true));
    assert_eq!(got.status, 409);
    kit.restart_api_using(catalogue("http://127.0.0.1:9/models", true));
    assert_eq!(step(&kit, install(false)).status, 422);
    assert!(kit.engine.read(|s| s.terms().is_empty()));
    let asked = setup(&kit)["programs"][0].clone();
    assert_eq!(
        (&asked["state"], &asked["size_bytes"]),
        (&json!("not_installed"), &json!(7))
    );
    step(&kit, install(true)).ok();
    // The stand-in computer cannot install, and that reaches the page as words.
    let mut last = Value::Null;
    for _ in 0..200 {
        kit.tick();
        last = setup(&kit)["programs"][0].clone();
        if last["state"] == "failed" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(last["state"], "failed", "{last}");
    assert!(
        last["reason"].as_str().unwrap().contains("cannot install"),
        "{last}"
    );
}

#[test]
fn an_account_that_signs_in_takes_no_key() {
    let mut kit = Kit::new();
    let (_server, url) = provider(Arc::new(AtomicBool::new(false)));
    kit.restart_api_using(catalogue(&url, false));
    let catalogue = catalogue(&url, false);
    let option = catalogue.options().find(|o| o.mode == Mode::Subscription);
    let option = option.unwrap();
    let block = format!(
        "\n[[runtime_account]]\nid = \"plan\"\nruntime = \"{}\"\nprovider = \"{}\"\nauth = \"subscription\"\n",
        option.adapter, option.provider
    );
    let path = kit.dir.join("data/config.toml");
    std::fs::write(&path, config_text(&kit) + &block).unwrap();
    let got = kit.request(
        "PUT",
        "/api/v1/secrets/runtime.plan.api_key",
        &As::Admin,
        &[],
        KEY.as_bytes(),
    );
    assert_eq!(got.status, 409, "{}", got.json());
    let said = got.json()["message"].as_str().unwrap().to_string();
    assert!(said.contains("takes no key"), "{said}");
    let keys = kit.get("/api/v1/secrets").ok();
    assert_eq!(keys["items"].as_array().unwrap().len(), 0, "{keys}");
}

#[test]
fn a_new_account_takes_no_name_that_a_removed_one_left_something_under() {
    let mut kit = Kit::new();
    let (_server, url) = provider(Arc::new(AtomicBool::new(false)));
    kit.restart_api_using(catalogue(&url, false));
    let empty = config_text(&kit);
    // `main` leaves a stored key, `account-2` a sign-in folder, and both are removed by hand.
    add(&kit, KEY, true).ok();
    std::fs::write(kit.dir.join("data/config.toml"), &empty).unwrap();
    std::fs::create_dir_all(kit.dir.join("data/logins/account-2")).unwrap();
    add(&kit, "canary-key-second", true).ok();
    let text = config_text(&kit);
    assert!(text.contains("id = \"account-3\""), "{text}");
    assert!(!text.contains("id = \"main\""), "{text}");
}

#[test]
fn terms_are_recorded_once_by_their_own_action() {
    let mut kit = Kit::new();
    let (_server, url) = provider(Arc::new(AtomicBool::new(false)));
    kit.restart_api_using(catalogue(&url, false));
    let mut body = json!({ "action": "accept_terms", "option": option(Mode::Subscription) });
    let got = step(&kit, body.clone());
    assert_eq!(got.status, 422, "{}", got.json());
    body["accept_terms"] = json!(true);
    step(&kit, body.clone()).ok();
    body["accept_terms"] = json!(false);
    step(&kit, body).ok();
}
