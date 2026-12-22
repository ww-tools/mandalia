//! The settings safety tests of spec 11 section 7, and the rules of its section 5, against
//! the running interface.

use crate::support::{As, Kit, restart_start};
use api::StartPlan;
use domain::names;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

const HAND: &str =
    "# my own note\n[instance]\nname = \"test\" # the name\n\n[limits]\nmax_parallel = 4\n";

fn file(kit: &Kit) -> String {
    std::fs::read_to_string(kit.dir.join("data/config.toml")).unwrap()
}

fn write(kit: &Kit, text: &str) {
    std::fs::write(kit.dir.join("data/config.toml"), text).unwrap();
}

fn get(kit: &Kit) -> Value {
    kit.get("/api/v1/config").ok()
}

fn save(kit: &Kit, version: &Value, changes: Value) -> crate::support::Got {
    let body = json!({ "version": version, "changes": changes }).to_string();
    kit.request("PATCH", "/api/v1/config", &As::Admin, &[], body.as_bytes())
}

/// A save from the version the file has now.
fn save_now(kit: &Kit, changes: Value) -> Value {
    let version = get(kit)["version"].clone();
    save(kit, &version, changes).ok()
}

fn history(kit: &Kit) -> Vec<Value> {
    kit.get("/api/v1/config/history?limit=200").ok()["items"]
        .as_array()
        .unwrap()
        .clone()
}

