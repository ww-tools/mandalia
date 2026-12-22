//! Structural rules with fixtures (spec 09 section 2.4). A rule is a file in
//! `rules/structure/`. It names the folders it reads, the text it refuses and
//! two fixtures: one it must flag and one it must accept. A rule without both
//! does not load.

use crate::source::{production_code, test_files};
use crate::{Check, look, rust_files};
use std::path::{Path, PathBuf};

struct Rule {
    id: String,
    paths: Vec<String>,
    files: Vec<String>,
    forbid: Vec<String>,
    unless_line_has: Vec<String>,
    allow_files: Vec<String>,
}

fn list(table: &toml::Table, key: &str) -> Vec<String> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// The lines of one text a rule refuses.
fn hits(rule: &Rule, text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (number, line) in production_code(text).lines().enumerate() {
        if rule
            .unless_line_has
            .iter()
            .any(|ok| line.contains(ok.as_str()))
        {
            continue;
        }
        for word in &rule.forbid {
            if line.contains(word.as_str()) {
                found.push(format!("line {}: `{word}`", number + 1));
            }
        }
    }
    found
}

pub(crate) fn run(root: &Path) -> Check {
    let dir = root.join("rules/structure");
    let mut problems = Vec::new();
    let tests = test_files(root)?;
    let mut entries: Vec<_> = look::folder(&dir)?.into_iter().map(|e| e.path).collect();
    entries.retain(|p| look::ends_in(p, "toml"));
    for path in look::not_empty(entries, &dir, "rule")? {
        let text = look::text(&path)?;
        let table: toml::Table = text
            .parse()
            .map_err(|e| vec![format!("{}: {e}", path.display())])?;
        let id = table
            .get("id")
            .and_then(toml::Value::as_str)
            .unwrap_or("")
            .to_string();
        let rule = Rule {
            id: id.clone(),
            paths: list(&table, "paths"),
            files: list(&table, "extensions"),
            forbid: list(&table, "forbid"),
            unless_line_has: list(&table, "unless_line_has"),
            allow_files: list(&table, "allow_files"),
        };
        if rule.id.is_empty() || rule.forbid.is_empty() || rule.paths.is_empty() {
            problems.push(format!(
                "{}: a rule needs an id, paths and forbid",
                path.display()
            ));
            continue;
        }
        let bad = dir.join(format!("fixtures/{id}.bad.txt"));
        let good = dir.join(format!("fixtures/{id}.good.txt"));
        let (Some(bad_text), Some(good_text)) =
            (look::text_if_there(&bad)?, look::text_if_there(&good)?)
        else {
            problems.push(format!("rule `{id}` does not load: it needs fixtures/{id}.bad.txt and fixtures/{id}.good.txt"));
            continue;
        };
        if hits(&rule, &bad_text).is_empty() {
            problems.push(format!("rule `{id}` does not flag its own failing fixture"));
        }
        if !hits(&rule, &good_text).is_empty() {
            problems.push(format!("rule `{id}` flags its own passing fixture"));
        }
        for folder in &rule.paths {
            for file in files_under(&root.join(folder), &rule.files)? {
                let shown = file
                    .to_string_lossy()
                    .replace('\\', "/")
                    .trim_start_matches("./")
                    .to_string();
                if tests.contains(&file)
                    || rule.allow_files.iter().any(|a| shown.ends_with(a.as_str()))
                {
                    continue;
                }
                for hit in hits(&rule, &look::text(&file)?) {
                    problems.push(format!("rule `{id}`: {shown} {hit}"));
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

/// The files a rule reads below one of its folders. None at all is a failure.
fn files_under(dir: &Path, extensions: &[String]) -> Result<Vec<PathBuf>, Vec<String>> {
    if extensions.is_empty() {
        return rust_files(dir);
    }
    let mut found = look::files_below(dir, &|d| d.name != "node_modules" && d.name != "dist")?;
    found.retain(|file| {
        let name = file.to_string_lossy();
        extensions.iter().any(|e| name.ends_with(e.as_str()))
    });
    look::not_empty(found, dir, "file the rule reads")
}
