//! The settings fingerprint (A27) and the one table of keys (L24).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use config::*;
use proptest::prelude::*;
use serde_json::Value;
use std::collections::BTreeSet;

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

#[test]
fn r28_golden_fingerprint_of_the_defaults() {
    let c = Config::defaults();
    golden("defaults.fingerprint", &format!("{}\n", fingerprint(&c)));
    golden("defaults.canonical", &canonical_settings(&c));
}

#[test]
fn the_fingerprint_is_stable_for_equal_settings() {
    assert_eq!(fingerprint(&example()), fingerprint(&example()));
    assert_eq!(fingerprint(&Config::defaults()).len(), 64);
}

#[test]
fn the_fingerprint_ignores_every_place_key_and_follows_every_settings_key() {
    let base = example();
    let base_json = to_json(&base);
    let base_print = fingerprint(&base);
    let mut seen = 0;
    for (def, block) in all_keys() {
        let mut j = base_json.clone();
        let cell = slot(&mut j, def, block);
        *cell = alt(def, cell);
        let changed = from_json(j.clone());
        assert_ne!(
            to_json(&changed),
            base_json,
            "{} is not a field of Config",
            def.path
        );
        match def.kind {
            Kind::Place => assert_eq!(
                fingerprint(&changed),
                base_print,
                "Place key {} moved the fingerprint",
                def.path
            ),
            Kind::Settings => assert_ne!(
                fingerprint(&changed),
                base_print,
                "Settings key {} does not move the fingerprint",
                def.path
            ),
            Kind::Personal => panic!("{} is a personal key in config.toml", def.path),
        }
        seen += 1;
    }
    assert_eq!(seen, all_keys().len());
}

#[test]
fn place_keys_lists_every_place_key_and_nothing_else() {
    let from_defs: BTreeSet<&str> = all_keys()
        .iter()
        .filter(|(d, _)| d.kind == Kind::Place)
        .map(|(d, _)| d.path)
        .collect();
    let listed: BTreeSet<&str> = place_keys().into_iter().collect();
    assert_eq!(from_defs, listed);
    assert_eq!(place_keys().len(), listed.len());
}

#[test]
fn canonical_settings_holds_no_place_key_and_nothing_personal() {
    let text = canonical_settings(&example());
    for key in place_keys() {
        assert!(
            !text.lines().any(|l| l.starts_with(&format!("{key}="))),
            "{key}"
        );
    }
    for d in PERSONAL_KEYS.iter().filter(|d| d.path != "schema") {
        assert!(
            !text.contains(d.path),
            "{} is reachable from the canonical settings",
            d.path
        );
    }
    for machine in [
        "Europe/Amsterdam",
        "C:\\\\Users",
        "/var/run/docker.sock",
        "D:\\\\Sites",
        "0.0.0.0",
    ] {
        assert!(!text.contains(machine), "{machine}");
    }
}

#[test]
fn personal_keys_are_not_config_keys() {
    let config_paths: BTreeSet<&str> = all_keys().iter().map(|(d, _)| d.path).collect();
    for d in PERSONAL_KEYS.iter().filter(|d| d.path != "schema") {
        assert!(!config_paths.contains(d.path), "{}", d.path);
    }
    assert!(all_keys().iter().all(|(d, _)| d.kind != Kind::Personal));
}

fn leaves(prefix: &str, v: &Value, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(map) => map.iter().for_each(|(k, x)| {
            leaves(
                &if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                },
                x,
                out,
            )
        }),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) => {
            out.insert(prefix.to_string());
        }
    }
}

#[test]
fn every_key_is_a_field_of_config_and_every_field_is_a_key() {
    let j = to_json(&example());
    let mut found = BTreeSet::new();
    for (k, v) in j.as_object().unwrap() {
        match BLOCKS.iter().find(|b| b.name == k) {
            None => leaves(k, v, &mut found),
            Some(b) => {
                let elements: Vec<&Value> = v.as_array().map_or_else(
                    || v.as_object().unwrap().values().collect(),
                    |a| a.iter().collect(),
                );
                for e in elements {
                    for field in e.as_object().unwrap().keys() {
                        found.insert(format!("{}.{field}", b.name));
                    }
                }
            }
        }
    }
    let defined: BTreeSet<String> = all_keys()
        .iter()
        .filter(|(d, b)| !(b.is_some_and(|b| b.form == Form::Map) && d.key() == "id"))
        .map(|(d, _)| d.path.to_string())
        .collect();
    assert_eq!(found, defined);
}