fn problem_keys(body: &Value) -> Vec<String> {
    body["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn settings_safety_an_invalid_value_writes_nothing_and_each_problem_has_its_key() {
    let kit = Kit::new();
    write(&kit, HAND);
    let before = get(&kit);
    let entries = history(&kit).len();
    let got = save(
        &kit,
        &before["version"],
        json!({
            "limits.max_parallel": 0,
            "budget.reserve_for_human_percent": 101,
            "policy.merge": "sometimes",
            "instance.data_dir": "/elsewhere",
            "no.such.key": 1,
            "profiles.huge.model": "m",
            "limits.per_project": 1,
        }),
    );
    assert_eq!(got.status, 422, "{:?}", got.json());
    assert_eq!(got.code(), "validation_failed");
    let keys: BTreeSet<String> = problem_keys(&got.json()).into_iter().collect();
    for key in [
        "limits.max_parallel",
        "budget.reserve_for_human_percent",
        "policy.merge",
        "instance.data_dir",
        "no.such.key",
        "profiles.huge.model",
    ] {
        assert!(keys.contains(key), "{key} is missing from {keys:?}");
    }
    let body = got.json().to_string();
    assert!(body.contains("cannot be changed here"), "{body}");
    assert_eq!(file(&kit), HAND);
    assert_eq!(get(&kit)["version"], before["version"]);
    assert_eq!(history(&kit).len(), entries);
}

#[test]
fn settings_safety_a_hand_edit_makes_the_next_save_be_refused() {
    let kit = Kit::new();
    let opened = get(&kit)["version"].clone();
    write(&kit, HAND);
    let got = save(&kit, &opened, json!({ "limits.max_parallel": 6 }));
    assert_eq!(got.status, 409, "{:?}", got.json());
    assert_eq!(got.code(), "config_changed");
    assert_eq!(file(&kit), HAND);
    // Loading again shows the edit, and then the save goes through.
    let again = get(&kit);
    assert_ne!(again["version"], opened);
    assert_eq!(again["values"]["limits.max_parallel"], 4);
    save(&kit, &again["version"], json!({ "limits.max_parallel": 6 })).ok();
}

#[test]
fn settings_safety_a_save_keeps_comments_and_order_and_leaves_one_history_entry() {
    let kit = Kit::new();
    write(&kit, HAND);
    get(&kit);
    let entries = history(&kit).len();
    let saved = save_now(
        &kit,
        json!({ "limits.max_parallel": 6, "instance.name": "desk" }),
    );
    assert_eq!(
        file(&kit),
        HAND.replace("= 4", "= 6").replace("\"test\"", "\"desk\"")
    );
    assert_eq!(saved["values"]["limits.max_parallel"], 6);
    assert_eq!(saved["restart_needed"], json!([]));
    let now = history(&kit);
    assert_eq!(now.len(), entries + 1);
    assert_eq!(now[0]["who"], "you");
    assert_eq!(now[0]["current"], true);
    assert_eq!(now[0]["version"], saved["version"]);
    let changes = now[0]["changes"].as_array().unwrap();
    assert!(changes.iter().any(|c| c["key"] == "limits.max_parallel"
        && c["from"] == 4
        && c["to"] == 6
        && c["label"] == "Agents working at once"));
    assert_eq!(kit.get("/api/v1/status").ok()["instance"]["name"], "desk");
    // Saving what is already there changes nothing.
    let same = save_now(&kit, json!({ "limits.max_parallel": 6 }));
    assert_eq!(same["version"], saved["version"]);
    // Null takes the key out, so it has its default again.
    let reset = save_now(&kit, json!({ "limits.max_parallel": null }));
    assert_eq!(reset["values"]["limits.max_parallel"], 4);
    assert!(!file(&kit).contains("max_parallel"));
}

#[test]
fn settings_safety_an_earlier_version_can_be_restored_and_twenty_are_kept() {
    let kit = Kit::new();
    write(&kit, HAND);
    let first = get(&kit)["version"].as_u64().unwrap();
    save_now(&kit, json!({ "limits.max_parallel": 6 }));
    let back = kit
        .post(
            &format!("/api/v1/config/history/{first}/restore"),
            &json!({}),
        )
        .ok();
    assert_eq!(back["values"]["limits.max_parallel"], 4);
    assert_eq!(file(&kit), HAND);
    for n in 0..25 {
        save_now(&kit, json!({ "limits.max_parallel": 5 + n % 2 }));
    }
    let all = history(&kit);
    assert_eq!(all.len(), 20);
    let gone = kit.post(
        &format!("/api/v1/config/history/{first}/restore"),
        &json!({}),
    );
    assert_eq!(gone.status, 404);
}

#[test]
fn settings_safety_a_setting_reaches_the_engine_unless_it_waits_for_a_restart() {
    let kit = Kit::new();
    let saved = save_now(
        &kit,
        json!({ "policy.merge": "approval", "limits.tick_seconds": 9 }),
    );
    assert_eq!(saved["restart_needed"], json!(["limits.tick_seconds"]));
    let status = kit.get("/api/v1/status").ok();
    assert_eq!(status["publishing"], "ask");
    assert_eq!(kit.engine.read(|s| s.policy().limits.tick_seconds), 5);
    let banner = status["banners"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["kind"] == "restart_needed")
        .unwrap()
        .clone();
    assert_eq!(banner["keys"], json!(["limits.tick_seconds"]));
}

#[test]
fn settings_safety_a_key_the_environment_sets_is_locked_with_the_reason() {
    let mut kit = Kit::new();
    let variable = format!("{}LIMITS__MAX_PARALLEL", names::ENV_PREFIX);
    kit.restart_api_with(vec![(variable.clone(), "7".to_string())]);
    let read = get(&kit);
    assert_eq!(read["values"]["limits.max_parallel"], 7);
    let reason = read["locked"]["limits.max_parallel"].as_str().unwrap();
    assert!(reason.contains(&variable), "{reason}");
    let got = save(&kit, &read["version"], json!({ "limits.max_parallel": 2 }));
    assert_eq!(got.status, 422);
    assert_eq!(problem_keys(&got.json()), ["limits.max_parallel"]);
    assert!(got.json().to_string().contains(&variable));
}

#[test]
fn settings_safety_a_value_that_stops_the_start_is_undone_and_the_banner_names_it() {
    let mut kit = Kit::new();
    write(&kit, HAND);
    kit.restart_api();
    kit.api().ready().unwrap();
    save_now(&kit, json!({ "instance.port": 7800 }));
    // The next start uses it and never becomes ready; the one after goes back.
    let tried: StartPlan = restart_start(&kit);
    assert!(tried.undone.is_empty());
    assert_eq!(tried.config.instance.port, 7800);
    let fallen = restart_start(&kit);
    assert_eq!(fallen.undone, ["instance.port"]);
    assert_eq!(file(&kit), HAND);
    kit.restart_api();
    let banners = kit.get("/api/v1/status").ok()["banners"].clone();
    let banner = banners
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["kind"] == "config_undone")
        .unwrap();
    assert_eq!(banner["key"], "instance.port");
    assert_eq!(banner["label"], "Port of the interface");
    // Saving again takes the banner away.
    save_now(&kit, json!({ "limits.max_parallel": 3 }));
    let after = kit.get("/api/v1/status").ok().to_string();
    assert!(!after.contains("config_undone"), "{after}");
}

