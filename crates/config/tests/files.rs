//! Parsing, rendering, patching and the generated text, against the whole file.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use config::*;
use proptest::prelude::*;
use serde_json::{Map, Value, json};

fn golden(name: &str, actual: &str) {
    let path = format!("{}/golden/{name}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var("UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, actual).unwrap();
    }
    let want = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("golden file {path} is missing; run once with UPDATE_GOLDEN=1"));
    assert_eq!(
        actual,
        want.replace("\r\n", "\n"),
        "golden file {name} differs; if the change is meant, run with UPDATE_GOLDEN=1"
    );
}

fn set(path: &str, value: Value) -> Change {
    Change::Set {
        path: path.to_string(),
        value,
    }
}

#[test]
fn the_spec_example_parses_clean() {
    let p = parse(EXAMPLE);
    assert_eq!(p.problems, vec![]);
    assert_eq!(p.warnings, vec![]);
    assert_eq!(p.config.runtime_account.len(), 2);
    assert_eq!(p.config.profiles["reviewer"].timeout_minutes, 20);
    assert_eq!(
        p.config.budget.self_work_sprint_until.as_deref(),
        Some("2027-01-10T00:00:00Z")
    );
}

#[test]
fn golden_render_of_the_defaults() {
    golden("defaults.config.toml", &render(&Config::defaults()));
}

#[test]
fn render_is_deterministic_and_reads_back_to_the_same_config() {
    for c in [Config::defaults(), example()] {
        let text = render(&c);
        let back = parse(&text);
        assert_eq!(back.problems, vec![], "{text}");
        assert_eq!(back.warnings, vec![]);
        assert_eq!(back.config, c);
        assert_eq!(render(&back.config), text);
    }
}

#[test]
fn render_sorts_blocks_by_id_and_comments_each_section() {
    let mut c = example();
    c.forge.reverse();
    c.runtime_account.reverse();
    let text = render(&c);
    assert!(text.find("id = \"github\"").unwrap() < text.find("id = \"local\"").unwrap());
    assert!(text.contains("# Code host connections."));
    assert!(text.contains("[profiles.small]"));
    assert_eq!(render(&example()), text);
}

#[test]
fn defaults_start_on_the_scripted_account_and_the_local_forge() {
    let c = Config::defaults();
    assert!(c.profiles.values().all(|p| p.account == "scripted"));
    assert_eq!(
        c.forge.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
        vec!["local"]
    );
    assert!(c.runner.builtin.enabled);
    assert!(c.project.is_empty());
}

#[test]
fn golden_reference_markdown() {
    golden("reference.md", &reference_markdown());
}

#[test]
fn schema_json_lists_every_key_with_every_field() {
    let j = schema_json();
    let keys = j["keys"].as_array().unwrap();
    assert_eq!(keys.len(), all_keys().len());
    for k in keys {
        for field in [
            "path",
            "block",
            "label",
            "help",
            "type",
            "default",
            "need",
            "section",
            "level",
            "needs_restart",
            "dangerous",
            "kind",
            "editable",
            "file_only_reason",
        ] {
            assert!(k.get(field).is_some(), "{} lacks {field}", k["path"]);
        }
    }
    let data_dir = keys
        .iter()
        .find(|k| k["path"] == "instance.data_dir")
        .unwrap();
    assert_eq!(data_dir["editable"], false);
    assert!(
        data_dir["file_only_reason"]
            .as_str()
            .unwrap()
            .contains("by hand")
    );
    let reserve = keys
        .iter()
        .find(|k| k["path"] == "budget.reserve_for_human_percent")
        .unwrap();
    assert_eq!(
        reserve["type"],
        json!({ "kind": "percent", "min": 0, "max": 100 })
    );
    assert!(reserve["dangerous"].is_string());
    assert_eq!(j["blocks"].as_array().unwrap().len(), 4);
}

