//! Unused exports and unreached modules (spec 09 section 2.3), from the source
//! text alone: a `pub` item whose name no other crate writes could be
//! `pub(crate)` or private, and a source file no `mod` line leads to is dead.
//!
//! "Another crate" is every other build target that can reach the item: the
//! package's own programs, tests, examples and documentation tests, and every
//! package that depends on it, directly or through others. A public item named
//! in the signature of an item that is used stays public with it. An exception
//! needs a line with a reason in `rules/unused-exports.toml`.
//!
//! What it cannot see, always on the side of saying nothing:
//! - a `mod` or `include!` written inside a function body is not followed (the
//!   file is then reported, so this one is loud);
//! - two things with one name: a use of either counts for both, so common names
//!   (`new`, `get`, `id`) are nearly never reported;
//! - struct fields, enum variants and trait methods are not looked at;
//! - everything written inside a public enum or trait, default method bodies
//!   included, counts as its signature;
//! - what a macro generates, and anything a macro body mentions, counts as used;
//! - a name written by another crate that means something else there, also in
//!   `{braces}` inside any string;
//! - code that only one platform or feature builds is read like any other.
//!
//! It can be wrong the other way only where a name reaches another crate
//! without being written there and without appearing in a public signature;
//! the compiler then refuses the narrowing, and the item gets an exception.

pub(crate) mod lex;
pub(crate) mod parse;

use crate::{Check, look};
use lex::Tok;
use parse::Parsed;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const KEEP_FILE: &str = "rules/unused-exports.toml";

#[derive(Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Library,
    Program,
    Test,
}

struct Package {
    name: String,
    /// The names of the packages in this repository it depends on.
    deps: BTreeSet<String>,
    roots: Vec<(String, TargetKind)>,
}

/// One source file as part of one build target.
struct Unit {
    package: usize,
    kind: TargetKind,
    file: String,
    parsed: Parsed,
    /// The names the file uses (not the ones it declares).
    uses: Vec<String>,
    /// The names its documentation tests write.
    documented: Vec<String>,
}

