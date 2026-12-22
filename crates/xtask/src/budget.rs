//! The complexity budget (spec 09 section 2.16, B34): for each crate, non-test
//! lines, decision points, public items and the longest function, measured and
//! held to `budget.toml`. `--update` rewrites the file from the tree.

use crate::source::{production_code, test_files};
use crate::{Check, look, rust_files};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Measure {
    pub lines: i64,
    pub branches: i64,
    pub public: i64,
    pub longest_fn: i64,
}

const BRANCH_WORDS: [&str; 4] = ["if ", "match ", "while ", "for "];
const PUBLIC_WORDS: [&str; 8] = [
    "pub fn ",
    "pub struct ",
    "pub enum ",
    "pub trait ",
    "pub const ",
    "pub type ",
    "pub mod ",
    "pub static ",
];

pub(crate) fn measure_text(text: &str) -> Measure {
    let mut m = Measure::default();
    let mut depth: i64 = 0;
    let mut open_fn: Option<(i64, i64)> = None;
    for line in production_code(text).lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        m.lines += 1;
        for word in BRANCH_WORDS {
            if trimmed.starts_with(word) || trimmed.contains(&format!(" {word}")) {
                m.branches += 1;
            }
        }
        m.branches += trimmed.matches("&&").count() as i64 + trimmed.matches("||").count() as i64;
        if PUBLIC_WORDS.iter().any(|w| trimmed.starts_with(w)) {
            m.public += 1;
        }
        if open_fn.is_none()
            && (trimmed.starts_with("fn ") || trimmed.contains(" fn "))
            && !trimmed.ends_with(';')
        {
            open_fn = Some((depth, 0));
        }
        depth += trimmed.matches('{').count() as i64 - trimmed.matches('}').count() as i64;
        if let Some((start, length)) = open_fn {
            let length = length + 1;
            if depth <= start && trimmed.contains('}') {
                m.longest_fn = m.longest_fn.max(length);
                open_fn = None;
            } else {
                open_fn = Some((start, length));
            }
        }
    }
    m
}

fn measure_crate(dir: &Path, tests: &BTreeSet<PathBuf>) -> Result<Measure, Vec<String>> {
    let mut total = Measure::default();
    for file in rust_files(&dir.join("src"))? {
        if tests.contains(&file) {
            continue;
        }
        let one = measure_text(&look::text(&file)?);
        total.lines += one.lines;
        total.branches += one.branches;
        total.public += one.public;
        total.longest_fn = total.longest_fn.max(one.longest_fn);
    }
    Ok(total)
}

pub(crate) fn measure_all(root: &Path) -> Result<BTreeMap<String, Measure>, Vec<String>> {
    let mut all = BTreeMap::new();
    let crates = root.join("crates");
    let mut dirs = Vec::new();
    for entry in look::folder(&crates)? {
        if entry.is_dir && look::is_file(&entry.path.join("Cargo.toml"))? {
            dirs.push(entry.path);
        }
    }
    let dirs = look::not_empty(dirs, &crates, "crate")?;
    let tests = test_files(root)?;
    for dir in dirs {
        let name = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        all.insert(name, measure_crate(&dir, &tests)?);
    }
    Ok(all)
}

pub(crate) fn run(root: &Path, update: bool) -> Check {
    let measured = measure_all(root)?;
    let path = root.join("budget.toml");
    // Only `--update` may start without the file.
    let text = if update {
        look::text_if_there(&path)?.unwrap_or_default()
    } else {
        look::text(&path)?
    };
    let old: toml::Table = text
        .parse()
        .map_err(|e| vec![format!("{}: {e}", path.display())])?;
    let fast = old
        .get("fast_check_seconds")
        .and_then(toml::Value::as_integer)
        .unwrap_or(90);
    let longest = old
        .get("longest_function_lines")
        .and_then(toml::Value::as_integer)
        .unwrap_or(120);
    if update {
        let mut text = String::from(
            "# The complexity budget (spec 09 section 2.16). `./check` fails when a crate\n\
             # passes its line here. Raise a number only in the change that needs it, with a\n\
             # reason in the change; `cargo run -p xtask -- budget --update` rewrites the\n\
             # file from the tree, which is how a number goes down.\n",
        );
        let _ = writeln!(
            text,
            "fast_check_seconds = {fast}\nlongest_function_lines = {longest}\n"
        );
        for (name, m) in &measured {
            let _ = writeln!(
                text,
                "[crates.{name}]\nlines = {}\nbranches = {}\npublic = {}\n",
                m.lines, m.branches, m.public
            );
        }
        return fs::write(&path, text).map_err(|e| vec![format!("budget.toml: {e}")]);
    }
    let mut problems = Vec::new();
    let empty = toml::Table::new();
    let crates = old
        .get("crates")
        .and_then(toml::Value::as_table)
        .unwrap_or(&empty);
    for (name, m) in &measured {
        let Some(limit) = crates.get(name).and_then(toml::Value::as_table) else {
            problems.push(format!("crate `{name}` has no budget in budget.toml"));
            continue;
        };
        let get = |key: &str| {
            limit
                .get(key)
                .and_then(toml::Value::as_integer)
                .unwrap_or(0)
        };
        for (what, now, max) in [
            ("lines", m.lines, get("lines")),
            ("branches", m.branches, get("branches")),
            ("public items", m.public, get("public")),
        ] {
            if now > max {
                problems.push(format!("crate `{name}`: {now} {what}, budget {max}"));
            }
        }
        if m.longest_fn > longest {
            problems.push(format!(
                "crate `{name}`: a function of {} lines; the limit is {longest}",
                m.longest_fn
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_lines_branches_and_public_items() {
        let m = measure_text(
            "pub fn a(x: u8) -> u8 {\n    if x > 1 && x < 9 {\n        return 2;\n    }\n    x\n}\n// note\n",
        );
        assert_eq!(
            m,
            Measure {
                lines: 6,
                branches: 2,
                public: 1,
                longest_fn: 6
            }
        );
    }

    #[test]
    fn a_test_item_in_the_middle_does_not_end_the_count() {
        let m = measure_text("#[cfg(test)]\nfn t() {\n    if a {}\n}\npub fn b() {}\n");
        assert_eq!((m.lines, m.branches, m.public), (1, 0, 1));
    }

    #[test]
    fn a_test_module_file_is_not_counted() {
        let root = std::env::temp_dir().join(format!("xtask-budget-{}", std::process::id()));
        let src = root.join("crates/a/src");
        fs::create_dir_all(&src).unwrap();
        fs::write(root.join("crates/a/Cargo.toml"), "").unwrap();
        fs::write(
            src.join("lib.rs"),
            "#[cfg(test)]\nmod helpers;\npub fn a() {}\n",
        )
        .unwrap();
        fs::write(src.join("helpers.rs"), "pub fn h() {\n    if x {}\n}\n").unwrap();
        let measured = measure_all(&root);
        fs::remove_dir_all(&root).unwrap();
        let m = measured.unwrap()["a"];
        assert_eq!((m.lines, m.branches, m.public), (1, 0, 1));
    }

    #[test]
    fn the_test_module_is_not_counted() {
        let m =
            measure_text("fn a() {}\n#[cfg(test)]\nmod tests {\n    fn b() { if true {} }\n}\n");
        assert_eq!(m.lines, 1);
        assert_eq!(m.branches, 0);
    }
}
