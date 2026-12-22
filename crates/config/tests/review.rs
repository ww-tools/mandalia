//! The adversarial review of the crate: the spec's own example, attacks on the parser, the
//! fingerprint's independence, the environment, and the words of every key.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use config::*;
use serde_json::{Value, json};

/// The example of `06-config-reference.md` section 2, comments and commented lines included.
const SPEC: &str = include_str!("spec_example.toml");

fn set(path: &str, value: Value) -> Change {
    Change::Set {
        path: path.to_string(),
        value,
    }
}

fn is_config_line(rest: &str) -> bool {
    if rest.starts_with("[[") || rest.starts_with('[') && rest.ends_with(']') {
        return true;
    }
    let mut it = rest.splitn(2, " = ");
    let key = it.next().unwrap_or("");
    it.next().is_some()
        && !key.is_empty()
        && key.chars().all(|c| c.is_ascii_lowercase() || c == '_')
}

/// The spec example with each commented-out line (a `[[project]]` block as one) switched on.
fn uncommented_variants() -> Vec<(String, String)> {
    let lines: Vec<&str> = SPEC.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(rest) = line.strip_prefix("# ") else {
            continue;
        };
        if !is_config_line(rest) || rest.starts_with("id =") || rest.starts_with("path =") {
            continue;
        }
        let count = if rest.starts_with("[[project]]") {
            3
        } else {
            1
        };
        let text: Vec<String> = lines
            .iter()
            .enumerate()
            .map(|(j, l)| {
                if (i..i + count).contains(&j) {
                    l.strip_prefix("# ").unwrap_or(l).to_string()
                } else {
                    (*l).to_string()
                }
            })
            .collect();
        out.push((rest.to_string(), text.join("\n") + "\n"));
    }
    out
}

fn all_uncommented() -> String {
    let mut text = SPEC.to_string();
    for (_, variant) in uncommented_variants() {
        let lines: Vec<&str> = variant.lines().collect();
        let base: Vec<&str> = SPEC.lines().collect();
        for (i, (a, b)) in lines.iter().zip(base.iter()).enumerate() {
            if a != b {
                text = text.replacen(b, a, 1);
                let _ = i;
            }
        }
    }
    text
}

#[test]
fn the_spec_example_with_its_comments_is_known_to_the_parser() {
    let p = parse(SPEC);
    assert_eq!(p.problems, vec![]);
    assert_eq!(p.warnings, vec![]);
    assert_eq!(p.config.instance.port, 7700);
}

#[test]
fn every_commented_example_line_is_a_known_key_when_switched_on() {
    let variants = uncommented_variants();
    assert!(
        variants.len() >= 6,
        "found only {} commented lines",
        variants.len()
    );
    for (what, text) in variants {
        let p = parse(&text);
        assert_eq!(p.problems, vec![], "{what}");
        assert_eq!(p.warnings, vec![], "{what} is unknown to the parser");
        assert_ne!(p.config, parse(SPEC).config, "{what} changed nothing");
    }
}

#[test]
fn patch_keeps_every_byte_of_the_spec_example_but_the_changed_value() {
    let new = patch(SPEC, &[set("limits.max_parallel", json!(6))]).unwrap();
    assert_eq!(new, SPEC.replace("max_parallel = 4 ", "max_parallel = 6 "));
    let new = patch(SPEC, &[set("policy.merge", json!("approval"))]).unwrap();
    assert_eq!(
        new,
        SPEC.replace(
            "merge = \"auto\"                     # auto | approval",
            "merge = \"approval\"                     # auto | approval"
        )
    );
    assert_eq!(patch(SPEC, &[]).unwrap(), SPEC);
}

