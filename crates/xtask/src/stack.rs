//! The stack table (ADR 0006 section 5). `stack.toml` lists every direct
//! dependency, image and tool with its support class and review date. This check
//! reads the manifests, lock files, build scripts and Dockerfile as text (no
//! network, no clock) and fails when they and the table disagree.
//!
//!   xtask stack [--today YYYY-MM-DD] [--release] [--write]
//!   xtask stack --accepted --today YYYY-MM-DD    ids of advisories still accepted

use crate::{Check, look};
use semver::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

/// A warning is printed this many days before a date.
const SOON_DAYS: i64 = 60;
const KINDS: [&str; 6] = ["crate", "npm", "image", "toolchain", "engine", "system"];
const CLASSES: [&str; 4] = ["lts", "stable", "pinned", "rolling"];

#[derive(Default)]
pub(crate) struct Options {
    /// Days since 1970-01-01 of the day the check is run for. The code reads no clock.
    pub today: Option<i64>,
    pub release: bool,
    /// Output of `rustc --version`, when the check runs where the toolchain is pinned.
    pub rustc: Option<String>,
}

impl Options {
    pub(crate) fn from_args(args: &[String]) -> Result<Options, Vec<String>> {
        let mut options = Options {
            release: args.iter().any(|a| a == "--release"),
            ..Options::default()
        };
        if let Some(at) = args.iter().position(|a| a == "--today") {
            let value = args.get(at + 1).map(String::as_str).unwrap_or("");
            match parse_date(value) {
                Some(days) => options.today = Some(days),
                None => return Err(vec![format!("--today needs YYYY-MM-DD, got `{value}`")]),
            }
        }
        if Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists() {
            let output = std::process::Command::new("rustc")
                .arg("--version")
                .output()
                .map_err(|e| vec![format!("rustc --version: {e}")])?;
            if !output.status.success() {
                return Err(vec![format!("rustc --version: {}", output.status)]);
            }
            options.rustc = Some(String::from_utf8_lossy(&output.stdout).trim().to_string());
        }
        Ok(options)
    }
}

// ---------------------------------------------------------------- dates