#[test]
fn settings_coverage_every_key_is_in_the_schema_with_words_or_marked_file_only() {
    let kit = Kit::new();
    let schema = kit.get("/api/v1/config/schema").ok();
    let fields = schema["fields"].as_array().unwrap();
    let keys: BTreeSet<&str> = fields.iter().map(|f| f["key"].as_str().unwrap()).collect();
    for def in config::KEYS {
        assert!(keys.contains(def.path), "{}", def.path);
    }
    for def in config::PERSONAL_KEYS.iter().filter(|d| d.path != "schema") {
        assert!(keys.contains(def.path), "{}", def.path);
    }
    for key in get(&kit)["values"].as_object().unwrap().keys() {
        assert!(
            keys.contains(key.as_str()),
            "{key} has a value and no field"
        );
    }
    let sections: Vec<&str> = schema["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    for field in fields {
        assert!(!field["label"].as_str().unwrap().is_empty(), "{field}");
        assert!(!field["help"].as_str().unwrap().is_empty(), "{field}");
        assert!(sections.contains(&field["section"].as_str().unwrap()));
    }
    let file_only: Vec<&str> = fields
        .iter()
        .filter(|f| !f["file_only"].is_null())
        .map(|f| f["key"].as_str().unwrap())
        .collect();
    assert_eq!(file_only, ["schema", "instance.data_dir"]);
    let dangerous = fields.iter().find(|f| f["key"] == "policy.merge").unwrap();
    assert!(
        !dangerous["dangerous"]["consequence"]
            .as_str()
            .unwrap()
            .is_empty()
    );
}