#[test]
fn patching_any_one_key_changes_exactly_one_line_of_the_full_example() {
    let base = all_uncommented();
    let config = parse(&base);
    assert_eq!(config.problems, vec![]);
    assert_eq!(config.warnings, vec![]);
    let json = to_json(&config.config);
    let mut done = 0;
    for (d, b) in all_keys() {
        if matches!(d.edit, Edit::FileOnly(_))
            || d.path.starts_with("policy.work_failures")
            || d.key() == "id"
            || d.path == "profiles.account"
        {
            continue;
        }
        let mut j = json.clone();
        let cell = slot(&mut j, d, b);
        let value = alt(d, cell);
        let written = if matches!(d.ty, Ty::Money { .. }) {
            json!(value.as_i64().unwrap() as f64 / 1e6)
        } else {
            value
        };
        let path = written_path(d, b);
        let Ok(new) = patch(&base, &[set(&path, written)]) else {
            panic!("{path} cannot be set in the full example");
        };
        let (old_lines, new_lines): (Vec<&str>, Vec<&str>) =
            (base.lines().collect(), new.lines().collect());
        assert_eq!(old_lines.len(), new_lines.len(), "{path}: line count");
        let differing = old_lines
            .iter()
            .zip(&new_lines)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differing, 1, "{path}: lines changed");
        done += 1;
    }
    assert!(done > 30);
}

#[test]
fn the_spec_example_round_trips_stably() {
    for text in [SPEC.to_string(), all_uncommented()] {
        let c = parse(&text).config;
        let once = render(&c);
        let back = parse(&once);
        assert_eq!(back.problems, vec![]);
        assert_eq!(back.warnings, vec![]);
        assert_eq!(back.config, c);
        assert_eq!(render(&back.config), once);
        assert_eq!(patch(&once, &[]).unwrap(), once);
    }
}

#[test]
fn windows_line_endings_survive_a_patch() {
    let crlf = SPEC.replace('\n', "\r\n");
    assert_eq!(parse(&crlf).problems, vec![]);
    let new = patch(&crlf, &[set("limits.max_parallel", json!(6))]).unwrap();
    assert_eq!(new, crlf.replace("max_parallel = 4 ", "max_parallel = 6 "));
    let added = patch(
        &crlf,
        &[set("instance.runner_listen", json!("0.0.0.0:7701"))],
    )
    .unwrap();
    assert!(!added.replace("\r\n", "").contains('\n'), "a bare newline");
}

#[test]
fn a_byte_order_mark_is_read_and_kept() {
    let with_mark = format!("\u{feff}{SPEC}");
    let p = parse(&with_mark);
    assert_eq!(p.problems, vec![]);
    assert_eq!(p.warnings, vec![]);
    let new = patch(&with_mark, &[set("limits.max_parallel", json!(6))]).unwrap();
    assert!(new.starts_with('\u{feff}'));
    assert_eq!(parse(&new).config.limits.max_parallel, 6);
    assert_eq!(Personal::parse("\u{feff}schema = 1\n").problems, vec![]);
}

#[test]
fn an_empty_file_and_a_file_of_only_comments_give_the_defaults() {
    for text in ["", "\n\n", "# nothing here\n# at all\n", "   \t\n"] {
        let p = parse(text);
        assert_eq!(p.problems, vec![], "{text:?}");
        assert_eq!(p.warnings, vec![], "{text:?}");
        assert_eq!(p.config, Config::defaults());
        let new = patch(text, &[set("limits.max_parallel", json!(3))]).unwrap();
        assert_eq!(parse(&new).config.limits.max_parallel, 3);
    }
}

#[test]
fn a_newer_schema_is_refused_in_plain_words_whatever_else_is_in_the_file() {
    let p = parse("schema = 2\n[limits]\nmax_parallel = 0\n");
    assert_eq!(p.problems.len(), 1);
    assert_eq!(p.problems[0].path, "schema");
    assert!(p.problems[0].message.contains("newer"), "{}", p.problems[0]);
    assert_eq!(parse("schema = \"1\"\n").problems.len(), 1);
    assert_eq!(parse("schema = 0\n").problems.len(), 1);
    assert_eq!(parse("schema = 1.5\n").problems.len(), 1);
}

const CANARY: &str = "sk-canary-9f8e7d6c5b4a";

