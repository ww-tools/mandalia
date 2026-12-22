//! A release names a checked copy of every program it has a person install: a
//! provider file with a row that lacks the size or the checksum is refused.

use std::path::Path;
use toml::{Table, Value};

pub(crate) fn run(root: &Path) -> crate::Check {
    let folder = root.join("crates/providers/data");
    let entries = crate::look::folder(&folder)?;
    let mut problems = Vec::new();
    for entry in crate::look::not_empty(entries, &folder, "provider file")? {
        problems.extend(unchecked(&entry.name, &crate::look::text(&entry.path)?));
    }
    problems.sort();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

fn unchecked(file: &str, text: &str) -> Vec<String> {
    let Ok(table) = text.parse::<Table>() else {
        return vec![format!("{file}: not a TOML file")];
    };
    let rows = table
        .get("program")
        .and_then(|p| p.get("platform"))
        .and_then(Value::as_array);
    rows.into_iter()
        .flatten()
        .flat_map(|row| {
            let id = row.get("id").and_then(Value::as_str).unwrap_or("?");
            ["size", "sha256"]
                .into_iter()
                .filter(|key| row.get(key).is_none())
                .map(move |key| {
                    format!("{file}: the program's copy for {id} has no {key}; run `sh build/refresh.sh program`")
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_release_refuses_a_program_row_without_its_size_and_checksum() {
        let row = "[program]\n[[program.platform]]\nid = \"linux-x64\"\n";
        let found = unchecked("a.toml", row);
        assert_eq!(found.len(), 2, "{found:?}");
        let whole = format!("{row}size = 1\nsha256 = \"ab\"\n");
        assert!(unchecked("a.toml", &whole).is_empty());
        assert!(unchecked("b.toml", "adapter = \"local\"\n").is_empty());
    }
}