/// `YYYY-MM-DD` as days since 1970-01-01, or `None` for anything else.
pub(crate) fn parse_date(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| {
        bytes
            .get(range)
            .is_some_and(|part| part.iter().all(u8::is_ascii_digit))
    };
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !digits(0..4)
        || !digits(5..7)
        || !digits(8..10)
    {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month: i64 = text.get(5..7)?.parse().ok()?;
    let day: i64 = text.get(8..10)?.parse().ok()?;
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let length = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if day < 1 || day > length {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let shifted = (month + 9) % 12;
    let doy = (153 * shifted + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DateState {
    /// More than 60 days away.
    Far,
    /// This many days left; 0 is the day itself, which has not passed yet.
    Soon(i64),
    /// Passed this many days ago.
    Passed(i64),
}

pub(crate) fn date_state(date: i64, today: i64) -> DateState {
    let left = date - today;
    if left < 0 {
        DateState::Passed(-left)
    } else if left <= SOON_DAYS {
        DateState::Soon(left)
    } else {
        DateState::Far
    }
}

// ---------------------------------------------------------------- the table

struct Entry {
    name: String,
    layer: String,
    kind: String,
    line: String,
    class: String,
    until: String,
    review_by: String,
    only_in: Vec<String>,
    why: String,
    source: String,
}

struct Accepted {
    id: String,
    reason: String,
    review_by: String,
}

struct Table {
    entries: Vec<Entry>,
    accepted: Vec<Accepted>,
    /// Keys and tables the check does not know: a misspelt key would otherwise be ignored.
    faults: Vec<String>,
}

const ENTRY_KEYS: [&str; 10] = [
    "name",
    "layer",
    "kind",
    "line",
    "class",
    "until",
    "review_by",
    "only_in",
    "why",
    "source",
];
const ACCEPTED_KEYS: [&str; 3] = ["id", "reason", "review_by"];

/// A text value; a bare TOML date (`until = 2027-01-01`) counts as its own text.
fn text(table: &toml::Table, key: &str) -> String {
    match table.get(key) {
        Some(toml::Value::String(s)) => s.trim().to_string(),
        Some(toml::Value::Datetime(d)) => d.to_string(),
        _ => String::new(),
    }
}

fn unknown_keys(table: &toml::Table, known: &[&str], what: &str, faults: &mut Vec<String>) {
    for key in table.keys().filter(|k| !known.contains(&k.as_str())) {
        faults.push(format!("stack.toml: unknown key `{key}` in {what}"));
    }
}

fn parse_table(source: &str) -> Result<Table, Vec<String>> {
    let parsed: toml::Table = source
        .parse()
        .map_err(|e| vec![format!("stack.toml: {e}")])?;
    let rows = |key: &str| -> Vec<toml::Table> {
        parsed
            .get(key)
            .and_then(toml::Value::as_array)
            .map(|items| items.iter().filter_map(|v| v.as_table().cloned()).collect())
            .unwrap_or_default()
    };
    let entries = rows("entry")
        .iter()
        .map(|t| Entry {
            name: text(t, "name"),
            layer: text(t, "layer"),
            kind: text(t, "kind"),
            line: text(t, "line"),
            class: text(t, "class"),
            until: text(t, "until"),
            review_by: text(t, "review_by"),
            only_in: crate::strings(t.get("only_in")),
            why: text(t, "why"),
            source: text(t, "source"),
        })
        .collect();
    let accepted = rows("accepted")
        .iter()
        .map(|t| Accepted {
            id: text(t, "id"),
            reason: text(t, "reason"),
            review_by: text(t, "review_by"),
        })
        .collect();
    let mut faults = Vec::new();
    for key in parsed
        .keys()
        .filter(|k| !["entry", "accepted"].contains(&k.as_str()))
    {
        faults.push(format!("stack.toml: unknown table `{key}`"));
    }
    for row in rows("entry") {
        unknown_keys(
            &row,
            &ENTRY_KEYS,
            &format!("entry `{}`", text(&row, "name")),
            &mut faults,
        );
    }
    for row in rows("accepted") {
        unknown_keys(
            &row,
            &ACCEPTED_KEYS,
            &format!("accepted advisory `{}`", text(&row, "id")),
            &mut faults,
        );
    }
    Ok(Table {
        entries,
        accepted,
        faults,
    })
}

fn label(entry: &Entry) -> String {
    format!("{} `{}`", entry.kind, entry.name)
}

/// Each entry has what ADR 0006 section 5 asks for, and nothing is listed twice.
fn validate(table: &Table) -> Vec<String> {
    let mut problems = table.faults.clone();
    let mut seen = BTreeSet::new();
    for e in &table.entries {
        let who = label(e);
        validate_line_and_dates(e, &who, &mut problems);
        if e.name.is_empty() {
            problems.push("stack.toml: an entry has no name".to_string());
            continue;
        }
        if !seen.insert((e.kind.clone(), e.name.clone())) {
            problems.push(format!("stack.toml: {who} is listed twice"));
        }
        if !KINDS.contains(&e.kind.as_str()) {
            problems.push(format!("stack.toml: {who} has an unknown kind"));
        }
        if !CLASSES.contains(&e.class.as_str()) {
            problems.push(format!(
                "stack.toml: {who} has no class (lts, stable, pinned or rolling)"
            ));
        }
        for (field, value) in [
            ("layer", &e.layer),
            ("line", &e.line),
            ("source", &e.source),
            ("why", &e.why),
        ] {
            if value.is_empty() {
                problems.push(format!("stack.toml: {who} has no {field}"));
            }
        }
        if !e.source.is_empty() && !e.source.starts_with("https://") {
            problems.push(format!("stack.toml: {who}: source must be an https page"));
        }
        if parse_date(&e.review_by).is_none() {
            problems.push(format!("stack.toml: {who} has no valid review_by date"));
        }
        if !e.until.is_empty() && parse_date(&e.until).is_none() {
            problems.push(format!("stack.toml: {who}: until is not a date"));
        }
        if e.class == "pinned" && e.kind == "crate" && e.only_in.is_empty() {
            problems.push(format!(
                "stack.toml: {who} is pinned and needs only_in (the crates allowed to use it)"
            ));
        }
        if e.kind == "image" && digest_of(&e.line).is_none() {
            problems.push(format!(
                "stack.toml: {who}: the line needs a @sha256 digest"
            ));
        }
    }
    problems.extend(validate_accepted(table));
    problems
}

/// The lower end of a line (`~1.53` is 1, `0.44` is 0), or `None` when it has no number.
fn first_number(line: &str) -> Option<u64> {
    let digits: String = line
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Class against line and dates: a 0.x crate is `pinned`; the end comes after the look.
fn validate_line_and_dates(e: &Entry, who: &str, problems: &mut Vec<String>) {
    if e.kind == "crate" && first_number(&e.line) == Some(0) && e.class != "pinned" {
        problems.push(format!(
            "stack.toml: {who} is a 0.x line and must be pinned, not {}",
            e.class
        ));
    }
    if let (Some(review), Some(until)) = (parse_date(&e.review_by), parse_date(&e.until))
        && review > until
    {
        problems.push(format!(
            "stack.toml: {who}: review_by {} is after until {}; the look must come before the end",
            e.review_by, e.until
        ));
    }
}

/// An advisory id the audit tools take: RUSTSEC-2026-0001, GHSA-xxxx-xxxx-xxxx, or an npm number.
/// The ids reach a command line, so nothing else (no space, no leading dash) is let through.
fn advisory_id_ok(id: &str) -> bool {
    let all = |part: &str, f: fn(&char) -> bool| !part.is_empty() && part.chars().all(|c| f(&c));
    let parts: Vec<&str> = id.split('-').collect();
    match parts.as_slice() {
        ["RUSTSEC", year, number] => {
            year.len() == 4
                && all(year, char::is_ascii_digit)
                && number.len() >= 4
                && all(number, char::is_ascii_digit)
        }
        ["GHSA", a, b, c] => [a, b, c]
            .iter()
            .all(|p| p.len() == 4 && all(p, |ch| ch.is_ascii_digit() || ch.is_ascii_lowercase())),
        [number] => all(number, char::is_ascii_digit),
        _ => false,
    }
}

fn validate_accepted(table: &Table) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for a in &table.accepted {
        if a.id.is_empty() || a.reason.is_empty() || parse_date(&a.review_by).is_none() {
            problems.push(format!(
                "stack.toml: accepted advisory `{}` needs id, reason and a review_by date",
                a.id
            ));
        } else if !advisory_id_ok(&a.id) {
            problems.push(format!(
                "stack.toml: accepted advisory `{}` is not an advisory id (RUSTSEC-YYYY-NNNN, GHSA-xxxx-xxxx-xxxx or an npm number)",
                a.id
            ));
        }
        if !seen.insert(a.id.clone()) {
            problems.push(format!("stack.toml: advisory `{}` is accepted twice", a.id));
        }
    }
    problems
}

/// Warnings 60 days before a date; a passed date is a warning, and a problem in release mode.
fn dates(table: &Table, options: &Options, report: &mut Report) {
    let Some(today) = options.today else {
        if options.release {
            // A release gate that cannot see the day would pass every date.
            report.problems.push(
                "--release needs --today YYYY-MM-DD: dates cannot be checked without it"
                    .to_string(),
            );
            return;
        }
        report
            .warnings
            .push("no --today given: until and review_by dates were not checked".to_string());
        return;
    };
    let mut items: Vec<(String, &str, &str)> = Vec::new();
    for e in &table.entries {
        items.push((label(e), "until", &e.until));
        items.push((label(e), "review_by", &e.review_by));
    }
    for a in &table.accepted {
        items.push((
            format!("accepted advisory `{}`", a.id),
            "review_by",
            &a.review_by,
        ));
    }
    for (who, field, value) in items {
        let Some(date) = parse_date(value) else {
            continue;
        };
        match date_state(date, today) {
            DateState::Far => {}
            DateState::Soon(days) => report
                .warnings
                .push(format!("{who}: {field} {value} is in {days} days")),
            DateState::Passed(days) => {
                let message = format!("{who}: {field} {value} passed {days} days ago");
                if options.release {
                    report.problems.push(message);
                } else {
                    report.warnings.push(message);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- the tree

/// The files the check reads, by path from the repository root with `/` separators.
pub(crate) struct Tree {
    files: BTreeMap<String, String>,
}

impl Tree {
    /// Reads what there is. What must be there is judged by the check itself.
    pub(crate) fn load(root: &Path) -> Result<Tree, Vec<String>> {
        let mut files = BTreeMap::new();
        let mut add = |relative: String| -> Result<(), Vec<String>> {
            if let Some(body) = look::text_if_there(&root.join(&relative))? {
                files.insert(relative, body);
            }
            Ok(())
        };
        for fixed in [
            "stack.toml",
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            "web/package.json",
            "web/package-lock.json",
            "docs/stack.md",
            "check",
            "check.ps1",
            "build.ps1",
            ".cargo/config.toml",
            ".cargo/config",
        ] {
            add(fixed.to_string())?;
        }
        for top in MEMBER_FOLDERS {
            let members = look::folder_if_there(&root.join(top))?;
            for member in members.into_iter().filter(|m| m.is_dir) {
                let dir = member.name;
                add(format!("{top}/{dir}/Cargo.toml"))?;
                add(format!("{top}/{dir}/Cargo.lock"))?;
                for source in rust_sources(&member.path.join("src"))? {
                    add(format!("{top}/{dir}/src/{source}"))?;
                }
            }
        }
        for script in look::folder_if_there(&root.join("build"))? {
            let name = script.name;
            let shell = name.ends_with(".sh") || name.ends_with(".ps1");
            if shell || name.starts_with("Dockerfile") {
                add(format!("build/{name}"))?;
            }
        }
        Ok(Tree { files })
    }

    /// The real tree has a workspace manifest, every member it names and Rust sources among
    /// the crates; a folder without them is the wrong or a partial one.
    fn whole(&self, root: &Path) -> Result<(), Vec<String>> {
        let Some(manifest) = self.get("Cargo.toml") else {
            return Err(vec![format!("{}: Cargo.toml is missing", root.display())]);
        };
        let manifest: toml::Table = manifest
            .parse()
            .map_err(|e| vec![format!("Cargo.toml: {e}")])?;
        let members = manifest.get("workspace").and_then(|w| w.get("members"));
        let gone: Vec<String> = crate::strings(members)
            .into_iter()
            .filter(|m| member_name(m).is_some_and(|n| !n.contains('*')))
            .map(|m| format!("{m}/Cargo.toml"))
            .filter(|path| self.get(path).is_none())
            .map(|path| format!("{}: {path} is missing", root.display()))
            .collect();
        if !gone.is_empty() {
            return Err(gone);
        }
        let crates = root.join("crates");
        let sources = self
            .files
            .keys()
            .filter(|f| f.starts_with("crates/") && f.ends_with(".rs"))
            .collect();
        look::not_empty::<&String>(sources, &crates, "Rust file")?;
        Ok(())
    }

    pub(crate) fn get(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    pub(crate) fn set(&mut self, path: &str, body: &str) {
        self.files.insert(path.to_string(), body.to_string());
    }
}

/// Every `.rs` file under a folder, as a path below it with `/` separators. A member without
/// the folder (the golden files under `tests`) has none.
fn rust_sources(dir: &Path) -> Result<Vec<String>, Vec<String>> {
    let mut found = Vec::new();
    for entry in look::folder_if_there(dir)? {
        let name = entry.name;
        if entry.is_dir {
            let inner = rust_sources(&entry.path)?;
            found.extend(inner.into_iter().map(|inner| format!("{name}/{inner}")));
        } else if name.ends_with(".rs") {
            found.push(name);
        }
    }
    Ok(found)
}

// ---------------------------------------------------------------- Rust crates

struct Dep {
    name: String,
    line: String,
    /// Where it comes from when that is not crates.io: git, another registry.
    odd_source: Option<&'static str>,
    /// A path dependency, as a path from the repository root.
    path: Option<String>,
}

struct Manifest {
    dir: String,
    name: String,
    deps: Vec<Dep>,
}

/// `base` and `relative` joined, with `.` and `..` resolved; `None` when it leaves the root.
fn normalise(base: &str, relative: &str) -> Option<String> {
    if relative.starts_with('/') || relative.starts_with('\\') || relative.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    for part in relative.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// A dependency written as a table. `base` is the folder its `path` is relative to.
fn plain_dep(key: &str, spec: &toml::Table, base: &str) -> Dep {
    let name = spec
        .get("package")
        .and_then(toml::Value::as_str)
        .unwrap_or(key);
    let odd_source = if spec.contains_key("git") {
        Some("comes from a git repository, not from crates.io")
    } else if spec.contains_key("registry") || spec.contains_key("registry-index") {
        Some("comes from another registry, not from crates.io")
    } else {
        None
    };
    let path = spec
        .get("path")
        .and_then(toml::Value::as_str)
        .map(|p| normalise(base, p).unwrap_or_else(|| format!("(outside) {p}")));
    Dep {
        name: name.to_string(),
        line: text(spec, "version"),
        odd_source,
        path,
    }
}

fn dep_of(key: &str, value: &toml::Value, workspace: &toml::Table, base: &str) -> Option<Dep> {
    let simple = |line: &str| Dep {
        name: key.to_string(),
        line: line.to_string(),
        odd_source: None,
        path: None,
    };
    match value {
        toml::Value::String(line) => Some(simple(line)),
        toml::Value::Table(spec)
            if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true) =>
        {
            match workspace.get(key)? {
                toml::Value::String(line) => Some(simple(line)),
                toml::Value::Table(inner) => Some(plain_dep(key, inner, "")),
                toml::Value::Integer(_)
                | toml::Value::Float(_)
                | toml::Value::Boolean(_)
                | toml::Value::Datetime(_)
                | toml::Value::Array(_) => None,
            }
        }
        toml::Value::Table(spec) => Some(plain_dep(key, spec, base)),
        toml::Value::Integer(_)
        | toml::Value::Float(_)
        | toml::Value::Boolean(_)
        | toml::Value::Datetime(_)
        | toml::Value::Array(_) => None,
    }
}

fn collect_deps(manifest: &toml::Table, workspace: &toml::Table, base: &str, out: &mut Vec<Dep>) {
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = manifest.get(section).and_then(toml::Value::as_table) {
            out.extend(
                table
                    .iter()
                    .filter_map(|(k, v)| dep_of(k, v, workspace, base)),
            );
        }
    }
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for config in targets.values().filter_map(toml::Value::as_table) {
            collect_deps(config, workspace, base, out);
        }
    }
}

/// The folders a workspace member may sit in: the crates of the product, and the test crates.
const MEMBER_FOLDERS: [&str; 2] = ["crates", "tests"];

/// The name of the folder below one of [`MEMBER_FOLDERS`], when `path` is such a folder.
fn member_name(path: &str) -> Option<&str> {
    MEMBER_FOLDERS
        .iter()
        .find_map(|top| path.strip_prefix(top)?.strip_prefix('/'))
        .filter(|rest| !rest.is_empty() && !rest.contains('/') && *rest != "..")
}

fn manifests(tree: &Tree, problems: &mut Vec<String>) -> Vec<Manifest> {
    let root = tree
        .get("Cargo.toml")
        .map(str::parse::<toml::Table>)
        .transpose()
        .unwrap_or_else(|e| {
            problems.push(format!("Cargo.toml: {e}"));
            None
        });
    let workspace: toml::Table = root
        .and_then(|t| {
            t.get("workspace")?
                .as_table()?
                .get("dependencies")?
                .as_table()
                .cloned()
        })
        .unwrap_or_default();
    let mut found = Vec::new();
    for (path, body) in &tree.files {
        let Some(dir) = path
            .strip_suffix("/Cargo.toml")
            .filter(|dir| member_name(dir).is_some())
        else {
            continue;
        };
        let parsed: toml::Table = match body.parse() {
            Ok(t) => t,
            Err(e) => {
                problems.push(format!("{path}: {e}"));
                continue;
            }
        };
        let name = parsed
            .get("package")
            .and_then(toml::Value::as_table)
            .map(|p| text(p, "name"))
            .unwrap_or_default();
        let mut deps = Vec::new();
        collect_deps(&parsed, &workspace, dir, &mut deps);
        found.push(Manifest {
            dir: dir.to_string(),
            name,
            deps,
        });
    }
    found
}

/// Ways to swap a crate for another without a dependency line saying so, and members the
/// check would never read.
fn check_cargo_setup(tree: &Tree, problems: &mut Vec<String>) {
    let swaps = |who: &str, table: &toml::Table, problems: &mut Vec<String>| {
        for key in ["patch", "replace"] {
            if table.contains_key(key) {
                problems.push(format!(
                    "{who} has a [{key}] section, which swaps a crate for another one"
                ));
            }
        }
    };
    if let Some(root) = tree
        .get("Cargo.toml")
        .and_then(|t| t.parse::<toml::Table>().ok())
    {
        swaps("Cargo.toml", &root, problems);
        let members = crate::strings(
            root.get("workspace")
                .and_then(toml::Value::as_table)
                .and_then(|w| w.get("members")),
        );
        for member in members {
            if member_name(&member).is_none() {
                problems.push(format!(
                    "workspace member `{member}` is outside the crates and tests folders, where the stack check does not read its dependencies"
                ));
            }
        }
    }
    for (path, body) in &tree.files {
        if MEMBER_FOLDERS
            .iter()
            .any(|top| path.starts_with(&format!("{top}/")))
            && path.ends_with("/Cargo.toml")
            && let Ok(table) = body.parse::<toml::Table>()
        {
            swaps(path, &table, problems);
        }
        if path.starts_with(".cargo/")
            && (body.contains("replace-with") || body.contains("[source."))
        {
            problems.push(format!(
                "{path} replaces where crates come from; the lock file's sources would no longer mean crates.io"
            ));
        }
    }
}

fn entries_of<'a>(table: &'a Table, kind: &str) -> BTreeMap<&'a str, &'a Entry> {
    table
        .entries
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| (e.name.as_str(), e))
        .collect()
}

/// Missing from the table, a different line, used outside `only_in`, or listed and unused.
fn check_crates(table: &Table, manifests: &[Manifest], problems: &mut Vec<String>) {
    let listed = entries_of(table, "crate");
    let ours: BTreeSet<&str> = manifests.iter().map(|m| m.name.as_str()).collect();
    let dirs: BTreeSet<String> = manifests.iter().map(|m| m.dir.clone()).collect();
    let mut used: BTreeSet<&str> = BTreeSet::new();
    let mut missing: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for entry in listed.values() {
        for crate_name in entry.only_in.iter().filter(|c| !ours.contains(c.as_str())) {
            problems.push(format!(
                "stack.toml: crate `{}`: only_in names `{crate_name}`, which is not a crate of ours",
                entry.name
            ));
        }
    }
    for m in manifests {
        for dep in &m.deps {
            if let Some(why) = dep.odd_source {
                problems.push(format!("{}: dependency `{}` {why}", m.name, dep.name));
            }
            if let Some(path) = &dep.path {
                if !dirs.contains(path) {
                    problems.push(format!(
                        "{}: path dependency `{}` points to `{path}`, which is not one of our crates",
                        m.name, dep.name
                    ));
                }
                continue;
            }
            used.insert(dep.name.as_str());
            let Some(entry) = listed.get(dep.name.as_str()) else {
                missing.entry(dep.name.as_str()).or_default().push(&m.name);
                continue;
            };
            if entry.line != dep.line {
                problems.push(format!(
                    "crate `{}` asks for `{}` in {}; stack.toml says `{}`",
                    dep.name, dep.line, m.name, entry.line
                ));
            }
            if !entry.only_in.is_empty() && !entry.only_in.contains(&m.name) {
                problems.push(format!(
                    "`{}` is used by `{}`, but stack.toml confines it to: {}",
                    dep.name,
                    m.name,
                    entry.only_in.join(", ")
                ));
            }
        }
    }
    for (name, users) in missing {
        problems.push(format!(
            "crate `{name}` (used by {}) is missing from stack.toml",
            users.join(", ")
        ));
    }
    for name in listed.keys().filter(|n| !used.contains(*n)) {
        problems.push(format!(
            "stack.toml lists crate `{name}` and no crate depends on it"
        ));
    }
}

/// A confined crate (one with an `only_in`) stays behind its crate's own types: no `pub use` of it, so no other crate
/// can reach it through this one.
fn check_reexports(tree: &Tree, table: &Table, problems: &mut Vec<String>) {
    let pinned: Vec<(&Entry, String)> = table
        .entries
        .iter()
        .filter(|e| e.kind == "crate" && !e.only_in.is_empty())
        .map(|e| (e, e.name.replace('-', "_")))
        .collect();
    for (path, body) in &tree.files {
        let in_a_crate =
            path.starts_with("crates/") && path.contains("/src/") && path.ends_with(".rs");
        if !in_a_crate {
            continue;
        }
        for (number, line) in body.lines().enumerate() {
            let Some(rest) = line.trim_start().strip_prefix("pub ") else {
                continue;
            };
            let Some(rest) = rest
                .strip_prefix("use ")
                .or_else(|| rest.strip_prefix("extern crate "))
            else {
                continue;
            };
            let first: String = rest
                .trim_start_matches(['{', ':', ' '])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if let Some((entry, _)) = pinned.iter().find(|(_, ident)| *ident == first) {
                problems.push(format!(
                    "{path}:{}: re-exports the confined crate `{}`; keep it behind this crate's own types",
                    number + 1,
                    entry.name
                ));
            }
        }
    }
}

struct LockPackage {
    name: String,
    version: String,
    local: bool,
    source: String,
    deps: Vec<String>,
}

const CRATES_IO: [&str; 2] = [
    "registry+https://github.com/rust-lang/crates.io-index",
    "sparse+https://index.crates.io/",
];

fn lock_packages(body: &str) -> Result<Vec<LockPackage>, String> {
    let parsed: toml::Table = body.parse().map_err(|e| format!("{e}"))?;
    let packages = parsed
        .get("package")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(packages
        .iter()
        .filter_map(|p| p.as_table())
        .map(|p| LockPackage {
            name: text(p, "name"),
            version: text(p, "version"),
            local: !p.contains_key("source"),
            source: text(p, "source"),
            deps: crate::strings(p.get("dependencies")),
        })
        .collect())
}

/// The version of the package a lock `dependencies` item points at, when it names `wanted`.
fn lock_target<'a>(
    item: &str,
    wanted: &str,
    packages: &'a [LockPackage],
) -> Option<Result<&'a LockPackage, String>> {
    let mut parts = item.split_whitespace();
    if parts.next() != Some(wanted) {
        return None;
    }
    let same: Vec<&LockPackage> = packages.iter().filter(|p| p.name == wanted).collect();
    Some(match parts.next() {
        Some(version) => same
            .into_iter()
            .find(|p| p.version == version)
            .ok_or_else(|| {
                format!("the lock file lists {wanted} {version} but holds no such package")
            }),
        None => match same.as_slice() {
            [only] => Ok(*only),
            _ => Err(format!(
                "the lock file has several `{wanted}` and does not say which"
            )),
        },
    })
}

/// The lock file holds, for each direct dependency, a version inside the table's line.
fn check_cargo_lock(
    tree: &Tree,
    table: &Table,
    manifests: &[Manifest],
    problems: &mut Vec<String>,
) {
    let listed = entries_of(table, "crate");
    let mut parsed: BTreeMap<String, Option<Vec<LockPackage>>> = BTreeMap::new();
    for m in manifests {
        let own = format!("{}/Cargo.lock", m.dir);
        let path = if tree.get(&own).is_some() {
            own
        } else {
            "Cargo.lock".to_string()
        };
        let packages = parsed.entry(path.clone()).or_insert_with(|| {
            match tree.get(&path).map(lock_packages) {
                Some(Ok(p)) => Some(p),
                Some(Err(e)) => {
                    problems.push(format!("{path}: {e}"));
                    None
                }
                None => {
                    problems.push(format!("{path} is missing"));
                    None
                }
            }
        });
        let Some(packages) = packages else {
            continue;
        };
        let Some(member) = packages.iter().find(|p| p.local && p.name == m.name) else {
            if !m.deps.is_empty() {
                problems.push(format!("{path}: no entry for the crate `{}`", m.name));
            }
            continue;
        };
        for dep in &m.deps {
            let Some(entry) = listed.get(dep.name.as_str()) else {
                continue;
            };
            let Ok(wanted) = VersionReq::parse(&entry.line) else {
                problems.push(format!(
                    "stack.toml: crate `{}`: `{}` is not a version line",
                    entry.name, entry.line
                ));
                continue;
            };
            let found: Vec<_> = member
                .deps
                .iter()
                .filter_map(|item| lock_target(item, &dep.name, packages))
                .collect();
            if found.is_empty() {
                problems.push(format!(
                    "{path}: `{}` has no `{}` in the lock file",
                    m.name, dep.name
                ));
            }
            for target in found {
                match target {
                    Err(e) => problems.push(format!("{path}: {e}")),
                    Ok(p) => match Version::parse(&p.version) {
                        Ok(v) if wanted.matches(&v) => {}
                        _ => problems.push(format!(
                            "{path}: `{}` for {} is {}, outside the line `{}`",
                            dep.name, m.name, p.version, entry.line
                        )),
                    },
                }
            }
        }
    }
    for (path, packages) in &parsed {
        for p in packages.iter().flatten() {
            if !p.local && !CRATES_IO.contains(&p.source.as_str()) {
                problems.push(format!(
                    "{path}: `{}` {} does not come from crates.io ({})",
                    p.name, p.version, p.source
                ));
            }
        }
    }
}

// ---------------------------------------------------------------- npm

const NPM_REGISTRY: &str = "https://registry.npmjs.org/";

fn check_npm(tree: &Tree, table: &Table, problems: &mut Vec<String>) {
    let listed = entries_of(table, "npm");
    let Some(package) = tree.get("web/package.json") else {
        if !listed.is_empty() {
            problems.push("web/package.json is missing".to_string());
        }
        return;
    };
    let Ok(manifest) = serde_json::from_str::<serde_json::Value>(package) else {
        problems.push("web/package.json is not JSON".to_string());
        return;
    };
    let lock = tree
        .get("web/package-lock.json")
        .and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok());
    if lock.is_none() {
        problems.push("web/package-lock.json is missing or not JSON".to_string());
    }
    for section in [
        "overrides",
        "resolutions",
        "peerDependencies",
        "bundleDependencies",
        "bundledDependencies",
    ] {
        if manifest.get(section).is_some() {
            problems.push(format!(
                "web/package.json has `{section}`, which changes what is installed without a line in stack.toml; list the package as a dependency instead"
            ));
        }
    }
    if let Some(all) = lock
        .as_ref()
        .and_then(|l| l.get("packages"))
        .and_then(|p| p.as_object())
    {
        for (path, item) in all {
            let resolved = item.get("resolved").and_then(|r| r.as_str()).unwrap_or("");
            let linked = item.get("link").and_then(|l| l.as_bool()) == Some(true);
            if linked || (!resolved.is_empty() && !resolved.starts_with(NPM_REGISTRY)) {
                problems.push(format!(
                    "web/package-lock.json: `{path}` does not come from the npm registry ({resolved})"
                ));
            }
        }
    }
    let mut used: BTreeSet<String> = BTreeSet::new();
    for section in ["dependencies", "devDependencies", "optionalDependencies"] {
        let Some(deps) = manifest.get(section).and_then(|v| v.as_object()) else {
            continue;
        };
        for (name, line) in deps {
            let line = line.as_str().unwrap_or("");
            used.insert(name.clone());
            let Some(entry) = listed.get(name.as_str()) else {
                problems.push(format!("npm package `{name}` is missing from stack.toml"));
                continue;
            };
            if entry.line != line {
                problems.push(format!(
                    "web/package.json asks for `{name}` {line}; stack.toml says `{}`",
                    entry.line
                ));
            }
            if let Some(lock) = &lock {
                npm_lock_version(lock, name, entry, problems);
            }
        }
    }
    for name in listed.keys().filter(|n| !used.contains(**n)) {
        problems.push(format!(
            "stack.toml lists npm package `{name}` and web/package.json does not use it"
        ));
    }
}

fn npm_lock_version(
    lock: &serde_json::Value,
    name: &str,
    entry: &Entry,
    problems: &mut Vec<String>,
) {
    let held = lock
        .get("packages")
        .and_then(|p| p.get(format!("node_modules/{name}")))
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str());
    let Some(held) = held else {
        problems.push(format!("web/package-lock.json has no `{name}`"));
        return;
    };
    // An npm line written as a bare version is an exact pin.
    let wanted = match Version::parse(&entry.line) {
        Ok(v) => VersionReq::parse(&format!("={v}")),
        Err(_) => VersionReq::parse(&entry.line),
    };
    match (wanted, Version::parse(held)) {
        (Ok(req), Ok(v)) if req.matches(&v) => {}
        _ => problems.push(format!(
            "web/package-lock.json: `{name}` is {held}, outside the line `{}`",
            entry.line
        )),
    }
}

// ---------------------------------------------------------------- images and toolchain

/// The 64-hex digest after `@sha256:` in a line, or what follows it if it is malformed.
fn digest_of(line: &str) -> Option<String> {
    let rest = line.split("@sha256:").nth(1)?;
    let digest: String = rest
        .chars()
        .take_while(char::is_ascii_alphanumeric)
        .collect();
    (digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit())).then_some(digest)
}

/// Every `name@sha256:digest` in a text: (name, digest).
fn pinned_images(body: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = body[from..].find("@sha256:") {
        let at = from + at;
        let name: String = body[..at]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || "._/:-".contains(*c))
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        let rest = &body[at + 8..];
        let digest: String = rest
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        found.push((name, digest));
        from = at + 8;
    }
    found
}