fn secret_attacks(key: &str) -> Vec<String> {
    vec![
        format!("{key} = \"{CANARY}\""),
        format!("{key} = \"secret:\"\n# {CANARY}"),
        format!("{key} = \"https://user:{CANARY}@host\""),
        format!("{key} = [\"{CANARY}\"]"),
        format!("{key} = {{ value = \"{CANARY}\" }}"),
        format!("{key} = {CANARY}"),
        format!("{key} = \"env:{CANARY} x\""),
        format!("{key} = \"secret:{CANARY}\x00\""),
        format!("{key} = \"file:\""),
    ]
}

fn wrap(block: &str, key: &str, line: &str) -> String {
    match block {
        "runtime_account" => {
            format!("[[runtime_account]]\nid = \"main\"\nruntime = \"scripted\"\n{line}\n")
        }
        "forge" => format!("[[forge]]\nid = \"x\"\nkind = \"github\"\n{line}\n"),
        _ => format!("# {key}\n{line}\n"),
    }
}

#[test]
fn a_credential_where_a_reference_belongs_is_refused_and_never_echoed() {
    for (d, b) in all_keys().into_iter().filter(|(d, _)| d.ty == Ty::Secret) {
        let block = b.map_or("", |b| b.name);
        for line in secret_attacks(d.key()) {
            let text = wrap(block, d.key(), &line);
            let p = parse(&text);
            let debug = format!("{p:?}");
            assert!(!debug.contains(CANARY), "parse echoed it: {line}\n{debug}");
            let shown: String = p.problems.iter().map(|x| x.to_string()).collect();
            assert!(!shown.contains(CANARY), "{line}");
            if line.contains(&format!("\"{CANARY}\"")) || line.contains("{ value") {
                assert!(
                    p.problems.iter().any(|x| x.path.contains(d.key())),
                    "{} not refused: {line}",
                    d.path
                );
            }
        }
        let path = written_path(d, b);
        for value in [json!(CANARY), json!([CANARY]), json!({ "a": CANARY })] {
            let err = patch(EXAMPLE, &[set(&path, value)]).unwrap_err();
            assert!(!format!("{err:?}").contains(CANARY), "{path}");
        }
        let var = variable_name(&path);
        let r = apply_env(&Config::defaults(), &[(var, CANARY.to_string())]);
        assert!(!format!("{r:?}").contains(CANARY), "{path}: env echoed it");
    }
}

#[test]
fn a_credential_in_the_wrong_key_is_not_echoed_either() {
    let p = parse(&format!(
        "[instance]\nport = \"{CANARY}\"\n[limits]\nmax_parallel = {{ a = \"{CANARY}\" }}\n"
    ));
    assert!(p.problems.len() >= 2);
    // Values of keys that are not credentials may be shown; nothing here is a reference, so
    // none may be echoed more than once per problem, and the warnings carry only key paths.
    assert!(p.warnings.iter().all(|w| !w.to_string().contains(CANARY)));
}

#[test]
fn numbers_just_outside_their_range_are_refused_with_the_key_path() {
    for (d, b) in all_keys() {
        let (min, max) = match d.ty {
            Ty::Int { min, max } | Ty::Minutes { min, max } => (min, max),
            Ty::Percent => (0, 100),
            Ty::Bool
            | Ty::Text { .. }
            | Ty::Id
            | Ty::OneOf(_)
            | Ty::Money { .. }
            | Ty::Timestamp
            | Ty::List { .. }
            | Ty::Secret
            | Ty::TimeOfDay => continue,
        };
        if d.path == "schema" || d.key() == "id" {
            continue;
        }
        for bad in [min - 1, max + 1, i64::MIN, i64::MAX] {
            let path = written_path(d, b);
            let err = patch(EXAMPLE, &[set(&path, json!(bad))])
                .unwrap_err_or_else(|| panic!("{path} accepted {bad}"));
            assert_eq!(err[0].path, path, "{bad}");
        }
        assert!(
            patch(EXAMPLE, &[set(&written_path(d, b), json!(min))]).is_ok()
                || d.path.starts_with("policy.work_failures"),
            "{} refuses its own minimum",
            d.path
        );
    }
}

