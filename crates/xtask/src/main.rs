//! Repository checks that a tool can decide (spec 09). Run by `./check`.
//!
//!   xtask all [--today D] [--release]   every structural check, the stack table included
//!   xtask stack [--today D] [--release] [--write]   the stack table; --write rewrites docs/stack.md
//!   xtask programs         refuse a program without a checked copy (part of all --release)
//!   xtask stack --accepted --today D     the advisory ids still accepted on that day
//!   xtask budget --update  rewrite budget.toml from the tree as it is
//!   xtask timing FILE      the time budget of the fast check
//!   xtask trace            write docs/trace.md and fail on a rule with no check
//!   xtask exports          unused exports and unreached modules
//!   xtask agent-text [--write]  the inventory of agent-facing text and its budgets
//!   xtask leaks            refuse a tracked file that holds something private (part of all)
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod agent_text;
mod budget;
mod exports;
mod leaks;
mod look;
mod programs;
mod rules;
mod source;
mod stack;
#[cfg(all(test, unix))]
mod stages;
mod trace;

use serde_json::Value;
use source::{production_code, test_files};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

type Check = Result<(), Vec<String>>;
type CheckFn = fn(&Path) -> Check;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(".");
    let result: Check = match args.first().map(String::as_str) {
        Some("all") => all(&root, &args),
        Some("deps") => deps(&root),
        Some("names") => names(&root),
        Some("rules") => rules::run(&root),
        Some("unused") => unused(&root),
        Some("licences") => licences(&root),
        Some("budget") => budget::run(&root, args.iter().any(|a| a == "--update")),
        Some("timing") => timing(&root, args.get(1).map(String::as_str).unwrap_or("")),
        Some("trace") => trace::run(&root),
        Some("exports") => exports::run(&root),
        Some("agent-text") => agent_text::run(&root, args.iter().any(|a| a == "--write")),
        Some("stack") => stack_command(&root, &args),
        Some("programs") => programs::run(&root),
        Some("leaks") => leaks::run(&root),
        Some(_) | None => Err(vec![
            "usage: xtask all|deps|names|rules|unused|exports|agent-text|licences|budget|timing|trace|stack|programs|leaks"
                .into(),
        ]),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(problems) => {
            for problem in &problems {
                eprintln!("xtask: {problem}");
            }
            ExitCode::FAILURE
        }
    }
}

fn all(root: &Path, args: &[String]) -> Check {
    let mut problems = Vec::new();
    let checks: [(&str, CheckFn); 10] = [
        ("deps", deps),
        ("names", names),
        ("rules", rules::run),
        ("unused", unused),
        ("exports", exports::run),
        ("agent-text", |root| agent_text::run(root, false)),
        ("licences", licences),
        ("budget", |root| budget::run(root, false)),
        ("trace", trace::run),
        ("leaks", leaks::run),
    ];
    for (name, check) in checks {
        if let Err(found) = check(root) {
            problems.extend(found.into_iter().map(|p| format!("[{name}] {p}")));
        }
    }
    if let Err(found) = stack_command(root, args) {
        problems.extend(found.into_iter().map(|p| format!("[stack] {p}")));
    }
    if args.iter().any(|a| a == "--release")
        && let Err(found) = programs::run(root)
    {
        problems.extend(found.into_iter().map(|p| format!("[programs] {p}")));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// `stack`, and the stack part of `all`: the flags are `--today D`, `--release`, `--write`.
fn stack_command(root: &Path, args: &[String]) -> Check {
    let options = stack::Options::from_args(args)?;
    if args.iter().any(|a| a == "--accepted") {
        let today = options
            .today
            .ok_or_else(|| vec!["--accepted needs --today".to_string()])?;
        for id in stack::accepted(root, today)? {
            println!("{id}");
        }
        return Ok(());
    }
    stack::run(root, &options, args.iter().any(|a| a == "--write"))
}

/// Every `.rs` file under a folder, in a fixed order. None at all is a failure.
pub(crate) fn rust_files(dir: &Path) -> Result<Vec<PathBuf>, Vec<String>> {
    let mut found = look::files_below(dir, &|_| true)?;
    found.retain(|file| look::ends_in(file, "rs"));
    look::not_empty(found, dir, "Rust file")
}

fn metadata(root: &Path) -> Result<Value, Vec<String>> {
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--offline"])
        .current_dir(root)
        .output()
        .map_err(|e| vec![format!("cargo metadata: {e}")])?;
    if !output.status.success() {
        return Err(vec![format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )]);
    }
    let meta: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| vec![format!("cargo metadata output: {e}")])?;
    for list in ["packages", "workspace_members"] {
        if meta[list].as_array().is_none_or(Vec::is_empty) {
            return Err(vec![format!(
                "cargo metadata has no {list}, so nothing was checked"
            )]);
        }
    }
    Ok(meta)
}