fn repo_of(image: &str) -> &str {
    let name = image.split('@').next().unwrap_or(image);
    match name.rfind(':') {
        Some(at) if !name[at..].contains('/') => &name[..at],
        _ => name,
    }
}

/// The tag in `repo:tag@sha256:...`, when there is one.
fn tag_of(image: &str) -> Option<&str> {
    let name = image.split('@').next().unwrap_or(image);
    let at = name.rfind(':')?;
    let tag = &name[at + 1..];
    (!tag.contains('/') && !tag.is_empty()).then_some(tag)
}

fn check_images(tree: &Tree, table: &Table, problems: &mut Vec<String>) {
    let listed = entries_of(table, "image");
    let mut in_use: BTreeSet<String> = BTreeSet::new();
    for (path, body) in &tree.files {
        if path == "stack.toml" || path == "docs/stack.md" || path.ends_with(".rs") {
            continue;
        }
        let is_dockerfile = path
            .rsplit('/')
            .next()
            .is_some_and(|n| n.starts_with("Dockerfile"));
        if is_dockerfile {
            from_lines(path, body, problems);
        }
        for (name, digest) in pinned_images(body) {
            in_use.insert(digest.clone());
            let entry = listed
                .values()
                .find(|e| digest_of(&e.line).as_deref() == Some(&digest));
            match entry {
                None => problems.push(format!(
                    "{path}: image `{name}` is pinned by a digest stack.toml does not list ({digest})"
                )),
                Some(e) if repo_of(&e.line) != repo_of(&name) => problems.push(format!(
                    "{path}: digest {digest} belongs to `{}` in stack.toml, not `{name}`",
                    repo_of(&e.line)
                )),
                Some(e) => {
                    if let (Some(used), Some(listed_tag)) = (tag_of(&name), tag_of(&e.line))
                        && used != listed_tag
                    {
                        problems.push(format!(
                            "{path}: `{name}` has tag `{used}` but stack.toml lists `{listed_tag}` for this digest"
                        ));
                    }
                }
            }
        }
    }
    for e in listed.values() {
        let unused = digest_of(&e.line).is_none_or(|d| !in_use.contains(&d));
        if unused {
            problems.push(format!(
                "stack.toml lists image `{}` and no Dockerfile or script pins it",
                e.name
            ));
        }
    }
}