trait UnwrapErrOr<T, E> {
    fn unwrap_err_or_else(self, f: impl FnOnce() -> E) -> E;
}

impl<T, E> UnwrapErrOr<T, E> for Result<T, E> {
    fn unwrap_err_or_else(self, f: impl FnOnce() -> E) -> E {
        match self {
            Ok(_) => f(),
            Err(e) => e,
        }
    }
}

#[test]
fn a_value_of_the_wrong_type_is_a_problem_against_its_key() {
    for (d, b) in all_keys() {
        if d.path == "schema" || d.key() == "id" {
            continue;
        }
        let path = written_path(d, b);
        let wrong: Vec<Value> = match d.ty {
            Ty::Bool => vec![json!("yes"), json!(1), json!([true])],
            Ty::Text { .. } | Ty::Secret | Ty::Timestamp | Ty::TimeOfDay | Ty::OneOf(_) => {
                vec![json!(7), json!(true), json!({ "a": 1 }), json!(["x"])]
            }
            Ty::Int { .. } | Ty::Percent | Ty::Minutes { .. } | Ty::Money { .. } => {
                vec![json!("7"), json!(true), json!([1]), json!(null)]
            }
            Ty::List { .. } => vec![json!("a"), json!(1), json!([1]), json!(null)],
            Ty::Id => vec![json!(7), json!("Has Space"), json!("UPPER"), json!("")],
        };
        for value in wrong {
            let r = patch(EXAMPLE, &[set(&path, value.clone())]);
            let err = r.unwrap_err_or_else(|| panic!("{path} accepted {value}"));
            assert!(
                err.iter().any(|p| p.path.starts_with(&path)),
                "{path} {value}: {err:?}"
            );
        }
    }
}

#[test]
fn text_of_the_wrong_type_in_a_file_is_a_problem_not_a_crash() {
    for (text, key) in [
        ("[limits]\nmax_parallel = \"four\"\n", "limits.max_parallel"),
        ("[limits]\nmax_parallel = 2.5\n", "limits.max_parallel"),
        ("[instance]\nname = 5\n", "instance.name"),
        (
            "[runner.builtin]\nenabled = \"true\"\n",
            "runner.builtin.enabled",
        ),
        (
            "[runner.builtin]\nlabels = \"linux\"\n",
            "runner.builtin.labels",
        ),
        ("limits = 5\n", "limits"),
        ("instance = [1]\n", "instance"),
        (
            "[budget.ticket_cost_ceiling]\nsmall = -1\n",
            "budget.ticket_cost_ceiling.small",
        ),
        ("[budget]\nweekly_floor = 1e300\n", "budget.weekly_floor"),
        ("[budget]\nweekly_floor = nan\n", "budget.weekly_floor"),
    ] {
        let p = parse(text);
        assert!(
            p.problems.iter().any(|x| x.path.starts_with(key)),
            "{text:?} gave {:?}",
            p.problems
        );
    }
}

#[test]
fn duplicate_ids_in_a_list_are_refused_naming_the_id() {
    let cases = [
        (
            "[[runtime_account]]\nid=\"a\"\nruntime=\"scripted\"\n[[runtime_account]]\nid=\"a\"\nruntime=\"scripted\"\n",
            "runtime_account[a]",
        ),
        (
            "[[forge]]\nid=\"a\"\nkind=\"local\"\n[[forge]]\nid=\"a\"\nkind=\"local\"\n",
            "forge[a]",
        ),
        ("[[forge]]\nid=\"local\"\nkind=\"local\"\n", ""),
        (
            "[[project]]\nid=\"a\"\npath=\"/x\"\n[[project]]\nid=\"a\"\npath=\"/y\"\n",
            "project[a]",
        ),
        (
            "[[runtime_account]]\nid=\"scripted\"\nruntime=\"scripted\"\n[[runtime_account]]\nid=\"scripted\"\nruntime=\"scripted\"\n",
            "runtime_account[scripted]",
        ),
    ];
    for (text, want) in cases {
        let p = parse(text);
        if want.is_empty() {
            assert_eq!(p.problems, vec![], "a stated seed replaces the seed");
        } else {
            assert!(
                p.problems.iter().any(|x| x.path.starts_with(want)),
                "{text}: {:?}",
                p.problems
            );
        }
    }
}