#[test]
fn every_section_has_keys_and_every_key_a_visible_section() {
    let j = schema_json();
    let sections: Vec<&str> = j["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap())
        .collect();
    for k in j["keys"].as_array().unwrap() {
        assert!(
            sections.contains(&k["section"].as_str().unwrap()),
            "{}",
            k["path"]
        );
    }
    for s in sections.iter().filter(|s| **s != "Look") {
        assert!(
            j["keys"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k["section"] == *s),
            "{s}"
        );
    }
}

#[test]
fn l24_every_text_is_generated_from_the_one_definition_of_each_key() {
    let schema = schema_json();
    let reference = reference_markdown();
    for (d, b) in all_keys() {
        let key = schema["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["path"] == d.path)
            .unwrap();
        assert_eq!(key["help"], d.help);
        assert_eq!(key["label"], d.label);
        let text = explain(&written_path(d, b));
        assert!(
            text.contains(d.help) && text.contains(d.label),
            "{}",
            d.path
        );
        assert!(
            reference.contains(&format!(
                "| `{}` | {} |",
                d.path,
                d.help.replace('|', "\\|")
            )),
            "{}",
            d.path
        );
    }
}

#[test]
fn r4_a_key_from_a_future_version_does_not_stop_the_file_being_read() {
    let text = format!("{EXAMPLE}\n[future]\nthing = 1\n");
    let p = parse(&text);
    assert_eq!(p.problems, vec![]);
    assert_eq!(p.warnings.len(), 1);
    assert_eq!(p.warnings[0].path, "future");
    assert_eq!(p.config, example());
}

#[test]
fn explain_is_generated_from_the_definitions() {
    let text = explain("limits.max_parallel");
    assert!(text.contains("Agents working at once"));
    assert!(text.contains("whole number from 1 to 64"));
    assert!(text.contains("Default: 4"));
    assert!(explain("runtime_account.main.auth").contains("must be stated"));
    assert!(explain("instance.data_dir").contains("Only changed by editing the file"));
    assert!(explain("policy.merge").contains("Careful:"));
    let unknown = explain("limits.nope");
    assert!(unknown.contains("no setting called") && unknown.contains("limits.max_parallel"));
}

#[test]
fn a_credential_key_accepts_only_a_reference() {
    for (d, b) in all_keys().into_iter().filter(|(d, _)| d.ty == Ty::Secret) {
        let path = written_path(d, b);
        let err = patch(EXAMPLE, &[set(&path, json!("sk-ant-realvalue-123"))]).unwrap_err();
        assert_eq!(err.len(), 1, "{path}");
        assert_eq!(err[0].path, path);
        assert!(
            !err[0].to_string().contains("sk-ant-realvalue"),
            "{path} echoed the value"
        );
        let ok = patch(EXAMPLE, &[set(&path, json!("env:SOME_NAME"))]).unwrap();
        assert!(ok.contains("env:SOME_NAME"));
    }
}

#[test]
fn patch_changes_only_the_asked_key_and_keeps_comments_and_order() {
    let new = patch(EXAMPLE, &[set("limits.max_parallel", json!(6))]).unwrap();
    assert_eq!(
        new,
        EXAMPLE.replace("max_parallel = 4 ", "max_parallel = 6 ")
    );
    assert_eq!(patch(EXAMPLE, &[]).unwrap(), EXAMPLE);
}

#[test]
fn patch_sets_keys_in_blocks_by_id_and_creates_what_is_missing() {
    let new = patch(
        EXAMPLE,
        &[
            set("profiles.small.model", json!("tiny")),
            set("forge.github.token", json!("env:GH_TOKEN")),
        ],
    )
    .unwrap();
    let c = parse(&new).config;
    assert_eq!(c.profiles["small"].model, "tiny");
    assert_eq!(
        c.forge
            .iter()
            .find(|f| f.id == "github")
            .unwrap()
            .token
            .as_deref(),
        Some("env:GH_TOKEN")
    );
    let from_nothing = patch(
        "",
        &[
            set("budget.ticket_cost_ceiling.small", json!(4)),
            set("limits.max_parallel", json!(2)),
        ],
    )
    .unwrap();
    let c = parse(&from_nothing);
    assert_eq!(c.problems, vec![]);
    assert_eq!(c.config.budget.ticket_cost_ceiling.small, Money::units(4));
    assert_eq!(c.config.limits.max_parallel, 2);
}

#[test]
fn patch_reset_takes_the_key_out() {
    let new = patch(
        EXAMPLE,
        &[
            Change::Reset {
                path: "limits.per_project".into(),
            },
            Change::Reset {
                path: "profiles.small.max_turns".into(),
            },
        ],
    )
    .unwrap();
    assert!(!new.contains("per_project"));
    assert_eq!(parse(&new).config.limits.per_project, 2);
    // The default of the small effort is its seed's 150, the number the engine starts with, not
    // the 300 that stands for a key of an effort nobody seeded.
    assert_eq!(parse(&new).config.profiles["small"].max_turns, 150);
}

#[test]
fn patch_adds_and_removes_blocks() {
    let fields: Map<String, Value> = json!({ "id": "docs", "path": "D:\\Docs" })
        .as_object()
        .unwrap()
        .clone();
    let new = patch(
        EXAMPLE,
        &[Change::AddBlock {
            kind: "project".into(),
            fields,
        }],
    )
    .unwrap();
    assert_eq!(parse(&new).config.project.len(), 2);
    let back = patch(
        &new,
        &[Change::RemoveBlock {
            kind: "project".into(),
            id: "docs".into(),
        }],
    )
    .unwrap();
    assert_eq!(parse(&back).config, example());
    let effort: Map<String, Value> = json!({ "id": "huge", "account": "main", "model": "m" })
        .as_object()
        .unwrap()
        .clone();
    let with_effort = patch(
        EXAMPLE,
        &[Change::AddBlock {
            kind: "profiles".into(),
            fields: effort,
        }],
    )
    .unwrap();
    assert_eq!(parse(&with_effort).config.profiles["huge"].account, "main");
    let without = patch(
        &with_effort,
        &[Change::RemoveBlock {
            kind: "profiles".into(),
            id: "huge".into(),
        }],
    )
    .unwrap();
    assert_eq!(parse(&without).config, example());
    let last_project = patch(
        EXAMPLE,
        &[Change::RemoveBlock {
            kind: "project".into(),
            id: "my-site".into(),
        }],
    )
    .unwrap();
    assert!(parse(&last_project).config.project.is_empty());
}

#[test]
fn patch_returns_every_problem_against_its_key_and_applies_nothing() {
    let err = patch(
        EXAMPLE,
        &[
            set("limits.max_parallel", json!(0)),
            set("limits.per_project", json!(3)),
            set("instance.data_dir", json!("/elsewhere")),
            set("limits.nope", json!(1)),
            set("profiles.small.account", json!("nobody")),
            Change::RemoveBlock {
                kind: "forge".into(),
                id: "missing".into(),
            },
        ],
    )
    .unwrap_err();
    let paths: Vec<&str> = err.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "limits.max_parallel",
            "instance.data_dir",
            "limits.nope",
            "forge[missing]"
        ]
    );
    let after_cross =
        patch(EXAMPLE, &[set("profiles.small.account", json!("nobody"))]).unwrap_err();
    assert_eq!(after_cross[0].path, "profiles.small.account");
}