/// The instructions of a Dockerfile, a line split with a trailing `\` joined and comments left out.
fn instructions(body: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = String::new();
    for raw in body.lines() {
        let line = raw.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some(head) = line.strip_suffix('\\') {
            open.push_str(head);
            open.push(' ');
        } else {
            open.push_str(line);
            found.push(std::mem::take(&mut open));
        }
    }
    if !open.trim().is_empty() {
        found.push(open);
    }
    found.retain(|l| !l.trim().is_empty());
    found
}

/// The image a `--from=` or `--mount=...,from=...` option names, in an instruction's words.
fn from_option<'a>(words: &[&'a str]) -> Option<&'a str> {
    words.iter().find_map(|w| {
        w.strip_prefix("--from=").or_else(|| {
            w.strip_prefix("--mount=")
                .and_then(|m| m.split(',').find_map(|part| part.strip_prefix("from=")))
        })
    })
}

fn from_lines(path: &str, body: &str, problems: &mut Vec<String>) {
    let mut stages: BTreeSet<String> = BTreeSet::new();
    for instruction in instructions(body) {
        let words: Vec<&str> = instruction.split_whitespace().collect();
        let is_from = words
            .first()
            .is_some_and(|w| w.eq_ignore_ascii_case("FROM"));
        if !is_from {
            if let Some(source) = from_option(&words)
                && !stages.contains(&source.to_ascii_lowercase())
                && !source.chars().all(|c| c.is_ascii_digit())
                && digest_of(source).is_none()
            {
                problems.push(format!(
                    "{path}: `--from={source}` names an image with no digest"
                ));
            }
            continue;
        }
        let args: Vec<&str> = words[1..]
            .iter()
            .copied()
            .filter(|w| !w.starts_with("--"))
            .collect();
        let Some(image) = args.first() else {
            continue;
        };
        // The image is judged before the stage it starts is known: `FROM x AS x` is no proof.
        if *image != "scratch"
            && !stages.contains(&image.to_ascii_lowercase())
            && digest_of(image).is_none()
        {
            problems.push(format!("{path}: the FROM line for `{image}` has no digest"));
        }
        if args.get(1).is_some_and(|w| w.eq_ignore_ascii_case("AS"))
            && let Some(alias) = args.get(2)
        {
            stages.insert(alias.to_ascii_lowercase());
        }
    }
}