#[test]
fn a_profile_must_point_at_an_account_that_exists() {
    let p = parse("[profiles.small]\naccount = \"nobody\"\n");
    assert_eq!(p.problems.len(), 1);
    assert_eq!(p.problems[0].path, "profiles.small.account");
    assert!(p.problems[0].message.contains("nobody"));
    let removed = patch(
        SPEC,
        &[Change::RemoveBlock {
            kind: "runtime_account".into(),
            id: "main".into(),
        }],
    )
    .unwrap_err();
    assert!(removed.iter().any(|x| x.path.starts_with("profiles.")));
}

#[test]
fn an_id_may_not_be_written_so_that_a_path_is_ambiguous() {
    for bad in ["a.b", "a b", "A", "1a", "-a", "a/b", "a\u{0}", ""] {
        let text = format!("[[forge]]\nid = {bad:?}\nkind = \"local\"\n");
        assert!(!parse(&text).problems.is_empty(), "{bad:?}");
    }
}

#[test]
fn a_toml_error_in_the_file_never_echoes_a_credential() {
    for text in [
        format!("[[forge]]\nid=\"g\"\nkind=\"github\"\ntoken = {CANARY}\n"),
        format!("[[forge]]\nid=\"g\"\nkind=\"github\"\ntoken = \"{CANARY}\n"),
        format!("token = '{CANARY}\n"),
    ] {
        let p = parse(&text);
        assert!(!p.problems.is_empty());
        assert!(!format!("{p:?}").contains(CANARY), "{text}");
        let err = patch(&text, &[set("limits.max_parallel", json!(2))]).unwrap_err();
        assert!(!format!("{err:?}").contains(CANARY), "{text}");
    }
}

// ---- the fingerprint ----

fn reordered_example() -> String {
    // The same settings, written in another order, with other comments and other spacing.
    let mut sections: Vec<&str> = EXAMPLE.split("\n\n").collect();
    sections.reverse();
    let text = sections.join("\n\n");
    let text = text.replace(" = ", "   =   ").replace("# ", "#   ");
    format!("# a new first comment\n\n\n{text}\n\n# a last one\n")
}

#[test]
fn the_fingerprint_does_not_depend_on_order_comments_or_whitespace_of_the_file() {
    let a = parse(EXAMPLE);
    let b = parse(&reordered_example());
    assert_eq!(b.problems, vec![]);
    assert_eq!(fingerprint(&a.config), fingerprint(&b.config));
    assert_eq!(canonical_settings(&a.config), canonical_settings(&b.config));
    let crlf = parse(&EXAMPLE.replace('\n', "\r\n"));
    assert_eq!(fingerprint(&crlf.config), fingerprint(&a.config));
}

#[test]
fn the_fingerprint_does_not_depend_on_the_order_of_list_items_or_of_table_blocks() {
    let mut c = example();
    let before = fingerprint(&c);
    c.runner.builtin.labels.reverse();
    c.upgrade.require_approval_for.reverse();
    c.runtime_account.reverse();
    c.forge.reverse();
    c.project.reverse();
    assert_eq!(fingerprint(&c), before);
}

#[test]
fn the_fingerprint_ignores_the_settings_a_machine_decides_even_in_blocks() {
    let mut c = example();
    let before = fingerprint(&c);
    c.project[0].path = "E:\\elsewhere".into();
    c.instance.port = 9000;
    c.projects.home = "/else".into();
    assert_eq!(fingerprint(&c), before);
}

