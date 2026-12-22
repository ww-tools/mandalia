//! Repository checks that a tool can decide (spec 09). Run by `./check`.
//!
//!   xtask all [--today D] [--release]   every structural check, the stack table included
//!   xtask stack [--today D] [--release] [--write]   the stack table; --write rewrites docs/stack.md
//!   xtask stack --accepted --today D     the advisory ids still accepted on that day
//!   xtask budget --update  rewrite budget.toml from the tree as it is
//!   xtask timing FILE      the time budget of the fast check
//!   xtask trace            write docs/trace.md and fail on a rule with no check
//!   xtask exports          unused exports and unreached modules
//!   xtask agent-text [--write]  the inventory of agent-facing text and its budgets
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod agent_text;
mod budget;
mod exports;
mod rules;
mod stack;
mod trace;

use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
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
        Some("timing") => timing(args.get(1).map(String::as_str).unwrap_or("")),
        Some("trace") => trace::run(&root),
        Some("exports") => exports::run(&root),
        Some("agent-text") => agent_text::run(&root, args.iter().any(|a| a == "--write")),
        Some("stack") => stack_command(&root, &args),
        Some(_) | None => Err(vec![
            "usage: xtask all|deps|names|rules|unused|exports|agent-text|licences|budget|timing|trace|stack"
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
    let checks: [(&str, CheckFn); 9] = [
        ("deps", deps),
        ("names", names),
        ("rules", rules::run),
        ("unused", unused),
        ("exports", exports::run),
        ("agent-text", |root| agent_text::run(root, false)),
        ("licences", licences),
        ("budget", |root| budget::run(root, false)),
        ("trace", trace::run),
    ];
    for (name, check) in checks {
        if let Err(found) = check(root) {
            problems.extend(found.into_iter().map(|p| format!("[{name}] {p}")));
        }
    }
    if let Err(found) = stack_command(root, args) {
        problems.extend(found.into_iter().map(|p| format!("[stack] {p}")));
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

pub(crate) fn read(path: &Path) -> Result<String, Vec<String>> {
    fs::read_to_string(path).map_err(|e| vec![format!("{}: {e}", path.display())])
}

/// Every `.rs` file under a folder, in a fixed order.
pub(crate) fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// The source with its test-only items and its comments removed. Unit tests sit at
/// the end of a file in `mod tests`, by the convention of this repository, and reading
/// stops there; any other item under `#[cfg(test)]` is left out and what follows it counts.
pub(crate) fn production_code(text: &str) -> String {
    let mut out = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[cfg(test)]") || trimmed.starts_with("#[cfg(all(test") {
            if skip_item(&mut lines) {
                break;
            }
            continue;
        }
        if trimmed.starts_with("//") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Passes over the item after a test attribute; true when it is the module of tests.
fn skip_item(lines: &mut std::str::Lines<'_>) -> bool {
    let mut depth: i64 = 0;
    for line in lines {
        let code = without_literals(line.trim());
        if depth == 0 && (code.starts_with("#[") || code.starts_with("//") || code.is_empty()) {
            continue;
        }
        if depth == 0 && code.starts_with("mod tests {") {
            return true;
        }
        let opened = |c: char| matches!(c, '{' | '(' | '[');
        let closed = |c: char| matches!(c, '}' | ')' | ']');
        depth += code.matches(opened).count() as i64 - code.matches(closed).count() as i64;
        // A `where` clause or a signature over several lines has not opened its body yet.
        if depth <= 0 && (code.ends_with(';') || code.ends_with('}') || code.ends_with(',')) {
            return false;
        }
    }
    false
}

/// A line without what stands in quotes, so that a brace in a text is not counted.
fn without_literals(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                chars.next();
            }
            '"' => quoted = !quoted,
            '\'' if !quoted && matches!(chars.clone().nth(1), Some('\'')) => {
                chars.next();
                chars.next();
            }
            '/' if !quoted && chars.clone().next() == Some('/') => break,
            _ if !quoted => out.push(c),
            _ => {}
        }
    }
    out.trim_end().to_string()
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
    serde_json::from_slice(&output.stdout).map_err(|e| vec![format!("cargo metadata output: {e}")])
}

fn table(root: &Path, file: &str) -> Result<toml::Table, Vec<String>> {
    let text = read(&root.join(file))?;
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
    let mut problems = Vec::new();
    for file in rust_files(&root.join("crates")) {
        let shown = file
            .to_string_lossy()
            .replace('\\', "/")
            .trim_start_matches("./")
            .to_string();
        if shown.starts_with("crates/xtask") {
            continue;
        }
        let text = read(&file)?;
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
            continue;
        };
        let mut source = String::new();
        for file in rust_files(dir) {
            source.push_str(&read(&file)?);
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
    for package in meta["packages"].as_array().into_iter().flatten() {
        if package["source"].is_null() {
            continue;
        }
        let licence = package["license"].as_str().unwrap_or("");
        if !licence_ok(licence, &allowed) {
            problems.push(format!(
                "{} {}: licence `{licence}` is not on the allowed list",
                package["name"].as_str().unwrap_or(""),
                package["version"].as_str().unwrap_or("")
            ));
        }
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
fn timing(file: &str) -> Check {
    let budget = table(Path::new("."), "budget.toml")?
        .get("fast_check_seconds")
        .and_then(toml::Value::as_integer)
        .unwrap_or(90);
    let text = fs::read_to_string(file).unwrap_or_default();
    let mut recent: Vec<i64> = text
        .lines()
        .rev()
        .take(5)
        .filter_map(|l| l.trim().parse().ok())
        .collect();
    if recent.is_empty() {
        return Ok(());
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

    #[test]
    fn an_item_only_tests_have_hides_itself_and_nothing_after_it() {
        let text = "use a;\n#[cfg(test)]\nmod conformance;\n#[cfg(test)]\npub(crate) fn seen(\n    a: u8,\n) -> u8 {\n    let t = \"}\";\n    a\n}\nfn kept() {}\n#[cfg(all(test, unix))]\nstruct Gone {\n    id: u8,\n}\nstruct S {\n    #[cfg(test)]\n    only: u8,\n    stays: u8,\n}\n#[cfg(test)]\nmod tests {\n    fn b() {}\n}\nfn never() {}\n";
        assert_eq!(
            production_code(text),
            "use a;\nfn kept() {}\nstruct S {\n    stays: u8,\n}\n"
        );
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