/// `rust-toolchain.toml`, the Dockerfile's tag comment, the table and `rustc --version` agree.
fn check_toolchain(tree: &Tree, table: &Table, options: &Options, problems: &mut Vec<String>) {
    let channel = tree
        .get("rust-toolchain.toml")
        .and_then(|t| t.parse::<toml::Table>().ok())
        .and_then(|t| Some(text(t.get("toolchain")?.as_table()?, "channel")))
        .unwrap_or_default();
    if channel.is_empty() {
        problems.push("rust-toolchain.toml has no toolchain channel".to_string());
        return;
    }
    let dockerfile = tree.get("build/Dockerfile").unwrap_or("");
    let comment = dockerfile
        .lines()
        .find_map(|l| l.strip_prefix("# rust:"))
        .map(|rest| rest.split(['-', ' ']).next().unwrap_or("").to_string());
    let listed = entries_of(table, "toolchain");
    let images = entries_of(table, "image");
    let from_table = listed.get("rust").map(|e| e.line.clone());
    let from_image = images
        .values()
        .find(|e| repo_of(&e.line) == "rust")
        .map(|e| {
            let tag = e.line.split('@').next().unwrap_or("");
            tag.split(':')
                .nth(1)
                .unwrap_or("")
                .split('-')
                .next()
                .unwrap_or("")
                .to_string()
        });
    let mut views = vec![
        ("rust-toolchain.toml", Some(channel.clone())),
        ("the Dockerfile's tag comment", comment),
    ];
    views.push(("the rust toolchain entry in stack.toml", from_table));
    views.push(("the rust image entry in stack.toml", from_image));
    if let Some(output) = &options.rustc {
        views.push((
            "rustc --version",
            output.split_whitespace().nth(1).map(str::to_string),
        ));
    }
    for (who, version) in views {
        match version {
            None => problems.push(format!("toolchain: {who} does not name a version")),
            Some(v) if v != channel => problems.push(format!(
                "toolchain: {who} says {v}, rust-toolchain.toml says {channel}"
            )),
            Some(_) => {}
        }
    }
    check_tools(tree, &listed, &images, dockerfile, problems);
}