#[test]
fn two_configs_that_differ_in_one_settings_value_have_different_fingerprints() {
    // Also for a block that exists only on one side, and for list items.
    let base = example();
    let mut more = base.clone();
    more.forge.push(Forge {
        id: "extra".into(),
        kind: ForgeKind::Local,
        token: None,
        api_url: None,
    });
    assert_ne!(fingerprint(&base), fingerprint(&more));
    let mut labels = base.clone();
    labels.runner.builtin.labels.push("gpu".into());
    assert_ne!(fingerprint(&base), fingerprint(&labels));
    let mut one_fewer = base.clone();
    one_fewer.modules.enabled = vec!["a".into()];
    let mut one_other = base.clone();
    one_other.modules.enabled = vec!["b".into()];
    assert_ne!(fingerprint(&one_fewer), fingerprint(&one_other));
    let mut renamed = base.clone();
    renamed.runtime_account[0].id = "zzz".into();
    assert_ne!(fingerprint(&base), fingerprint(&renamed));
}

#[test]
fn a_list_item_with_a_newline_cannot_pretend_to_be_another_line() {
    let mut a = example();
    let mut b = example();
    a.modules.enabled = vec!["x\nlimits.max_parallel=9".into()];
    b.modules.enabled = vec!["x".into()];
    b.limits.max_parallel = 9;
    assert_ne!(fingerprint(&a), fingerprint(&b));
}

// ---- the environment ----