#[test]
fn every_key_has_words_a_kind_and_a_section() {
    let mut file_only = Vec::new();
    for (d, _) in all_keys() {
        assert!(
            !d.label.is_empty() && d.label.chars().count() <= 40,
            "{}: label",
            d.path
        );
        let words = d.help.split_whitespace().count();
        assert!(
            (3..=25).contains(&words),
            "{}: help has {words} words",
            d.path
        );
        assert!(
            d.help.ends_with('.') && d.help.matches(". ").count() <= 1,
            "{}: help is one sentence",
            d.path
        );
        assert!(
            d.kind == Kind::Settings || d.kind == Kind::Place,
            "{}",
            d.path
        );
        assert_ne!(
            d.section,
            Section::Look,
            "{}: Look is personal.toml",
            d.path
        );
        if let Some(c) = d.dangerous {
            assert!(
                c.ends_with('.') && c.split_whitespace().count() <= 25,
                "{}: consequence",
                d.path
            );
        }
        if let Edit::FileOnly(why) = d.edit {
            assert!(why.ends_with('.'));
            file_only.push(d.path);
        }
    }
    assert_eq!(
        file_only,
        vec!["schema", "instance.data_dir"],
        "only the data folder (and the layout version, which is not a choice) is file-only"
    );
}

#[test]
fn every_default_satisfies_its_own_type() {
    let p = parse("");
    assert_eq!(p.problems, vec![]);
    assert_eq!(p.warnings, vec![]);
    let j = serde_json::to_value(&p.config).unwrap();
    assert!(j["instance"]["data_dir"].is_string());
}

#[test]
fn there_is_no_flags_block_and_no_look_or_name_key() {
    for (d, _) in all_keys() {
        for banned in ["flags", "look", "you.", "mark", "colour", "typeface"] {
            assert!(
                !d.path.starts_with(banned) && !d.path.contains(banned),
                "{}",
                d.path
            );
        }
    }
    assert!(
        parse("[flags]\nx = true\n")
            .warnings
            .iter()
            .any(|w| w.path == "flags")
    );
}

#[test]
fn every_one_of_choice_is_accepted_by_the_parser() {
    for (d, b) in all_keys() {
        if let Ty::OneOf(choices) = d.ty {
            for choice in choices {
                let mut j = to_json(&example());
                *slot(&mut j, d, b) = Value::String((*choice).to_string());
                let config = from_json(j);
                assert_eq!(config.get_str(d, b), *choice);
            }
        }
    }
}

trait GetStr {
    fn get_str(&self, def: &Def, block: Option<&Block>) -> String;
}

impl GetStr for Config {
    fn get_str(&self, def: &Def, block: Option<&Block>) -> String {
        let mut j = to_json(self);
        slot(&mut j, def, block).as_str().unwrap().to_string()
    }
}

fn permutation() -> impl Strategy<Value = (Vec<String>, Vec<String>)> {
    prop::collection::vec("[a-z]{1,5}", 0..6)
        .prop_flat_map(|v| (Just(v.clone()), Just(v).prop_shuffle()))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn r28_any_order_of_accounts_forges_projects_and_modules_gives_the_same_canonical_text(
        (accounts, accounts2) in permutation(),
        (forges, forges2) in permutation(),
        (projects, projects2) in permutation(),
        (modules, modules2) in permutation(),
    ) {
        let build = |a: &[String], f: &[String], p: &[String], m: &[String]| {
            let mut c = example();
            c.runtime_account = a.iter().map(|id| RuntimeAccount { id: id.clone(), runtime: RuntimeKind::Scripted, provider: None, auth: None, api_key: None, credentials: None }).collect();
            c.forge = f.iter().map(|id| Forge { id: id.clone(), kind: ForgeKind::Local, token: None, api_url: None }).collect();
            c.project = p.iter().map(|id| ProjectFolder { id: id.clone(), path: format!("/p/{id}") }).collect();
            c.modules.enabled = m.to_vec();
            c
        };
        let one = build(&accounts, &forges, &projects, &modules);
        let two = build(&accounts2, &forges2, &projects2, &modules2);
        prop_assert_eq!(canonical_settings(&one), canonical_settings(&two));
        prop_assert_eq!(fingerprint(&one), fingerprint(&two));
    }
}