fn table(root: &Path, file: &str) -> Result<toml::Table, Vec<String>> {
    let text = look::text(&root.join(file))?;
    text.parse::<toml::Table>()
        .map_err(|e| vec![format!("{file}: {e}")])
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The dependency-direction test (spec 03 section 2): each crate may depend only
/// on the internal crates `rules/layers.toml` allows it, and the pure domain
/// crate only on the outside crates listed there.
fn deps(root: &Path) -> Check {
    let layers = table(root, "rules/layers.toml")?;
    let meta = metadata(root)?;
    let members: Vec<&str> = meta["workspace_members"]
        .as_array()
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut internal: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut names = Vec::new();
    for package in meta["packages"].as_array().into_iter().flatten() {
        if !members.contains(&package["id"].as_str().unwrap_or("")) {
            continue;
        }
        let name = package["name"].as_str().unwrap_or("").to_string();
        let wanted: Vec<String> = package["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d["kind"].is_null())
            .filter_map(|d| d["name"].as_str().map(str::to_string))
            .collect();
        internal.insert(name.clone(), wanted);
        names.push(name);
    }
    let mut problems = Vec::new();
    for (name, wanted) in &internal {
        let Some(allowed) = layers.get(name) else {
            problems.push(format!("crate `{name}` has no line in rules/layers.toml"));
            continue;
        };
        let allowed = strings(Some(allowed));
        for dep in wanted.iter().filter(|d| names.contains(d)) {
            if !allowed.contains(dep) {
                problems.push(format!("crate `{name}` may not depend on `{dep}`"));
            }
        }
        let outside = strings(layers.get("outside").and_then(|t| t.get(name)));
        if layers.get("outside").and_then(|t| t.get(name)).is_some() {
            for dep in wanted.iter().filter(|d| !names.contains(d)) {
                if !outside.contains(dep) {
                    problems.push(format!(
                        "crate `{name}` may not use the outside crate `{dep}`"
                    ));
                }
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// The no-names test (L11, B1): no organisation or deployer name anywhere in
/// kernel source, no vendor name outside the adapters and the data tables, and
/// the product's own name written once, in the constants module.
fn names(root: &Path) -> Check {
    let rules = table(root, "rules/names.toml")?;
    let forbidden = strings(rules.get("forbidden"));
    let vendors = strings(rules.get("vendors"));
    let vendor_free = strings(rules.get("vendor_free"));
    let product = strings(rules.get("product"));
    let product_home = strings(rules.get("product_home"));
    let product_once = strings(rules.get("product_once"));
    for (list, words) in [
        ("forbidden", &forbidden),
        ("vendors", &vendors),
        ("vendor_free", &vendor_free),
        ("product", &product),
        ("product_once", &product_once),
    ] {
        if words.is_empty() {
            return Err(vec![format!(
                "rules/names.toml: `{list}` is empty, so nothing was checked"
            )]);
        }
    }
    let mut problems = Vec::new();
    let tests = test_files(root)?;
    let mut looked = Vec::new();
    for file in rust_files(&root.join("crates"))? {
        if tests.contains(&file) {
            continue;
        }
        let shown = file
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_string();
        if shown.starts_with("crates/xtask") {
            continue;
        }
        looked.push(file.clone());
        let text = look::text(&file)?;
        let lower = production_code(&text).to_lowercase();
        for word in &forbidden {
            if lower.contains(&word.to_lowercase()) {
                problems.push(format!("{shown}: names `{word}`"));
            }
        }
        if vendor_free
            .iter()
            .any(|dir| shown.starts_with(dir.as_str()))
        {
            for word in &vendors {
                if lower.contains(&word.to_lowercase()) {
                    problems.push(format!("{shown}: names the vendor `{word}`; vendor facts belong to an adapter or a data table"));
                }
            }
        }
        let once = product_once
            .iter()
            .any(|dir| shown.starts_with(dir.as_str()));
        if once && !product_home.contains(&shown) {
            for word in &product {
                if lower.contains(&word.to_lowercase()) {
                    problems.push(format!(
                        "{shown}: writes the product name; use the constants module"
                    ));
                }
            }
        }
    }
    // Each listed folder by itself: one with nothing in it would be hidden by the others.
    for dir in vendor_free.iter().chain(&product_once) {
        if !looked.iter().any(|file| file.starts_with(root.join(dir))) {
            problems.push(format!(
                "rules/names.toml: `{dir}` holds no file, so nothing was checked there"
            ));
        }
    }
    look::not_empty(looked, &root.join("crates"), "Rust file of the product")?;
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Unused dependencies (spec 09 section 2.3): a crate named in a manifest must
/// be named in that crate's source.
fn unused(root: &Path) -> Check {
    let meta = metadata(root)?;
    let members: Vec<&str> = meta["workspace_members"]
        .as_array()
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut problems = Vec::new();
    for package in meta["packages"].as_array().into_iter().flatten() {
        if !members.contains(&package["id"].as_str().unwrap_or("")) {
            continue;
        }
        let manifest = PathBuf::from(package["manifest_path"].as_str().unwrap_or(""));
        let Some(dir) = manifest.parent() else {
            return Err(vec![format!(
                "cargo metadata: no folder for the manifest `{}`",
                manifest.display()
            )]);
        };
        let mut source = String::new();
        for file in rust_files(dir)? {
            source.push_str(&look::text(&file)?);
        }
        for dep in package["dependencies"].as_array().into_iter().flatten() {
            let name = dep["rename"]
                .as_str()
                .or(dep["name"].as_str())
                .unwrap_or("");
            let ident = name.replace('-', "_");
            if !source.contains(&format!("{ident}::")) && !source.contains(&format!("use {ident}"))
            {
                problems.push(format!(
                    "crate `{}` lists `{name}` and never uses it",
                    package["name"].as_str().unwrap_or("")
                ));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// The licence check: every crate in the lock file carries a licence from the
/// allowed list. Advisories need the network and run on a schedule instead.
fn licences(root: &Path) -> Check {
    let allowed = strings(table(root, "rules/licences.toml")?.get("allowed"));
    let meta = metadata(root)?;
    let mut problems = Vec::new();
    let mut looked = 0;
    for package in meta["packages"].as_array().into_iter().flatten() {
        if package["source"].is_null() {
            continue;
        }
        looked += 1;
        let licence = package["license"].as_str().unwrap_or("");
        if !licence_ok(licence, &allowed) {
            problems.push(format!(
                "{} {}: licence `{licence}` is not on the allowed list",
                package["name"].as_str().unwrap_or(""),
                package["version"].as_str().unwrap_or("")
            ));
        }
    }
    if looked == 0 {
        problems.push("cargo metadata lists no outside crate, so no licence was checked".into());
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

/// Whether a licence expression (`(MIT OR Apache-2.0) AND Unicode-3.0`) is
/// satisfied by the allowed list: `AND` needs both sides, `OR` either, and a
/// legacy `/` counts as `OR`. An empty or malformed expression is not satisfied.
fn licence_ok(expression: &str, allowed: &[String]) -> bool {
    let spaced = expression
        .replace('(', " ( ")
        .replace(')', " ) ")
        .replace('/', " OR ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    let verdict = or_expr(&tokens, &mut at, allowed);
    verdict.unwrap_or(false) && at == tokens.len()
}

fn or_expr(tokens: &[&str], at: &mut usize, allowed: &[String]) -> Option<bool> {
    let mut result = and_expr(tokens, at, allowed)?;
    while tokens.get(*at) == Some(&"OR") {
        *at += 1;
        let next = and_expr(tokens, at, allowed)?;
        result = result || next;
    }
    Some(result)
}

fn and_expr(tokens: &[&str], at: &mut usize, allowed: &[String]) -> Option<bool> {
    let mut result = term(tokens, at, allowed)?;
    while tokens.get(*at) == Some(&"AND") {
        *at += 1;
        let next = term(tokens, at, allowed)?;
        result = result && next;
    }
    Some(result)
}

fn term(tokens: &[&str], at: &mut usize, allowed: &[String]) -> Option<bool> {
    let first = *tokens.get(*at)?;
    *at += 1;
    if first == "(" {
        let inner = or_expr(tokens, at, allowed)?;
        if tokens.get(*at) != Some(&")") {
            return None;
        }
        *at += 1;
        return Some(inner);
    }
    if matches!(first, ")" | "AND" | "OR" | "WITH") {
        return None;
    }
    let mut name = first.to_string();
    if tokens.get(*at) == Some(&"WITH") {
        let exception = *tokens.get(*at + 1)?;
        name = format!("{name} WITH {exception}");
        *at += 2;
    }
    Some(
        allowed
            .iter()
            .any(|a| a == &name || a == name.trim_end_matches('+')),
    )
}

/// The time budget of `./check --fast` (spec 09 section 2.15): the median of the
/// last five runs must stay under the number in budget.toml.
fn timing(root: &Path, file: &str) -> Check {
    let budget = table(root, "budget.toml")?
        .get("fast_check_seconds")
        .and_then(toml::Value::as_integer)
        .unwrap_or(90);
    let text = look::text(Path::new(file))?;
    let mut recent: Vec<i64> = text
        .lines()
        .rev()
        .take(5)
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    if recent.is_empty() {
        return Err(vec![format!("{file}: holds no timing of the fast check")]);
    }
    recent.sort_unstable();
    let median = recent[recent.len() / 2];
    println!(
        "fast check: median of the last {} runs is {median} s (budget {budget} s)",
        recent.len()
    );
    if median > budget {
        return Err(vec![format!(
            "the fast check takes {median} s; its budget is {budget} s"
        )]);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_check_with_nothing_to_look_at_fails() {
        let root = std::env::temp_dir().join(format!("xtask-nothing-{}", std::process::id()));
        for folder in ["crates/providers/data", "crates/core/src", "empty", "rules"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let lists =
            "forbidden = []\nvendors = []\nvendor_free = []\nproduct = []\nproduct_once = []\n";
        fs::write(root.join("rules/names.toml"), lists).unwrap();
        fs::write(root.join("crates/core/src/lib.rs"), "").unwrap();
        fs::write(root.join("budget.toml"), "fast_check_seconds = 90\n").unwrap();
        fs::write(root.join("times"), "not a number\n").unwrap();
        let times = root.join("times").display().to_string();
        let found = [
            names(&root),
            programs::run(&root),
            budget::run(&root, false),
            rules::run(&root),
            timing(&root, &times),
            timing(&root, ""),
        ];
        let rust = rust_files(&root.join("empty"));
        fs::remove_dir_all(&root).unwrap();
        for (at, found) in found.iter().enumerate() {
            assert!(found.is_err(), "check {at} passed");
        }
        assert!(rust.is_err());
    }

    #[test]
    fn the_rules_and_the_names_check_see_the_code_the_budget_sees() {
        let root = std::env::temp_dir().join(format!("xtask-seen-{}", std::process::id()));
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "rules/names.toml",
            "forbidden = [\"acme\"]\nvendors = [\"v\"]\nvendor_free = [\"crates/a\"]\n\
             product = [\"p\"]\nproduct_once = [\"crates/a\"]\n",
        );
        write(
            "rules/structure/r.toml",
            "id = \"r\"\npaths = [\"crates/a/src\"]\nforbid = [\"acme\"]\n",
        );
        write("rules/structure/fixtures/r.bad.txt", "acme();\n");
        write("rules/structure/fixtures/r.good.txt", "ok();\n");
        write("crates/a/src/lib.rs", "#[cfg(test)]\nmod helpers;\n");
        write("crates/a/src/helpers.rs", "fn acme() {}\n");
        let clean = (names(&root), rules::run(&root));
        write(
            "crates/a/src/lib.rs",
            "#[cfg(test)]\nmod helpers;\n#[cfg(test)]\nfn t() {}\nfn acme() {}\n",
        );
        let dirty = (names(&root), rules::run(&root));
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(clean, (Ok(()), Ok(())));
        assert_eq!(dirty.0.unwrap_err().len(), 1);
        let hits = dirty.1.unwrap_err();
        assert!(
            hits.len() == 1 && hits[0].ends_with("lib.rs line 5: `acme`"),
            "{hits:?}"
        );
    }

    #[test]
    fn one_listed_folder_without_a_file_fails_the_names_check() {
        let root = std::env::temp_dir().join(format!("xtask-hollow-{}", std::process::id()));
        for folder in ["crates/a/src", "crates/b", "crates/cc", "rules"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(root.join("crates/a/src/lib.rs"), "").unwrap();
        fs::write(root.join("crates/cc/x.rs"), "").unwrap();
        let lists = "forbidden = [\"f\"]\nvendors = [\"v\"]\nvendor_free = [\"crates/a\", \"crates/b\"]\n\
                     product = [\"p\"]\nproduct_once = [\"crates/a\", \"crates/c\"]\n";
        fs::write(root.join("rules/names.toml"), lists).unwrap();
        let found = names(&root);
        fs::remove_dir_all(&root).unwrap();
        let said = found.unwrap_err();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].contains("`crates/b`") && said[1].contains("`crates/c`"));
    }

    #[test]
    fn a_tree_with_nothing_to_look_at_fails_every_walk() {
        let root = std::env::temp_dir().join(format!("xtask-empty-{}", std::process::id()));
        fs::create_dir_all(root.join("crates")).unwrap();
        fs::create_dir_all(root.join("rules/structure")).unwrap();
        let said = |check: Check| check.unwrap_err().join("\n");
        let found = [
            said(rust_files(&root).map(drop)),
            said(rules::run(&root)),
            said(budget::run(&root, false)),
            said(programs::run(&root)),
            said(trace::run(&root)),
            said(exports::run(&root)),
            said(agent_text::run(&root, false)),
            said(timing(&root, "no-such-file")),
        ];
        fs::remove_dir_all(&root).unwrap();
        for one in &found {
            assert!(!one.is_empty(), "{found:?}");
        }
    }

    fn allowed() -> Vec<String> {
        [
            "MIT",
            "Apache-2.0",
            "Unicode-3.0",
            "Apache-2.0 WITH LLVM-exception",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    #[test]
    fn simple_and_either_side_expressions() {
        assert!(licence_ok("MIT", &allowed()));
        assert!(licence_ok("MIT OR GPL-3.0", &allowed()));
        assert!(licence_ok("GPL-3.0/MIT", &allowed()));
        assert!(!licence_ok("GPL-3.0 OR LGPL-2.1", &allowed()));
    }

    #[test]
    fn and_needs_both_sides() {
        assert!(licence_ok(
            "(MIT OR Apache-2.0) AND Unicode-3.0",
            &allowed()
        ));
        assert!(!licence_ok("(MIT OR Apache-2.0) AND GPL-3.0", &allowed()));
        assert!(!licence_ok("MIT AND GPL-3.0", &allowed()));
        assert!(licence_ok("GPL-3.0 OR (MIT AND Unicode-3.0)", &allowed()));
    }

    #[test]
    fn exceptions_and_missing_licences() {
        assert!(licence_ok("Apache-2.0 WITH LLVM-exception", &allowed()));
        assert!(!licence_ok("Apache-2.0 WITH Other-exception", &allowed()));
        assert!(!licence_ok("", &allowed()));
        assert!(!licence_ok("(MIT", &allowed()));
        assert!(!licence_ok("MIT AND", &allowed()));
    }
}