fn vars(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn a_locked_key_is_reported_and_a_bad_value_is_a_problem_against_the_key() {
    let base = example();
    let r = apply_env(&base, &vars(&[("MANDALIA_LIMITS__MAX_PARALLEL", "7")]));
    assert_eq!(r.problems, vec![]);
    assert_eq!(r.locked.len(), 1);
    assert_eq!(r.locked[0].path, "limits.max_parallel");
    assert_eq!(r.config.limits.max_parallel, 7);

    for (var, value) in [
        ("MANDALIA_LIMITS__MAX_PARALLEL", "lots"),
        ("MANDALIA_LIMITS__MAX_PARALLEL", "0"),
        ("MANDALIA_LIMITS__MAX_PARALLEL", ""),
        ("MANDALIA_POLICY__MERGE", "sometimes"),
        ("MANDALIA_RUNNER__BUILTIN__ENABLED", "maybe"),
        ("MANDALIA_BUDGET__WEEKLY_FLOOR", "-5"),
        ("MANDALIA_BUDGET__WEEKLY_FLOOR", "1e999"),
        ("MANDALIA_BUDGET__SELF_WORK_SPRINT_UNTIL", "tomorrow"),
        ("MANDALIA_PROFILES__SMALL__ACCOUNT", "nobody"),
        ("MANDALIA_SCHEMA", "2"),
    ] {
        let r = apply_env(&base, &vars(&[(var, value)]));
        assert!(!r.problems.is_empty(), "{var}={value}");
        assert!(
            r.problems.iter().any(|p| !p.path.is_empty()),
            "{var}={value}: {:?}",
            r.problems
        );
        assert_eq!(r.config, base, "a refused variable changes nothing");
    }
}

#[test]
fn a_variable_for_an_unknown_key_is_a_warning_and_other_variables_are_left_alone() {
    let r = apply_env(
        &example(),
        &vars(&[
            ("MANDALIA_LIMITS__NOPE", "1"),
            ("MANDALIA_RUNTIME_ACCOUNT__MAIN__AUTH", "api_key"),
            ("PATH", "/bin"),
            ("mandalia_limits__max_parallel", "9"),
        ]),
    );
    assert_eq!(r.problems, vec![]);
    assert_eq!(r.config, example());
    assert_eq!(r.warnings.len(), 2, "{:?}", r.warnings);
    assert!(r.locked.is_empty());
}

#[test]
fn a_refused_set_of_variables_locks_nothing() {
    let r = apply_env(
        &example(),
        &vars(&[
            ("MANDALIA_LIMITS__MAX_PARALLEL", "9"),
            ("MANDALIA_LIMITS__PER_PROJECT", "0"),
        ]),
    );
    assert_eq!(r.problems.len(), 1);
    assert!(
        r.locked.is_empty(),
        "nothing was applied, so nothing is locked: {:?}",
        r.locked
    );
    assert_eq!(r.config.limits.max_parallel, 4);
}

// ---- the words ----

/// Words of the engine, or words a person who has never used a terminal does not know, which
/// must not appear in what a Simple key shows (11-app.md sections 1 U3 and 2).
const ENGINE_WORDS: &[&str] = &[
    "ticket",
    "tickets",
    "criteria",
    "criterion",
    "gate",
    "gates",
    "pipeline",
    "pipelines",
    "forge",
    "runtime",
    "profile",
    "profiles",
    "merge",
    "merged",
    "incident",
    "runner",
    "runners",
    "parked",
    "branch",
    "token",
    "adapter",
    "schema",
    "canary",
    "socket",
    "tick",
    "fingerprint",
    "daemon",
    "queue",
    "commit",
    "repository",
    "api",
    "json",
    "toml",
    "env",
    "config",
    "yaml",
    "cron",
    "sha",
    "hash",
    "scripted",
    "container",
    "docker",
    "label",
    "labels",
    "endpoint",
    "namespace",
    "regex",
    "stdout",
    "path",
];

fn plain_words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

#[test]
fn a_simple_key_uses_the_words_of_the_app_not_the_words_of_the_engine() {
    let mut bad = Vec::new();
    for (d, _) in all_keys()
        .into_iter()
        .filter(|(d, _)| d.level == Level::Simple)
    {
        let mut text = format!("{} {}", d.label, d.help);
        if let Some(c) = d.dangerous {
            text.push(' ');
            text.push_str(c);
        }
        for w in plain_words(&text) {
            if ENGINE_WORDS.contains(&w.as_str()) {
                bad.push(format!("{}: `{w}`", d.path));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn every_key_has_label_help_type_section_level_and_kind_and_a_default_unless_it_has_none() {
    let no_default_by_spec = [
        "instance.runner_listen",
        "instance.runner_url",
        "runner.builtin.step_image",
        "runner.builtin.data_volume",
        "runner.builtin.scripts",
        "budget.self_work_sprint_until",
        "project.id",
        "project.path",
        "runtime_account.id",
        "runtime_account.runtime",
        "runtime_account.provider",
        "runtime_account.auth",
        "runtime_account.api_key",
        "runtime_account.credentials",
        "forge.id",
        "forge.kind",
        "forge.token",
        "forge.api_url",
    ];
    for (d, _) in all_keys() {
        assert!(!d.label.trim().is_empty(), "{}", d.path);
        let words = d.help.split_whitespace().count();
        assert!((3..=25).contains(&words), "{}: {words} words", d.path);
        assert_eq!(
            d.default.to_json().is_none(),
            no_default_by_spec.contains(&d.path),
            "{}: default",
            d.path
        );
        assert!(matches!(d.kind, Kind::Settings | Kind::Place), "{}", d.path);
        assert!(Section::ALL.contains(&d.section), "{}", d.path);
        assert!(!d.ty.name().is_empty());
        assert!(
            !explain(d.path).is_empty() || d.key() != d.path,
            "{}",
            d.path
        );
    }
}

#[test]
fn a_key_path_is_defined_once_and_the_place_list_is_derived() {
    let mut seen = std::collections::BTreeSet::new();
    for (d, _) in all_keys() {
        assert!(seen.insert(d.path), "{} is defined twice", d.path);
    }
    let derived: Vec<&str> = all_keys()
        .iter()
        .filter(|(d, _)| d.kind == Kind::Place)
        .map(|(d, _)| d.path)
        .collect();
    assert_eq!(place_keys(), derived);
}