/// Tools the build installs: each must be installed, from a real instruction (not a comment),
/// with `--locked`, at the table's exact version; the Node line must be the one
/// `web/package.json` asks for and the one the Node image is on.
fn check_tools(
    tree: &Tree,
    listed: &BTreeMap<&str, &Entry>,
    images: &BTreeMap<&str, &Entry>,
    dockerfile: &str,
    problems: &mut Vec<String>,
) {
    let steps = instructions(dockerfile);
    for (name, entry) in listed {
        match *name {
            "rust" => {}
            "node" => check_node(tree, entry, images, problems),
            other => {
                let wanted = format!("{other}@{}", entry.line);
                let install = steps.iter().find(|step| {
                    let words: Vec<&str> = step.split_whitespace().collect();
                    words.contains(&"install") && words.contains(&wanted.as_str())
                });
                match install {
                    None => problems.push(format!(
                        "toolchain `{other}`: build/Dockerfile does not install `{wanted}`"
                    )),
                    Some(step) if !step.split_whitespace().any(|w| w == "--locked") => {
                        problems.push(format!(
                            "toolchain `{other}`: build/Dockerfile installs `{wanted}` without --locked"
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
    }
}

/// The Node entry: `web/package.json` engines say the same line, and the Node image is on it
/// (a line `>=26 <27` and an image tagged `node:26-...`).
fn check_node(
    tree: &Tree,
    entry: &Entry,
    images: &BTreeMap<&str, &Entry>,
    problems: &mut Vec<String>,
) {
    let engines = tree
        .get("web/package.json")
        .and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok())
        .and_then(|v| v.get("engines")?.get("node")?.as_str().map(str::to_string));
    if engines.as_deref() != Some(entry.line.as_str()) {
        problems.push(format!(
            "toolchain `node`: stack.toml says `{}`, web/package.json engines say `{}`",
            entry.line,
            engines.unwrap_or_default()
        ));
    }
    let numbers: Vec<u64> = entry
        .line
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .collect();
    for image in images.values().filter(|e| repo_of(&e.line) == "node") {
        let major = tag_of(&image.line).and_then(first_number);
        let on_line = matches!(
            (major, numbers.as_slice()),
            (Some(m), [low, high]) if m == *low && m + 1 == *high
        );
        if !on_line {
            problems.push(format!(
                "toolchain `node`: the node image `{}` is not on the line `{}`",
                image.line.split('@').next().unwrap_or(""),
                entry.line
            ));
        }
    }
}

// ---------------------------------------------------------------- the documentation

fn support_words(e: &Entry) -> String {
    match e.class.as_str() {
        "lts" => "Its makers promise long-term support.".to_string(),
        "stable" => "Its makers publish no end date. We stay on the same first number of the version and refresh it every month.".to_string(),
        "pinned" if e.only_in.is_empty() => {
            "Nobody promises long-term support. We hold to this version and look again on a set date.".to_string()
        }
        "pinned" => format!(
            "Nobody promises long-term support. We hold to this version, use it only in these parts of the program: {}, and look again on a set date.",
            e.only_in.join(", ")
        ),
        _ => "Kept up to date by whoever provides it. We do not hold it back.".to_string(),
    }
}

fn shown_line(e: &Entry) -> String {
    let line = e.line.split('@').next().unwrap_or(&e.line);
    format!("`{}`", line.replace('|', "/"))
}

fn render_doc(table: &Table) -> String {
    let mut out = String::from(
        "# The supported stack\n\nGenerated by `cargo run -p xtask -- stack --write` from `stack.toml`. Do not edit by hand.\nEach row says what we use, who supports it, until when, and the date by which we look at it again.\nA date that has passed stops a release until someone has looked.\n",
    );
    let mut layers: Vec<&str> = Vec::new();
    for e in &table.entries {
        if !layers.contains(&e.layer.as_str()) {
            layers.push(&e.layer);
        }
    }
    for (title, build) in [
        ("Shipped to the person", false),
        ("Used to build and test only", true),
    ] {
        let _ = writeln!(out, "\n## {title}");
        for layer in layers.iter().filter(|l| l.starts_with("Build") == build) {
            let _ = writeln!(out, "\n### {}\n", layer.trim_start_matches("Build: "));
            out.push_str("| What | Version | Who supports it | Supported until | We look again by | Why we use it |\n|---|---|---|---|---|---|\n");
            for e in table.entries.iter().filter(|e| e.layer == *layer) {
                let until = if e.until.is_empty() {
                    "no date published"
                } else {
                    &e.until
                };
                let _ = writeln!(
                    out,
                    "| [{}]({}) | {} | {} | {} | {} | {} |",
                    e.name,
                    e.source,
                    shown_line(e),
                    support_words(e),
                    until,
                    e.review_by,
                    e.why.replace('|', "/")
                );
            }
        }
    }
    out.push_str("\n## Known problems we have accepted\n\n");
    if table.accepted.is_empty() {
        out.push_str("None.\n");
    }
    for a in &table.accepted {
        let _ = writeln!(
            out,
            "- {}: {} (look again by {})",
            a.id, a.reason, a.review_by
        );
    }
    out
}

// ---------------------------------------------------------------- entry points

#[derive(Default)]
pub(crate) struct Report {
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
}

/// Every condition of ADR 0006 section 5, on a tree already read.
pub(crate) fn examine(tree: &Tree, options: &Options) -> Report {
    let mut report = Report::default();
    let Some(source) = tree.get("stack.toml") else {
        report.problems.push("stack.toml is missing".to_string());
        return report;
    };
    let table = match parse_table(source) {
        Ok(t) => t,
        Err(found) => {
            report.problems.extend(found);
            return report;
        }
    };
    report.problems.extend(validate(&table));
    dates(&table, options, &mut report);
    let found = manifests(tree, &mut report.problems);
    if found.is_empty() {
        report
            .problems
            .push("no crate below crates/ or tests/, so nothing was checked".to_string());
    }
    check_cargo_setup(tree, &mut report.problems);
    check_crates(&table, &found, &mut report.problems);
    check_reexports(tree, &table, &mut report.problems);
    check_cargo_lock(tree, &table, &found, &mut report.problems);
    check_npm(tree, &table, &mut report.problems);
    check_images(tree, &table, &mut report.problems);
    check_toolchain(tree, &table, options, &mut report.problems);
    if tree.get("docs/stack.md") != Some(render_doc(&table).as_str()) {
        report.problems.push(
            "docs/stack.md is out of date; run `cargo run -p xtask -- stack --write`".to_string(),
        );
    }
    report
}

pub(crate) fn run(root: &Path, options: &Options, write: bool) -> Check {
    let mut tree = Tree::load(root)?;
    tree.whole(root)?;
    if write {
        let table = parse_table(&look::text(&root.join("stack.toml"))?)?;
        let doc = render_doc(&table);
        fs::write(root.join("docs/stack.md"), &doc)
            .map_err(|e| vec![format!("docs/stack.md: {e}")])?;
        tree.set("docs/stack.md", &doc);
    }
    let report = examine(&tree, options);
    for warning in &report.warnings {
        println!("xtask: warning: stack: {warning}");
    }
    if report.problems.is_empty() {
        Ok(())
    } else {
        Err(report.problems)
    }
}

/// The advisory ids `cargo audit` may ignore today: accepted, and not past their date.
pub(crate) fn accepted(root: &Path, today: i64) -> Result<Vec<String>, Vec<String>> {
    let table = parse_table(&look::text(&root.join("stack.toml"))?)?;
    Ok(table
        .accepted
        .iter()
        .filter(|a| parse_date(&a.review_by).is_some_and(|d| d >= today))
        .map(|a| a.id.clone())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Tree {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/stack/good");
        Tree::load(&root).unwrap()
    }

    fn day(text: &str) -> i64 {
        parse_date(text).unwrap()
    }

    fn today() -> Options {
        Options {
            today: Some(day("2026-12-21")),
            ..Options::default()
        }
    }

    /// The good tree with one file changed by replacing `from` with `to`.
    fn edited(path: &str, from: &str, to: &str) -> Tree {
        let mut tree = good();
        let body = tree.get(path).unwrap().to_string();
        assert!(body.contains(from), "{path} has no `{from}`");
        tree.set(path, &body.replace(from, to));
        tree
    }

    fn problems(tree: &Tree) -> Vec<String> {
        examine(tree, &today()).problems
    }

    fn says(found: &[String], part: &str) -> bool {
        found.iter().any(|p| p.contains(part))
    }

    #[test]
    fn the_good_tree_passes_with_no_problem() {
        let report = examine(&good(), &today());
        assert_eq!(report.problems, Vec::<String>::new());
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    #[test]
    fn a_dependency_missing_from_the_table_fails() {
        let tree = edited(
            "crates/api/Cargo.toml",
            "[dependencies]\n",
            "[dependencies]\nlog = \"0.4\"\n",
        );
        assert!(says(
            &problems(&tree),
            "crate `log` (used by api) is missing from stack.toml"
        ));
    }

    #[test]
    fn an_npm_package_missing_from_the_table_fails() {
        let tree = edited(
            "web/package.json",
            "\"react\": \"19.3.1\"",
            "\"react\": \"19.3.1\", \"left-pad\": \"1.3.0\"",
        );
        assert!(says(&problems(&tree), "npm package `left-pad` is missing"));
    }

    #[test]
    fn a_manifest_line_that_differs_from_the_table_fails() {
        let tree = edited(
            "Cargo.toml",
            "serde = { version = \"1\"",
            "serde = { version = \"2\"",
        );
        assert!(says(&problems(&tree), "asks for `2`"));
    }

    #[test]
    fn a_package_json_line_that_differs_from_the_table_fails() {
        let tree = edited(
            "web/package.json",
            "\"react\": \"19.3.1\"",
            "\"react\": \"19.3.2\"",
        );
        assert!(says(&problems(&tree), "asks for `react` 19.3.2"));
    }

    #[test]
    fn a_cargo_lock_version_outside_the_line_fails() {
        let tree = edited(
            "Cargo.lock",
            "name = \"serde\"\nversion = \"1.0.230\"",
            "name = \"serde\"\nversion = \"2.0.0\"",
        );
        assert!(says(
            &problems(&tree),
            "`serde` for api is 2.0.0, outside the line `1`"
        ));
    }

    #[test]
    fn the_other_version_of_a_crate_in_the_lock_is_not_ours_and_is_not_checked() {
        // getrandom 0.2 sits in the lock for another crate; ours is 0.4 and passes.
        let tree = good();
        assert!(tree.get("Cargo.lock").unwrap().contains("getrandom 0.4.4"));
        assert_eq!(problems(&tree), Vec::<String>::new());
    }

    #[test]
    fn a_package_lock_version_outside_the_line_fails() {
        let tree = edited(
            "web/package-lock.json",
            "\"version\": \"19.3.1\"",
            "\"version\": \"19.3.2\"",
        );
        assert!(says(
            &problems(&tree),
            "`react` is 19.3.2, outside the line `19.3.1`"
        ));
    }

    #[test]
    fn a_pinned_crate_used_outside_its_crates_fails() {
        let tree = edited(
            "crates/api/Cargo.toml",
            "[dependencies]\n",
            "[dependencies]\nrusqlite = { workspace = true }\n",
        );
        assert!(says(
            &problems(&tree),
            "`rusqlite` is used by `api`, but stack.toml confines it to: store"
        ));
    }

    #[test]
    fn a_pinned_crate_without_only_in_fails() {
        let tree = edited("stack.toml", "only_in = [\"store\"]\n", "");
        assert!(says(&problems(&tree), "is pinned and needs only_in"));
    }

    #[test]
    fn a_from_line_without_a_digest_fails() {
        let tree = edited(
            "build/Dockerfile",
            "FROM rust@sha256:",
            "FROM rust:1.100.1-trixie #",
        );
        assert!(says(
            &problems(&tree),
            "the FROM line for `rust:1.100.1-trixie` has no digest"
        ));
    }

    #[test]
    fn a_digest_the_table_does_not_list_fails() {
        let tree = edited("build/web.sh", &"a".repeat(64), &"c".repeat(64));
        let found = problems(&tree);
        assert!(says(&found, "pinned by a digest stack.toml does not list"));
        assert!(says(&found, "no Dockerfile or script pins it"));
    }

    #[test]
    fn a_toolchain_file_that_disagrees_with_the_table_fails() {
        let tree = edited("rust-toolchain.toml", "1.100.1", "1.100.0");
        assert!(says(
            &problems(&tree),
            "the Dockerfile's tag comment says 1.100.1, rust-toolchain.toml says 1.100.0"
        ));
    }

    #[test]
    fn a_dockerfile_comment_that_disagrees_fails() {
        let tree = edited(
            "build/Dockerfile",
            "# rust:1.100.1-trixie",
            "# rust:1.99.0-trixie",
        );
        assert!(says(
            &problems(&tree),
            "the Dockerfile's tag comment says 1.99.0"
        ));
    }

    #[test]
    fn a_rustc_that_disagrees_fails_and_one_that_agrees_passes() {
        let wrong = Options {
            rustc: Some("rustc 1.99.0 (abc 2026-01-01)".to_string()),
            ..today()
        };
        assert!(says(
            &examine(&good(), &wrong).problems,
            "rustc --version says 1.99.0"
        ));
        let right = Options {
            rustc: Some("rustc 1.100.1 (abc 2026-11-25)".to_string()),
            ..today()
        };
        assert_eq!(examine(&good(), &right).problems, Vec::<String>::new());
    }

    #[test]
    fn an_entry_without_a_class_a_source_or_a_review_date_fails() {
        let tree = edited(
            "stack.toml",
            "class = \"stable\"\nuntil = \"\"\nreview_by = \"2027-03-31\"\nwhy = \"Reads and writes JSON.\"\nsource = \"https://crates.io/crates/serde_json\"\n",
            "until = \"\"\nwhy = \"Reads and writes JSON.\"\n",
        );
        let found = problems(&tree);
        assert!(says(&found, "`serde_json` has no class"));
        assert!(says(&found, "`serde_json` has no source"));
        assert!(says(&found, "`serde_json` has no valid review_by"));
    }

    #[test]
    fn an_entry_that_nothing_uses_fails() {
        let tree = edited(
            "stack.toml",
            "[[accepted]]",
            "[[entry]]\nname = \"ghost\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"1\"\nclass = \"stable\"\nuntil = \"\"\nreview_by = \"2027-03-31\"\nwhy = \"Nothing uses it.\"\nsource = \"https://crates.io/crates/ghost\"\n\n[[accepted]]",
        );
        assert!(says(
            &problems(&tree),
            "lists crate `ghost` and no crate depends on it"
        ));
    }

    #[test]
    fn a_stale_document_fails() {
        let tree = edited("docs/stack.md", "# The supported stack", "# An old title");
        assert!(says(&problems(&tree), "docs/stack.md is out of date"));
    }

    #[test]
    fn dates_a_day_before_the_day_and_a_day_after() {
        let date = day("2027-01-07");
        assert_eq!(date_state(date, date - 1), DateState::Soon(1));
        assert_eq!(date_state(date, date), DateState::Soon(0));
        assert_eq!(date_state(date, date + 1), DateState::Passed(1));
        assert_eq!(date_state(date, date - 60), DateState::Soon(60));
        assert_eq!(date_state(date, date - 61), DateState::Far);
    }

    #[test]
    fn dates_parse_and_count_days_correctly() {
        assert_eq!(parse_date("1970-01-01"), Some(0));
        assert_eq!(day("2024-03-01") - day("2024-02-28"), 2);
        assert_eq!(day("2027-01-01") - day("2026-01-01"), 365);
        assert_eq!(parse_date("2026-02-29"), None);
        assert_eq!(parse_date("2026-13-01"), None);
        assert_eq!(parse_date("2026-1-1"), None);
        assert_eq!(parse_date(""), None);
    }

    fn with_review_date(date: &str) -> Tree {
        edited(
            "stack.toml",
            "name = \"serde\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"1\"\nclass = \"stable\"\nuntil = \"\"\nreview_by = \"2027-03-31\"",
            &format!(
                "name = \"serde\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"1\"\nclass = \"stable\"\nuntil = \"\"\nreview_by = \"{date}\""
            ),
        )
    }

    fn at(today_text: &str, release: bool, tree: &Tree) -> Report {
        // The document shows review dates, so regenerate it for the edited table.
        let mut tree = Tree {
            files: tree.files.clone(),
        };
        let table = parse_table(tree.get("stack.toml").unwrap()).unwrap();
        tree.set("docs/stack.md", &render_doc(&table));
        examine(
            &tree,
            &Options {
                today: Some(day(today_text)),
                release,
                rustc: None,
            },
        )
    }

    #[test]
    fn a_review_date_warns_the_day_before_and_the_day_of() {
        let tree = with_review_date("2026-12-21");
        for today_text in ["2026-12-20", "2026-12-21"] {
            let report = at(today_text, true, &tree);
            assert_eq!(report.problems, Vec::<String>::new(), "{today_text}");
            assert!(
                says(&report.warnings, "review_by 2026-12-21 is in"),
                "{today_text}"
            );
        }
    }

    #[test]
    fn a_review_date_the_day_after_warns_and_in_release_mode_fails() {
        let tree = with_review_date("2026-12-21");
        let normal = at("2026-12-22", false, &tree);
        assert_eq!(normal.problems, Vec::<String>::new());
        assert!(says(
            &normal.warnings,
            "review_by 2026-12-21 passed 1 days ago"
        ));
        let release = at("2026-12-22", true, &tree);
        assert!(says(
            &release.problems,
            "review_by 2026-12-21 passed 1 days ago"
        ));
    }

    #[test]
    fn an_until_date_is_checked_like_a_review_date() {
        let tree = edited(
            "stack.toml",
            "name = \"serde\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"1\"\nclass = \"stable\"\nuntil = \"\"",
            "name = \"serde\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"1\"\nclass = \"stable\"\nuntil = \"2026-12-21\"",
        );
        assert!(says(
            &at("2026-12-21", true, &tree).warnings,
            "until 2026-12-21 is in 0 days"
        ));
        assert!(says(
            &at("2026-12-22", true, &tree).problems,
            "until 2026-12-21 passed"
        ));
    }

    #[test]
    fn an_accepted_advisory_is_a_problem_in_release_mode_after_its_date() {
        let report = at("2027-06-02", true, &good());
        assert!(says(
            &report.problems,
            "accepted advisory `RUSTSEC-0000-0000`: review_by 2027-06-01 passed"
        ));
    }

    #[test]
    fn no_date_given_is_said_out_loud() {
        let report = examine(&good(), &Options::default());
        assert!(says(&report.warnings, "dates were not checked"));
    }

    #[test]
    fn the_tree_is_read_from_disk_the_same_way() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/stack/good");
        assert_eq!(run(&root, &Options::default(), false), Ok(()));
    }

    // ------------------------------------------------ review round: holes in the check

    #[test]
    fn a_tree_with_a_member_or_the_crates_gone_is_not_the_tree() {
        let root = Path::new("root");
        let mut tree = good();
        assert_eq!(tree.whole(root), Ok(()));
        tree.set("Cargo.toml", "[workspace]\nmembers = [\"tests/gone\"]\n");
        let said = tree.whole(root).unwrap_err().join("");
        assert!(said.contains("tests/gone/Cargo.toml is missing"), "{said}");
        tree.set("Cargo.toml", "[workspace]\n");
        tree.files.retain(|path, _| !path.starts_with("crates/"));
        tree.set("tests/e2e/src/lib.rs", "");
        let said = tree.whole(root).unwrap_err().join("");
        assert!(said.contains("no Rust file found"), "{said}");
    }

    const AUDIT_LINE: &str = "RUN cargo install --locked cargo-audit@0.23.0";
    const RUST_DIGEST: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn with_extra(path: &str, extra: &str) -> Tree {
        let mut tree = good();
        let body = tree.get(path).unwrap_or("").to_string();
        tree.set(path, &format!("{body}\n{extra}\n"));
        tree
    }

    #[test]
    fn a_date_with_a_sign_in_it_is_not_a_date() {
        assert_eq!(parse_date("2026-+1-05"), None);
        assert_eq!(parse_date("+026-01-01"), None);
        assert_eq!(parse_date("2026-01-+5"), None);
        assert!(parse_date("2026-01-05").is_some());
    }

    #[test]
    fn a_release_check_without_a_day_is_a_problem_not_a_pass() {
        let options = Options {
            release: true,
            ..Options::default()
        };
        let report = examine(&good(), &options);
        assert!(says(&report.problems, "--release needs --today"));
    }

    #[test]
    fn a_from_line_cannot_vouch_for_itself_by_naming_its_own_stage() {
        let tree = with_extra("build/Dockerfile", "FROM ubuntu AS ubuntu");
        assert!(says(
            &problems(&tree),
            "the FROM line for `ubuntu` has no digest"
        ));
    }

    #[test]
    fn a_later_from_line_may_name_an_earlier_stage() {
        let tree = with_extra(
            "build/Dockerfile",
            "FROM rust@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb AS base\nFROM base",
        );
        assert_eq!(problems(&tree), Vec::<String>::new());
    }

    #[test]
    fn a_from_line_split_over_two_lines_is_still_read() {
        let tree = with_extra("build/Dockerfile", "FROM \\\n  evil:latest");
        assert!(says(
            &problems(&tree),
            "the FROM line for `evil:latest` has no digest"
        ));
    }

    #[test]
    fn an_image_named_through_a_build_argument_fails() {
        let tree = with_extra(
            "build/Dockerfile",
            "ARG BASE=rust@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\nFROM ${BASE}",
        );
        assert!(says(
            &problems(&tree),
            "the FROM line for `${BASE}` has no digest"
        ));
    }

    #[test]
    fn an_image_copied_from_without_a_digest_fails() {
        let tree = with_extra("build/Dockerfile", "COPY --from=nginx:latest /a /b");
        assert!(says(
            &problems(&tree),
            "`--from=nginx:latest` names an image with no digest"
        ));
        let stage = with_extra(
            "build/Dockerfile",
            "FROM rust@sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb AS base\nCOPY --from=base /a /b\nCOPY --from=0 /a /b",
        );
        assert_eq!(problems(&stage), Vec::<String>::new());
    }

    #[test]
    fn a_tag_that_disagrees_with_the_listed_image_fails() {
        let tree = edited(
            "build/Dockerfile",
            "FROM rust@sha256:",
            "FROM rust:1.99.0-trixie@sha256:",
        );
        assert!(says(&problems(&tree), "tag `1.99.0-trixie`"));
        let same = edited(
            "build/Dockerfile",
            "FROM rust@sha256:",
            "FROM rust:1.100.1-trixie@sha256:",
        );
        assert_eq!(problems(&same), Vec::<String>::new());
    }

    #[test]
    fn a_node_image_of_another_major_than_the_node_line_fails() {
        let tree = edited("stack.toml", "node:26-trixie-slim@", "node:25-trixie-slim@");
        assert!(says(&problems(&tree), "node image"));
    }

    #[test]
    fn a_tool_named_only_in_a_comment_is_not_installed() {
        let tree = edited(
            "build/Dockerfile",
            AUDIT_LINE,
            "# cargo-audit@0.23.0\nRUN cargo install --locked cargo-audit@0.22.0",
        );
        assert!(says(
            &problems(&tree),
            "does not install `cargo-audit@0.23.0`"
        ));
    }

    #[test]
    fn a_tool_installed_without_locked_fails() {
        let tree = edited(
            "build/Dockerfile",
            AUDIT_LINE,
            "RUN cargo install cargo-audit@0.23.0",
        );
        assert!(says(&problems(&tree), "--locked"));
    }

    #[test]
    fn a_tool_with_a_longer_version_is_not_the_pinned_one() {
        let tree = edited(
            "build/Dockerfile",
            AUDIT_LINE,
            "RUN cargo install --locked cargo-audit@0.23.01",
        );
        assert!(says(
            &problems(&tree),
            "does not install `cargo-audit@0.23.0`"
        ));
    }

    #[test]
    fn a_git_dependency_fails_even_for_a_listed_name() {
        let tree = edited(
            "Cargo.toml",
            "serde = { version = \"1\"",
            "serde = { git = \"https://example.com/serde\", version = \"1\"",
        );
        assert!(says(&problems(&tree), "from a git repository"));
    }

    #[test]
    fn a_dependency_from_another_registry_fails() {
        let tree = with_extra(
            "crates/api/Cargo.toml",
            "[dependencies.serde_json]\nversion = \"1\"\nregistry = \"mine\"",
        );
        assert!(says(&problems(&tree), "from another registry"));
    }

    #[test]
    fn a_path_dependency_outside_the_crates_folder_fails() {
        let tree = edited(
            "crates/api/Cargo.toml",
            "[dependencies]\n",
            "[dependencies]\nevil = { path = \"../../../evil\" }\n",
        );
        assert!(says(&problems(&tree), "path dependency `evil`"));
    }

    #[test]
    fn a_path_dependency_on_a_crate_of_ours_passes() {
        let tree = edited(
            "crates/api/Cargo.toml",
            "[dependencies]\n",
            "[dependencies]\nstore = { path = \"../store\" }\n",
        );
        assert_eq!(problems(&tree), Vec::<String>::new());
    }

    #[test]
    fn a_patch_or_replace_section_fails() {
        for section in [
            "[patch.crates-io]\nserde = { path = \"crates/api\" }",
            "[replace]\n\"serde:1.0.230\" = { path = \"crates/api\" }",
        ] {
            let tree = with_extra("Cargo.toml", section);
            assert!(says(&problems(&tree), "swaps a crate"), "{section}");
        }
    }

    #[test]
    fn a_cargo_source_replacement_fails() {
        let mut tree = good();
        tree.set(
            ".cargo/config.toml",
            "[source.crates-io]\nreplace-with = \"mirror\"\n",
        );
        assert!(says(&problems(&tree), ".cargo/config.toml"));
    }

    #[test]
    fn a_lock_package_from_git_fails() {
        let tree = edited(
            "Cargo.lock",
            "name = \"rusqlite\"\nversion = \"0.44.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"",
            "name = \"rusqlite\"\nversion = \"0.44.0\"\nsource = \"git+https://example.com/rusqlite#abc\"",
        );
        assert!(says(&problems(&tree), "does not come from crates.io"));
    }

    #[test]
    fn a_direct_dependency_on_two_lines_in_the_lock_fails() {
        let tree = edited(
            "Cargo.lock",
            "\"getrandom 0.4.4\",\n \"serde\",",
            "\"getrandom 0.4.4\",\n \"getrandom 0.2.17\",\n \"serde\",",
        );
        assert!(says(
            &problems(&tree),
            "`getrandom` for api is 0.2.17, outside the line `0.4`"
        ));
    }

    #[test]
    fn a_lock_with_two_versions_and_no_saying_which_fails() {
        let tree = edited("Cargo.lock", "\"getrandom 0.4.4\",", "\"getrandom\",");
        assert!(says(&problems(&tree), "several `getrandom`"));
    }

    #[test]
    fn a_workspace_member_outside_the_crates_folder_fails() {
        let tree = edited(
            "Cargo.toml",
            "members = [\"crates/api\", \"crates/store\"]",
            "members = [\"crates/api\", \"crates/store\", \"tools/sneaky\"]",
        );
        assert!(says(&problems(&tree), "`tools/sneaky`"));
        let tests = edited(
            "Cargo.toml",
            "members = [\"crates/api\", \"crates/store\"]",
            "members = [\"crates/api\", \"crates/store\", \"tests/e2e\"]",
        );
        assert!(!says(&problems(&tests), "`tests/e2e`"));
    }

    #[test]
    fn a_workspace_dependency_renamed_onto_a_pinned_crate_is_confined() {
        let mut tree = edited(
            "Cargo.toml",
            "getrandom = \"0.4\"",
            "getrandom = \"0.4\"\ndb = { version = \"0.44\", package = \"rusqlite\" }",
        );
        let api = tree.get("crates/api/Cargo.toml").unwrap().to_string();
        tree.set(
            "crates/api/Cargo.toml",
            &api.replace(
                "[dependencies]\n",
                "[dependencies]\ndb = { workspace = true }\n",
            ),
        );
        assert!(says(
            &problems(&tree),
            "`rusqlite` is used by `api`, but stack.toml confines it to: store"
        ));
    }

    #[test]
    fn a_target_dev_and_build_dependency_are_all_seen() {
        for section in [
            "[target.'cfg(windows)'.dependencies]",
            "[dev-dependencies]",
            "[build-dependencies]",
            "[target.'cfg(unix)'.dev-dependencies]",
        ] {
            let tree = with_extra(
                "crates/api/Cargo.toml",
                &format!("{section}\nrusqlite = {{ workspace = true }}"),
            );
            assert!(
                says(&problems(&tree), "`rusqlite` is used by `api`"),
                "{section}"
            );
        }
    }

    #[test]
    fn a_re_export_of_a_pinned_crate_fails() {
        for line in [
            "pub use rusqlite::Connection;",
            "pub use rusqlite;",
            "    pub extern crate rusqlite;",
            "pub use ::rusqlite as db;",
        ] {
            let mut tree = good();
            tree.set("crates/store/src/lib.rs", &format!("{line}\n"));
            assert!(
                says(&problems(&tree), "re-exports the confined crate `rusqlite`"),
                "{line}"
            );
        }
        let mut quiet = good();
        quiet.set(
            "crates/store/src/lib.rs",
            "use rusqlite::Connection;\npub use crate::inner::Thing;\n",
        );
        assert_eq!(problems(&quiet), Vec::<String>::new());
    }

    #[test]
    fn a_hyphenated_pinned_crate_is_found_by_its_underscore_name() {
        let mut tree = edited(
            "stack.toml",
            "[[accepted]]",
            "[[entry]]\nname = \"hyper-util\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"0.1\"\nclass = \"pinned\"\nuntil = \"\"\nreview_by = \"2027-03-31\"\nonly_in = [\"store\"]\nwhy = \"Glue.\"\nsource = \"https://crates.io/crates/hyper-util\"\n\n[[accepted]]",
        );
        tree.set("crates/store/src/lib.rs", "pub use hyper_util::rt;\n");
        assert!(says(
            &problems(&tree),
            "re-exports the confined crate `hyper-util`"
        ));
    }

    #[test]
    fn a_zero_point_line_may_not_be_called_stable() {
        let tree = edited(
            "stack.toml",
            "line = \"0.44\"\nclass = \"pinned\"",
            "line = \"0.44\"\nclass = \"stable\"",
        );
        assert!(says(&problems(&tree), "is a 0.x line and must be pinned"));
    }

    #[test]
    fn a_confinement_naming_a_crate_that_does_not_exist_fails() {
        let tree = edited(
            "stack.toml",
            "only_in = [\"store\"]",
            "only_in = [\"store\", \"stroe\"]",
        );
        assert!(says(&problems(&tree), "only_in names `stroe`"));
    }

    #[test]
    fn a_review_date_after_the_end_date_fails() {
        let tree = edited(
            "stack.toml",
            "until = \"2028-08-09\"\nreview_by = \"2028-02-01\"\nwhy = \"The room the program",
            "until = \"2028-08-09\"\nreview_by = \"2028-08-10\"\nwhy = \"The room the program",
        );
        assert!(says(
            &problems(&tree),
            "review_by 2028-08-10 is after until"
        ));
    }

    #[test]
    fn an_accepted_id_that_could_carry_an_option_fails() {
        for id in [
            "RUSTSEC-2026-0001 --deny warnings",
            "--deny",
            "rustsec-2026-0001",
            "",
        ] {
            let tree = edited(
                "stack.toml",
                "id = \"RUSTSEC-0000-0000\"",
                &format!("id = \"{id}\""),
            );
            assert!(says(&problems(&tree), "accepted advisory"), "`{id}`");
        }
        for id in ["GHSA-abcd-1234-wxyz", "1099999", "RUSTSEC-2026-0001"] {
            let tree = edited(
                "stack.toml",
                "id = \"RUSTSEC-0000-0000\"",
                &format!("id = \"{id}\""),
            );
            assert!(!says(&problems(&tree), "accepted advisory"), "`{id}`");
        }
    }

    #[test]
    fn an_advisory_accepted_twice_fails() {
        let tree = with_extra(
            "stack.toml",
            "[[accepted]]\nid = \"RUSTSEC-0000-0000\"\nreason = \"again\"\nreview_by = \"2027-06-01\"",
        );
        assert!(says(&problems(&tree), "accepted twice"));
    }

    #[test]
    fn a_misspelt_key_or_table_in_the_table_fails() {
        let key = edited(
            "stack.toml",
            "only_in = [\"store\"]",
            "only-in = [\"store\"]",
        );
        assert!(says(&problems(&key), "unknown key `only-in`"));
        let table = with_extra("stack.toml", "[[entries]]\nname = \"x\"");
        assert!(says(&problems(&table), "unknown table `entries`"));
    }

    #[test]
    fn an_unquoted_date_is_still_a_date() {
        let tree = edited(
            "stack.toml",
            "name = \"serde\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"1\"\nclass = \"stable\"\nuntil = \"\"",
            "name = \"serde\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"1\"\nclass = \"stable\"\nuntil = 2026-12-21",
        );
        assert!(says(
            &at("2026-12-22", true, &tree).problems,
            "until 2026-12-21 passed"
        ));
    }

    #[test]
    fn an_entry_listed_twice_fails() {
        let tree = edited(
            "stack.toml",
            "[[accepted]]",
            "[[entry]]\nname = \"serde\"\nlayer = \"Data\"\nkind = \"crate\"\nline = \"1\"\nclass = \"stable\"\nuntil = \"\"\nreview_by = \"2027-03-31\"\nwhy = \"Again.\"\nsource = \"https://crates.io/crates/serde\"\n\n[[accepted]]",
        );
        assert!(says(&problems(&tree), "crate `serde` is listed twice"));
    }

    #[test]
    fn the_other_small_entry_faults_are_each_named() {
        let kind = edited(
            "stack.toml",
            "name = \"react\"\nlayer = \"Interface\"\nkind = \"npm\"",
            "name = \"react\"\nlayer = \"Interface\"\nkind = \"gadget\"",
        );
        assert!(says(&problems(&kind), "unknown kind"));
        let source = edited(
            "stack.toml",
            "source = \"https://crates.io/crates/serde\"",
            "source = \"http://crates.io/crates/serde\"",
        );
        assert!(says(&problems(&source), "source must be an https page"));
        let until = edited("stack.toml", "until = \"2029-04-30\"", "until = \"soon\"");
        assert!(says(&problems(&until), "until is not a date"));
        let digest = edited(
            "stack.toml",
            &format!("@sha256:{RUST_DIGEST}"),
            "@sha256:short",
        );
        assert!(says(&problems(&digest), "needs a @sha256 digest"));
    }

    #[test]
    fn an_advisory_is_ignorable_through_the_day_it_is_reviewed_and_not_after() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/stack/good");
        let review = day("2027-06-01");
        assert_eq!(
            accepted(&root, review),
            Ok(vec!["RUSTSEC-0000-0000".to_string()])
        );
        assert_eq!(accepted(&root, review + 1), Ok(Vec::<String>::new()));
    }

    #[test]
    fn an_npm_package_from_outside_the_registry_fails() {
        let tree = edited(
            "web/package-lock.json",
            "\"node_modules/react\": { \"version\": \"19.3.1\" }",
            "\"node_modules/react\": { \"version\": \"19.3.1\", \"resolved\": \"git+ssh://git@example.com/react.git\" }",
        );
        assert!(says(
            &problems(&tree),
            "does not come from the npm registry"
        ));
        let ok = edited(
            "web/package-lock.json",
            "\"node_modules/react\": { \"version\": \"19.3.1\" }",
            "\"node_modules/react\": { \"version\": \"19.3.1\", \"resolved\": \"https://registry.npmjs.org/react/-/react-19.3.1.tgz\" }",
        );
        assert_eq!(problems(&ok), Vec::<String>::new());
    }

    #[test]
    fn an_npm_override_or_peer_section_fails() {
        for section in [
            "overrides",
            "resolutions",
            "peerDependencies",
            "bundleDependencies",
        ] {
            let tree = edited(
                "web/package.json",
                "\"engines\"",
                &format!("\"{section}\": {{ \"react\": \"18.0.0\" }}, \"engines\""),
            );
            assert!(says(&problems(&tree), &format!("`{section}`")), "{section}");
        }
    }

    #[test]
    fn a_re_export_of_a_confined_stable_crate_fails_and_of_a_free_one_passes() {
        let mut tree = edited(
            "stack.toml",
            "why = \"Reads and writes JSON.\"",
            "only_in = [\"store\"]\nwhy = \"Reads and writes JSON.\"",
        );
        tree.set("crates/store/src/lib.rs", "pub use serde_json::Value;\n");
        assert!(says(
            &problems(&tree),
            "re-exports the confined crate `serde_json`"
        ));
        let mut free = good();
        free.set("crates/store/src/lib.rs", "pub use serde_json::Value;\n");
        assert_eq!(problems(&free), Vec::<String>::new());
    }
}