/// `a/b/../c` as `a/c`.
fn normal(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn folder(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// The names an inline format argument writes: `{name}` and `{name:?}`.
fn captured(text: &str, out: &mut Vec<String>) {
    for part in text.replace("{{", " ").split('{').skip(1) {
        let name: String = part
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let after = part[name.len()..].chars().next();
        if !name.is_empty() && matches!(after, Some('}' | ':')) {
            out.push(name);
        }
    }
}

/// The attribute values that derive macros read as Rust paths.
const PATH_KEYS: [&str; 8] = [
    "default",
    "with",
    "serialize_with",
    "deserialize_with",
    "skip_serializing_if",
    "from",
    "try_from",
    "into",
];

/// The names in `key = "a::b"`, when the key is one of those.
fn path_value(before: &[(Tok, usize)], text: &str, out: &mut Vec<String>) {
    let [.., (Tok::Ident(key), _), (Tok::Punct('='), _)] = before else {
        return;
    };
    let path = |c: char| c.is_alphanumeric() || "_:<>".contains(c);
    if PATH_KEYS.contains(&key.as_str()) && text.chars().all(path) {
        let names = text.split(|c| ":<>".contains(c));
        out.extend(names.filter(|n| !n.is_empty()).map(str::to_string));
    }
}

fn used_names(tokens: &[(Tok, usize)]) -> Vec<String> {
    const DECLARES: [&str; 8] = [
        "fn", "struct", "enum", "trait", "type", "const", "static", "mod",
    ];
    let mut out = Vec::new();
    let mut declared = false;
    for (at, (token, _)) in tokens.iter().enumerate() {
        match token {
            Tok::Ident(name) => {
                if !declared {
                    out.push(name.clone());
                }
                // `*const T` points at a `T`; it does not declare one.
                let pointer = at > 0 && tokens[at - 1].0 == Tok::Punct('*');
                declared = !pointer && DECLARES.contains(&name.as_str());
            }
            Tok::Punct(_) => declared = false,
            Tok::Lit(text) => {
                declared = false;
                captured(text, &mut out);
                path_value(&tokens[..at], text, &mut out);
            }
        }
    }
    out
}

/// The files the `mod` lines of one file may mean: (path, whether it looks for
/// its own modules beside itself, whether the line is for tests only).
fn children(file: &str, is_root: bool, parsed: &Parsed) -> Vec<(String, bool, bool)> {
    let name = file.rsplit('/').next();
    let own = is_root || matches!(name, Some("lib.rs" | "main.rs" | "mod.rs"));
    let base = if own {
        folder(file).to_string()
    } else {
        file.trim_end_matches(".rs").to_string()
    };
    let mut found = Vec::new();
    for module in &parsed.modules {
        let mut dir = base.clone();
        for name in &module.inside {
            dir = format!("{dir}/{name}");
        }
        for path in &module.paths {
            // A file named by its path looks for its own modules beside it.
            let from = folder(file);
            found.push((normal(&format!("{from}/{path}")), true, module.test));
        }
        if module.default {
            let flat = normal(&format!("{dir}/{}.rs", module.name));
            let nested = normal(&format!("{dir}/{}/mod.rs", module.name));
            found.push((flat, false, module.test));
            found.push((nested, false, module.test));
        }
    }
    found
}

/// The files that are reached only through a `mod` line for tests.
pub(crate) fn test_only_files(files: &BTreeMap<String, String>) -> BTreeSet<String> {
    let parsed: BTreeMap<&String, Parsed> = files
        .iter()
        .filter(|(file, _)| file.ends_with(".rs"))
        .map(|(file, text)| (file, parse::parse(&lex::lex(text), false)))
        .collect();
    // A file named by a `#[path]` looks for its own modules beside it.
    let by_path: BTreeSet<String> = parsed
        .iter()
        .flat_map(|(file, of)| children(file, false, of))
        .filter(|(_, beside, _)| *beside)
        .map(|(child, _, _)| child)
        .collect();
    let named: BTreeSet<String> = parsed
        .iter()
        .flat_map(|(file, of)| children(file, by_path.contains(*file), of))
        .map(|(child, _, _)| child)
        .collect();
    let mut queue: Vec<(String, bool, bool)> = parsed
        .keys()
        .filter(|file| !named.contains(**file))
        .map(|file| ((*file).clone(), true, false))
        .collect();
    let mut seen = BTreeSet::new();
    let (mut shipped, mut tested) = (BTreeSet::new(), BTreeSet::new());
    while let Some((file, is_root, test)) = queue.pop() {
        let Some(of) = parsed.get(&file) else {
            continue;
        };
        if !seen.insert((file.clone(), test)) {
            continue;
        }
        for (child, named, in_test) in children(&file, is_root, of) {
            queue.push((child, named, test || in_test));
        }
        if test {
            tested.insert(file);
        } else {
            shipped.insert(file);
        }
    }
    &tested - &shipped
}

/// Reads a target from its root through every `mod` line.
fn walk(
    package: usize,
    root: &str,
    kind: TargetKind,
    files: &BTreeMap<String, String>,
    units: &mut Vec<Unit>,
) {
    let mut queue = vec![(root.to_string(), true, false)];
    let mut seen = BTreeSet::new();
    while let Some((file, is_root, test)) = queue.pop() {
        let Some(text) = files.get(&file) else {
            continue;
        };
        if !seen.insert(file.clone()) {
            continue;
        }
        let lexed = lex::lex(text);
        let parsed = parse::parse(&lexed, test);
        for (child, named, in_test) in children(&file, is_root, &parsed) {
            queue.push((child, named, test || in_test));
        }
        let uses = used_names(&lexed.tokens);
        units.push(Unit {
            package,
            kind,
            file,
            parsed,
            uses,
            documented: lexed.doc_idents,
        });
    }
}

/// Whether `user` depends on `package`, directly or through others.
fn depends(packages: &[Package], user: usize, package: usize) -> bool {
    let mut queue = vec![user];
    let mut seen = BTreeSet::new();
    while let Some(next) = queue.pop() {
        for name in &packages[next].deps {
            let Some(at) = packages.iter().position(|p| &p.name == name) else {
                continue;
            };
            if at == package {
                return true;
            }
            if seen.insert(at) {
                queue.push(at);
            }
        }
    }
    false
}

/// The names of a library's items that must stay public.
fn needed(
    packages: &[Package],
    units: &[Unit],
    package: usize,
    keep: &BTreeSet<(String, String)>,
) -> BTreeSet<String> {
    let mine: Vec<&Unit> = units
        .iter()
        .filter(|u| u.package == package && u.kind == TargetKind::Library)
        .collect();
    let mut needed: BTreeSet<String> = BTreeSet::new();
    // An excepted item keeps what its signature names, not its namesakes.
    let mut seeds: Vec<String> = Vec::new();
    for unit in units {
        let other = if unit.package == package {
            unit.kind != TargetKind::Library
        } else {
            depends(packages, unit.package, package)
        };
        if other {
            needed.extend(unit.uses.iter().cloned());
            needed.extend(unit.documented.iter().cloned());
        }
    }
    for unit in &mine {
        // Documentation tests of the library itself are crates of their own.
        needed.extend(unit.documented.iter().cloned());
        needed.extend(unit.parsed.macro_names.iter().cloned());
        let kept = |name: &str| keep.contains(&(unit.file.clone(), name.to_string()));
        for item in unit.parsed.items.iter().filter(|i| kept(&i.name)) {
            seeds.extend(item.sig.iter().cloned());
        }
        for (owner, names) in &unit.parsed.assoc {
            if kept(owner) {
                seeds.extend(names.iter().cloned());
            }
        }
        for (original, offered, _) in &unit.parsed.reexports {
            if kept(offered) {
                seeds.push(original.clone());
            }
        }
    }
    needed.extend(seeds);
    loop {
        let before = needed.len();
        for unit in &mine {
            let mut more: Vec<&String> = Vec::new();
            for item in &unit.parsed.items {
                if needed.contains(&item.name) {
                    more.extend(&item.sig);
                }
            }
            for (owner, names) in &unit.parsed.assoc {
                if needed.contains(owner) {
                    more.extend(names);
                }
            }
            for (original, offered, _) in &unit.parsed.reexports {
                if needed.contains(offered) {
                    more.push(original);
                }
            }
            needed.extend(more.into_iter().cloned());
        }
        if needed.len() == before {
            return needed;
        }
    }
}

/// (file, line, what, name) for every item that could be narrower.
fn unused_items(
    packages: &[Package],
    units: &[Unit],
    keep: &BTreeSet<(String, String)>,
) -> BTreeSet<(String, usize, &'static str, String)> {
    let mut found = BTreeSet::new();
    for package in 0..packages.len() {
        let needed = needed(packages, units, package, keep);
        for unit in units.iter().filter(|u| u.package == package) {
            // A program offers nothing to anyone; a test's items are its own.
            let offers = match unit.kind {
                TargetKind::Library => Some(&needed),
                TargetKind::Program => None,
                TargetKind::Test => continue,
            };
            let used = |name: &str| offers.is_some_and(|set| set.contains(name));
            for item in &unit.parsed.items {
                if !used(&item.name) && !(offers.is_none() && item.name == "main") {
                    found.insert((unit.file.clone(), item.line, item.kind, item.name.clone()));
                }
            }
            for (_, offered, line) in &unit.parsed.reexports {
                if !used(offered) {
                    found.insert((unit.file.clone(), *line, "use", offered.clone()));
                }
            }
        }
    }
    found
}

fn analyze(
    packages: &[Package],
    files: &BTreeMap<String, String>,
    keep: &BTreeMap<String, String>,
) -> Vec<String> {
    let mut units = Vec::new();
    for (at, package) in packages.iter().enumerate() {
        for (root, kind) in &package.roots {
            walk(at, root, *kind, files, &mut units);
        }
    }
    let mut problems = Vec::new();
    let mut kept = BTreeSet::new();
    for (key, reason) in keep {
        if reason.trim().is_empty() {
            problems.push(format!("{KEEP_FILE}: `{key}` has no reason"));
        }
        let (file, name) = key.rsplit_once(':').unwrap_or((key, ""));
        kept.insert((file.to_string(), name.to_string()));
    }
    // What would be reported with no exceptions, to notice exceptions that are stale.
    let without = unused_items(packages, &units, &BTreeSet::new());
    for (file, name) in &kept {
        if !without.iter().any(|(f, _, _, n)| f == file && n == name) {
            problems.push(format!(
                "{KEEP_FILE}: `{file}:{name}` is not needed; remove the line"
            ));
        }
    }
    for (file, line, kind, name) in unused_items(packages, &units, &kept) {
        if !kept.contains(&(file.clone(), name.clone())) {
            problems.push(format!(
                "{file}:{line}: `pub {kind} {name}` is used by no other crate; make it pub(crate) or private, or remove it"
            ));
        }
    }
    let reached: BTreeSet<&str> = units.iter().map(|u| u.file.as_str()).collect();
    for file in files.keys() {
        if file.ends_with(".rs") && !reached.contains(file.as_str()) {
            problems.push(format!("{file}: no `mod` line leads to this file"));
        }
    }
    problems
}

/// The package one manifest describes, or `None` for a manifest without one.
fn package(
    dir: &str,
    manifest: &str,
    files: &BTreeMap<String, String>,
) -> Result<Option<Package>, String> {
    let table: toml::Table = manifest
        .parse()
        .map_err(|e| format!("{dir}/Cargo.toml: {e}"))?;
    let Some(name) = table
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(toml::Value::as_str)
    else {
        return Ok(None);
    };
    let mut deps = BTreeSet::new();
    let targets = table.get("target").and_then(toml::Value::as_table);
    let sections = std::iter::once(&table).chain(
        targets
            .into_iter()
            .flat_map(|t| t.values())
            .filter_map(toml::Value::as_table),
    );
    for section in sections {
        for key in ["dependencies", "dev-dependencies", "build-dependencies"] {
            let listed = section.get(key).and_then(toml::Value::as_table);
            for (alias, entry) in listed.into_iter().flatten() {
                let renamed = entry.get("package").and_then(toml::Value::as_str);
                deps.insert(renamed.unwrap_or(alias).to_string());
            }
        }
    }
    let mut roots = Vec::new();
    let mut add = |path: String, kind| {
        let path = normal(&path);
        if files.contains_key(&path) && !roots.iter().any(|(p, _)| *p == path) {
            roots.push((path, kind));
        }
    };
    let declared = |key: &str| -> Vec<String> {
        let value = table.get(key);
        let many = value.and_then(toml::Value::as_array).into_iter().flatten();
        value
            .into_iter()
            .chain(many)
            .filter_map(|t| t.get("path")?.as_str().map(str::to_string))
            .collect()
    };
    for (key, kind) in [
        ("lib", TargetKind::Library),
        ("bin", TargetKind::Program),
        ("test", TargetKind::Test),
        ("example", TargetKind::Test),
        ("bench", TargetKind::Test),
    ] {
        for path in declared(key) {
            add(format!("{dir}/{path}"), kind);
        }
    }
    add(format!("{dir}/src/lib.rs"), TargetKind::Library);
    add(format!("{dir}/src/main.rs"), TargetKind::Program);
    add(format!("{dir}/build.rs"), TargetKind::Program);
    for file in files.keys() {
        let Some(rest) = file.strip_prefix(&format!("{dir}/")) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        match parts.as_slice() {
            ["src", "bin", _] | ["src", "bin", _, "main.rs"] => {
                add(file.clone(), TargetKind::Program);
            }
            ["tests" | "examples" | "benches", _]
            | ["tests" | "examples" | "benches", _, "main.rs"] => {
                add(file.clone(), TargetKind::Test);
            }
            _ => {}
        }
    }
    Ok(Some(Package {
        name: name.to_string(),
        deps,
        roots,
    }))
}

/// Every Rust file and manifest below `dir`, by its path from the root. A folder that cannot
/// be read stops the check: with a part of the tree missing, what only that part uses would
/// be reported as used by nobody. A missing `dir` holds none; `run` judges the whole.
fn gather(root: &Path, dir: &str, files: &mut BTreeMap<String, String>) -> Result<(), Vec<String>> {
    for entry in look::folder_if_there(&root.join(dir))? {
        let path = format!("{dir}/{}", entry.name);
        if entry.is_dir {
            if entry.name != "target" && !entry.name.starts_with('.') {
                gather(root, &path, files)?;
            }
        } else if entry.name.ends_with(".rs") || entry.name == "Cargo.toml" {
            files.insert(path, look::text(&entry.path)?);
        }
    }
    Ok(())
}

fn keep_list(root: &Path) -> Result<BTreeMap<String, String>, Vec<String>> {
    // With no file there are no exceptions.
    let Some(text) = look::text_if_there(&root.join(KEEP_FILE))? else {
        return Ok(BTreeMap::new());
    };
    let table: toml::Table = text
        .parse()
        .map_err(|e| vec![format!("{KEEP_FILE}: {e}")])?;
    let listed = table.get("keep").and_then(toml::Value::as_table);
    Ok(listed
        .into_iter()
        .flatten()
        .map(|(key, reason)| (key.clone(), reason.as_str().unwrap_or("").to_string()))
        .collect())
}

/// The check over one tree: its files by path, manifests among them.
fn check(files: &BTreeMap<String, String>, keep: &BTreeMap<String, String>) -> Check {
    // `models/` belongs to the package whose manifest names its files.
    let mut packages = Vec::new();
    for (path, text) in files {
        if let Some(dir) = path.strip_suffix("/Cargo.toml") {
            packages.extend(package(dir, text, files).map_err(|e| vec![e])?);
        }
    }
    let problems = analyze(&packages, files, keep);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

pub(crate) fn run(root: &Path) -> Check {
    let mut files = BTreeMap::new();
    // A tree need not have test crates or models; one without crates fails below.
    for dir in ["crates", "tests", "models"] {
        gather(root, dir, &mut files)?;
    }
    for (ending, what) in [(".rs", "Rust file"), ("/Cargo.toml", "crate")] {
        // The test crates and models would hide an empty or missing `crates`.
        let found = files
            .keys()
            .filter(|f| f.starts_with("crates/") && f.ends_with(ending))
            .collect();
        look::not_empty::<&String>(found, &root.join("crates"), what)?;
    }
    check(&files, &keep_list(root)?)
}

#[cfg(test)]
mod tests;