#[test]
fn patch_of_a_broken_file_names_the_line() {
    let err = patch("a = = 1\n", &[set("limits.max_parallel", json!(2))]).unwrap_err();
    assert_eq!(err.len(), 1);
    assert!(err[0].message.contains("line 1"));
}

#[test]
fn every_key_can_be_set_through_patch_and_reads_back() {
    for (d, b) in all_keys() {
        if matches!(d.edit, Edit::FileOnly(_))
            || d.path.starts_with("policy.work_failures")
            || d.key() == "id"
            || d.path == "profiles.account"
        {
            continue;
        }
        let mut j = to_json(&example());
        let value = alt(d, slot(&mut j, d, b));
        let path = written_path(d, b);
        let new = patch(
            EXAMPLE,
            &[set(
                &path,
                if matches!(d.ty, Ty::Money { .. }) {
                    json!(value.as_i64().unwrap() as f64 / 1e6)
                } else {
                    value.clone()
                },
            )],
        )
        .unwrap_or_else(|e| panic!("{path}: {e:?}"));
        let mut read = to_json(&parse(&new).config);
        assert_eq!(*slot(&mut read, d, b), value, "{path}");
    }
}

#[test]
fn the_three_failure_counts_must_rise() {
    let err = patch(
        EXAMPLE,
        &[set("policy.work_failures_escalate_at", json!(3))],
    )
    .unwrap_err();
    assert_eq!(err[0].path, "policy.work_failures_park_at");
}

fn known_paths() -> Vec<String> {
    all_keys().iter().map(|(d, _)| d.path.to_string()).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn parse_never_panics_on_arbitrary_text(text in "\\PC{0,300}") {
        let p = parse(&text);
        let _ = (p.problems.len(), p.warnings.len());
    }

    #[test]
    fn parse_never_panics_on_toml_shaped_text(
        lines in prop::collection::vec((prop::sample::select(known_paths()), "[\\w\\[\\]\",.\\-: ]{0,24}"), 0..12),
    ) {
        let text: String = lines.iter().map(|(k, v)| format!("[{}]\n{} = {v}\n", k.rsplit_once('.').map_or("x", |(t, _)| t), k.rsplit('.').next().unwrap_or("k"))).collect();
        let _ = parse(&text);
        let _ = Personal::parse(&text);
    }

    #[test]
    fn patch_never_panics_and_never_returns_a_file_with_problems(
        text in "\\PC{0,200}",
        path in prop_oneof![prop::sample::select(known_paths()), "[a-z_.\\[\\]]{0,24}"],
        value in prop_oneof![any::<i64>().prop_map(|n| json!(n)), any::<bool>().prop_map(|b| json!(b)), "\\PC{0,20}".prop_map(|s| json!(s)), Just(Value::Null), Just(json!([1, "a"]))],
    ) {
        for base in [text.as_str(), EXAMPLE, ""] {
            if let Ok(new) = patch(base, &[Change::Set { path: path.clone(), value: value.clone() }, Change::Reset { path: path.clone() }]) {
                prop_assert_eq!(parse(&new).problems, vec![]);
            }
            let _ = patch(base, &[Change::AddBlock { kind: path.clone(), fields: Map::new() }, Change::RemoveBlock { kind: path.clone(), id: path.clone() }]);
        }
    }

    #[test]
    fn personal_parse_and_patch_never_panic(
        text in "\\PC{0,300}",
        path in prop_oneof![prop::sample::select(PERSONAL_KEYS.iter().map(|d| d.path.to_string()).collect::<Vec<_>>()), "[a-z_.]{0,16}"],
        value in prop_oneof![any::<i64>().prop_map(|n| json!(n)), "\\PC{0,20}".prop_map(|s| json!(s))],
    ) {
        let p = Personal::parse(&text);
        let _ = p.personal.render();
        if let Ok(new) = Personal::patch(&text, &[Change::Set { path, value }]) {
            prop_assert_eq!(Personal::parse(&new).problems, vec![]);
        }
    }
}