/// A value the field does not have now, from its description.
fn another(field: &Value, now: &Value) -> Value {
    match field["key"].as_str().unwrap() {
        "policy.work_failures_escalate_at" => return json!(1),
        "policy.work_failures_diagnose_at" => return json!(4),
        "policy.work_failures_park_at" => return json!(8),
        "budget.self_work_sprint_until" => return json!("2027-01-10T00:00:00Z"),
        "retention.spend_days" => return json!(100),
        key if key.ends_with(".account") => return json!("other"),
        _ => {}
    }
    let kind = &field["type"];
    match kind["kind"].as_str().unwrap() {
        "bool" => json!(!now.as_bool().unwrap_or(false)),
        "int" | "number" => {
            let low = kind["min"].as_i64().unwrap().max(1);
            let next = now.as_i64().map_or(low, |n| n + 1);
            json!(if next > kind["max"].as_i64().unwrap() {
                low
            } else {
                next
            })
        }
        "choice" => kind["choices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].clone())
            .find(|c| c != now)
            .unwrap(),
        "list" if kind["item"] == "choice" => json!([kind["choices"][0]["id"]]),
        "list" => json!(["extra"]),
        _ => json!("changed-value"),
    }
}

#[test]
fn settings_coverage_each_setting_goes_from_the_app_to_the_file_and_back() {
    let kit = Kit::new();
    write(
        &kit,
        "[[runtime_account]]\nid = \"other\"\nruntime = \"scripted\"\n",
    );
    let fields = kit.get("/api/v1/config/schema").ok()["fields"].clone();
    let mut tried = 0;
    for field in fields.as_array().unwrap() {
        let key = field["key"].as_str().unwrap();
        // Keys that only a whole account or connection can change are added by setup.
        let blocked = !field["file_only"].is_null()
            || field["file"] != "config"
            || field["readable"] == false
            || key.starts_with("runtime_account.")
            || key.starts_with("forge.");
        if blocked {
            continue;
        }
        let before = get(&kit);
        let wanted = another(field, &before["values"][key]);
        let saved = save(&kit, &before["version"], json!({ key: wanted })).ok();
        assert_eq!(saved["values"][key], wanted, "{key}");
        let read = config::parse(&file(&kit));
        assert_eq!(read.problems, vec![], "{key}");
        // Set in the file, read in the app: take the key out again by hand.
        write(
            &kit,
            "[[runtime_account]]\nid = \"other\"\nruntime = \"scripted\"\n",
        );
        assert_eq!(get(&kit)["values"][key], before["values"][key], "{key}");
        tried += 1;
    }
    assert!(tried >= 40, "only {tried} settings were tried");
}

#[test]
fn settings_the_fingerprint_is_not_moved_by_a_personal_or_a_place_key() {
    let kit = Kit::new();
    let print =
        |kit: &Kit| kit.get("/api/v1/status").ok()["instance"]["settings_fingerprint"].clone();
    let first = print(&kit);
    let fields = kit.get("/api/v1/config/schema").ok()["fields"].clone();
    let mut personal = Map::new();
    for field in fields.as_array().unwrap() {
        if field["file"] != "personal" {
            continue;
        }
        let key = field["key"].as_str().unwrap();
        let (table, name) = key.split_once('.').unwrap();
        let value = match field["type"]["kind"].as_str().unwrap() {
            "time" => json!("22:00"),
            _ if key == "look.colours" => json!("sage-and-cream"),
            _ if key == "formats.currency_sign" => json!("EUR"),
            _ => another(field, &field["default"]),
        };
        let mut change = Map::new();
        change.insert(name.to_string(), value.clone());
        let body = json!({ table: change }).to_string();
        let got = kit.request(
            "PATCH",
            "/api/v1/personal",
            &As::Admin,
            &[],
            body.as_bytes(),
        );
        assert_eq!(got.ok()[table][name], value, "{key}");
        personal.insert(key.to_string(), value);
    }
    assert!(personal.len() > 15);
    assert_eq!(print(&kit), first);
    for (key, value) in [
        ("instance.name", json!("elsewhere")),
        ("instance.timezone", json!("Europe/Amsterdam")),
        ("instance.port", json!(7801)),
        ("instance.runner_listen", json!("0.0.0.0:7701")),
        ("instance.runner_url", json!("http://desk:7701")),
        ("projects.home", json!("/home/someone/work")),
        ("runner.builtin.engine_socket", json!("/run/other.sock")),
    ] {
        assert!(config::place_keys().contains(&key));
        save_now(&kit, json!({ key: value }));
        assert_eq!(print(&kit), first, "{key}");
    }
    assert_eq!(get(&kit)["fingerprint"], first);
    assert_eq!(kit.get("/api/v1/about").ok()["settings_fingerprint"], first);
    save_now(&kit, json!({ "limits.max_parallel": 9 }));
    assert_ne!(print(&kit), first);
}

#[test]
fn settings_personal_choices_are_checked_and_stay_out_of_the_log() {
    let kit = Kit::new();
    let send = |body: Value| {
        kit.request(
            "PATCH",
            "/api/v1/personal",
            &As::Admin,
            &[],
            body.to_string().as_bytes(),
        )
    };
    assert_eq!(kit.get("/api/v1/personal").ok()["look"]["light"], "system");
    send(json!({ "you": { "name": "Personal-Canary" } })).ok();
    let bad = send(json!({ "look": { "light": "dusk" }, "you": { "nope": 1 } }));
    assert_eq!(bad.status, 422);
    assert_eq!(
        problem_keys(&bad.json())
            .into_iter()
            .collect::<BTreeSet<_>>(),
        ["look.light".to_string(), "you.nope".to_string()].into()
    );
    assert_eq!(send(json!({ "look": 3 })).status, 400);
    assert_eq!(send(json!({ "other": {} })).status, 400);
    assert_eq!(
        kit.get("/api/v1/personal").ok()["you"]["name"],
        "Personal-Canary"
    );
    assert!(
        !kit.log
            .lock()
            .unwrap()
            .join("\n")
            .contains("Personal-Canary")
    );
    assert!(!file(&kit).contains("Personal-Canary"));
}
