//! Structural rules with fixtures (spec 09 section 2.4). A rule is a file in
//! `rules/structure/`. It names the folders it reads, the text it refuses and
//! two fixtures: one it must flag and one it must accept. A rule without both
//! does not load.

use crate::{Check, production_code, read, rust_files};
use std::fs;
use std::path::Path;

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
    let mut entries: Vec<_> = fs::read_dir(&dir)
        .map_err(|e| vec![format!("{}: {e}", dir.display())])?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    entries.sort();
    for path in entries {
        let text = read(&path)?;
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
        let (Ok(bad_text), Ok(good_text)) = (fs::read_to_string(&bad), fs::read_to_string(&good))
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
            for file in files_under(&root.join(folder), &rule.files) {
                let shown = file
                    .to_string_lossy()
                    .replace('\\', "/")
                    .trim_start_matches("./")
                    .to_string();
                if rule.allow_files.iter().any(|a| shown.ends_with(a.as_str())) {
                    continue;
                }
                for hit in hits(&rule, &read(&file)?) {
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

fn files_under(dir: &Path, extensions: &[String]) -> Vec<std::path::PathBuf> {
    if extensions.is_empty() {
        return rust_files(dir);
    }
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        let Ok(entries) = fs::read_dir(&next) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            if path.is_dir() {
                if name != "node_modules" && name != "dist" {
                    stack.push(path);
                }
            } else if extensions.iter().any(|e| name.ends_with(e.as_str())) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}
