//! The inventory of agent-facing text and its byte budgets (spec 09 section 4).
//! `xtask agent-text` fails when a text is over its budget or has none, or when
//! `docs/agent-text.md` does not list what is there; `--write` rewrites it.
//!
//! An instruction file is one of the usual names, in any letter case, or any
//! prose under a `.claude` or `.cursor` folder. In `crates/agents` every file
//! that is not code, a role or an example result is prompt text, whatever its
//! ending.
//!
//! The texts, and where each one's budget is written (in one place only):
//! - a role's brief, `crates/agents/briefs/<role>.md`: `brief_budget_bytes` in
//!   the role's file;
//! - any other prompt file in `crates/agents`, an instruction file (`CLAUDE.md`,
//!   `AGENTS.md`) at any level, and the notes a project manifest in `examples/`
//!   adds to briefs: a line `budget: N bytes` in the file, in a comment;
//! - a `brief` written inside such a manifest: the same line in the manifest.
//!
//! It cannot see prompt text written as a string inside Rust code, or text a
//! runtime adds, nor a file outside the places above that code reads into a
//! prompt. A brief's text belongs in a file.

use crate::{Check, read};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

const INVENTORY: &str = "docs/agent-text.md";
const INSTRUCTION_FILES: [&str; 8] = [
    "claude.md",
    "claude.local.md",
    "agents.md",
    "gemini.md",
    "skill.md",
    "copilot-instructions.md",
    ".cursorrules",
    ".windsurfrules",
];
const TOOL_FOLDERS: [&str; 2] = [".claude", ".cursor"];
const PROSE_ENDINGS: [&str; 3] = [".md", ".mdc", ".txt"];
const NOT_OURS: [&str; 4] = [".git", "node_modules", "target", "dist"];

struct Text {
    path: String,
    what: String,
    bytes: usize,
    budget: Option<usize>,
}

/// Every file under `dir`, as paths from the root.
fn walk(root: &Path, dir: &str, found: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = if dir.is_empty() {
            name.clone()
        } else {
            format!("{dir}/{name}")
        };
        if entry.path().is_dir() {
            // Worktrees are whole copies of a tree, each checked where it is.
            if !NOT_OURS.contains(&name.as_str()) && path != ".claude/worktrees" {
                walk(root, &path, found);
            }
        } else {
            found.push(path);
        }
    }
}

/// The text with one kind of line ending, so a size does not depend on the checkout.
fn normalized(path: &Path) -> Result<String, Vec<String>> {
    Ok(read(path)?.replace("\r\n", "\n"))
}

/// The numbers in the `budget: N bytes` lines that are written as comments.
fn markers(text: &str) -> impl Iterator<Item = usize> {
    text.lines().filter_map(|line| {
        let line = line.trim();
        let comment = line
            .strip_prefix("<!--")
            .or_else(|| line.strip_prefix('#'))?;
        let rest = comment.trim_start().strip_prefix("budget:")?;
        let mut words = rest.split_whitespace();
        let number = words.next()?.parse().ok()?;
        (words.next() == Some("bytes")).then_some(number)
    })
}

/// The one budget a file states. Two would let a later one hide the first.
fn marker(path: &str, text: &str) -> Result<Option<usize>, Vec<String>> {
    let mut found = markers(text);
    let first = found.next();
    if found.next().is_some() {
        return Err(vec![format!("{path}: more than one budget line")]);
    }
    Ok(first)
}

fn role_budget(root: &Path, role: &str) -> Result<Option<usize>, Vec<String>> {
    let path = root.join(format!("crates/agents/roles/{role}.toml"));
    if !path.is_file() {
        return Ok(None);
    }
    let table: toml::Table = read(&path)?
        .parse()
        .map_err(|e| vec![format!("{}: {e}", path.display())])?;
    Ok(table
        .get("brief_budget_bytes")
        .and_then(toml::Value::as_integer)
        .and_then(|n| usize::try_from(n).ok()))
}

fn marked(root: &Path, path: &str, what: &str) -> Result<Text, Vec<String>> {
    let text = normalized(&root.join(path))?;
    Ok(Text {
        path: path.to_string(),
        what: what.to_string(),
        bytes: text.len(),
        budget: marker(path, &text)?,
    })
}

/// The `brief` strings anywhere in a manifest.
fn inline_briefs(value: &toml::Value, found: &mut Vec<usize>) {
    match value {
        toml::Value::Table(table) => {
            for (key, value) in table {
                match value.as_str() {
                    Some(text) if key == "brief" => found.push(text.len()),
                    Some(_) | None => inline_briefs(value, found),
                }
            }
        }
        toml::Value::Array(items) => {
            for item in items {
                inline_briefs(item, found);
            }
        }
        toml::Value::String(_)
        | toml::Value::Integer(_)
        | toml::Value::Float(_)
        | toml::Value::Boolean(_)
        | toml::Value::Datetime(_) => {}
    }
}

/// What one example project adds to the briefs.
fn manifest_texts(root: &Path, path: &str, texts: &mut Vec<Text>) -> Result<(), Vec<String>> {
    let source = normalized(&root.join(path))?;
    let table: toml::Table = source.parse().map_err(|e| vec![format!("{path}: {e}")])?;
    let project = path.trim_end_matches("project.toml").trim_end_matches('/');
    let project = project.trim_end_matches(".mandalia").trim_end_matches('/');
    if let Some(notes) = table
        .get("brief")
        .and_then(|b| b.get("notes"))
        .and_then(toml::Value::as_str)
    {
        texts.push(marked(
            root,
            format!("{project}/{notes}").trim_start_matches('/'),
            "project notes added to briefs",
        )?);
    }
    let mut inline = Vec::new();
    inline_briefs(&toml::Value::Table(table), &mut inline);
    for (number, bytes) in inline.into_iter().enumerate() {
        texts.push(Text {
            path: path.to_string(),
            what: format!("step brief {} written in the manifest", number + 1),
            bytes,
            budget: marker(path, &source)?,
        });
    }
    Ok(())
}

fn instruction_file(path: &str) -> bool {
    let lower = path.to_lowercase();
    let (folders, name) = lower.rsplit_once('/').unwrap_or(("", &lower));
    INSTRUCTION_FILES.contains(&name)
        || folders.split('/').any(|f| TOOL_FOLDERS.contains(&f))
            && PROSE_ENDINGS.iter().any(|e| name.ends_with(e))
}

/// Whether a file of the agents crate is one an agent is given.
fn prompt_file(path: &str) -> bool {
    let Some(inside) = path.strip_prefix("crates/agents/") else {
        return false;
    };
    let code = inside.ends_with(".rs") || inside == "Cargo.toml";
    let role = inside.starts_with("roles/") && inside.ends_with(".toml");
    let example = inside.starts_with("examples/") && inside.ends_with(".json");
    !(code || role || example)
}

/// The role whose brief this file is: `briefs/<role>.md` and no other name.
fn brief_of(path: &str) -> Option<&str> {
    let role = path
        .strip_prefix("crates/agents/briefs/")?
        .strip_suffix(".md")?;
    (!role.contains(['.', '/'])).then_some(role)
}

/// An example project's manifest, or a project's own.
fn manifest(path: &str) -> bool {
    path.ends_with(".mandalia/project.toml")
        || path.starts_with("examples/") && path.ends_with("/project.toml")
}

fn collect(root: &Path) -> Result<Vec<Text>, Vec<String>> {
    let mut files = Vec::new();
    walk(root, "", &mut files);
    files.sort();
    let mut texts = Vec::new();
    for path in &files {
        if instruction_file(path) {
            texts.push(marked(root, path, "instruction file")?);
        } else if let Some(role) = brief_of(path) {
            let text = normalized(&root.join(path))?;
            texts.push(Text {
                path: path.clone(),
                what: format!("brief template of the {role} role"),
                bytes: text.len(),
                budget: role_budget(root, role)?,
            });
        } else if prompt_file(path) {
            texts.push(marked(root, path, "prompt text")?);
        } else if manifest(path) {
            manifest_texts(root, path, &mut texts)?;
        }
    }
    texts.sort_by(|a, b| (&a.path, &a.what).cmp(&(&b.path, &b.what)));
    Ok(texts)
}

fn inventory(texts: &[Text]) -> String {
    let mut out = String::from(
        "# Agent-facing text\n\n\
         Generated by `cargo run -p xtask -- agent-text --write`; do not edit. Every text an agent is\n\
         given from this repository, with its size and the most it may weigh. A budget is written where\n\
         the text lives: a role's file for its brief, a `budget: N bytes` comment line otherwise.\n\n\
         | File | What | Bytes | Budget |\n|---|---|---:|---:|\n",
    );
    for text in texts {
        let budget = text
            .budget
            .map_or_else(|| "none".to_string(), |b| b.to_string());
        let _ = writeln!(
            out,
            "| {} | {} | {} | {budget} |",
            text.path, text.what, text.bytes
        );
    }
    out
}

pub(crate) fn run(root: &Path, write: bool) -> Check {
    let texts = collect(root)?;
    let mut problems = Vec::new();
    for text in &texts {
        match text.budget {
            None => problems.push(format!("{}: {} has no byte budget", text.path, text.what)),
            Some(budget) if text.bytes > budget => problems.push(format!(
                "{}: {} is {} bytes, over its budget of {budget}",
                text.path, text.what, text.bytes
            )),
            Some(_) => {}
        }
    }
    let wanted = inventory(&texts);
    let path = root.join(INVENTORY);
    if write {
        fs::write(&path, &wanted).map_err(|e| vec![format!("{INVENTORY}: {e}")])?;
    } else if normalized(&path).unwrap_or_default() != wanted {
        problems.push(format!(
            "{INVENTORY} is not what the tree holds; run `cargo run -p xtask -- agent-text --write`"
        ));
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
    use std::path::PathBuf;

    /// A scratch tree that is removed when the test ends.
    struct Tree(PathBuf);

    impl Tree {
        fn new(name: &str) -> Tree {
            let dir =
                std::env::temp_dir().join(format!("agent-text-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("docs")).unwrap();
            let tree = Tree(dir);
            tree.set(
                "crates/agents/roles/review.toml",
                "brief_budget_bytes = 20\n",
            );
            tree.set("crates/agents/briefs/review.md", "Check the change.\n");
            tree
        }

        fn set(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn problems(&self) -> String {
            run(&self.0, false).err().unwrap_or_default().join("\n")
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_text_over_its_budget_fails() {
        let tree = Tree::new("over");
        assert_eq!(run(&tree.0, true), Ok(()));
        assert_eq!(tree.problems(), "");
        tree.set(
            "crates/agents/briefs/review.md",
            "Check the whole change.\n",
        );
        assert!(
            tree.problems()
                .contains("is 24 bytes, over its budget of 20")
        );
    }

    #[test]
    fn a_text_that_is_not_listed_fails() {
        let tree = Tree::new("unlisted");
        assert_eq!(run(&tree.0, true), Ok(()));
        tree.set(
            "deep/er/AGENTS.md",
            "<!-- budget: 100 bytes -->\nBe brief.\n",
        );
        assert!(tree.problems().contains("is not what the tree holds"));
        assert_eq!(run(&tree.0, true), Ok(()));
        let list = fs::read_to_string(tree.0.join(INVENTORY)).unwrap();
        assert!(
            list.contains("| deep/er/AGENTS.md | instruction file | 37 | 100 |"),
            "{list}"
        );
    }

    #[test]
    fn a_stale_inventory_fails() {
        let tree = Tree::new("stale");
        assert!(tree.problems().contains("is not what the tree holds"));
        assert_eq!(run(&tree.0, true), Ok(()));
        tree.set("crates/agents/briefs/review.md", "Check the change!!\n");
        assert!(tree.problems().contains("is not what the tree holds"));
    }

    #[test]
    fn a_text_without_a_budget_fails() {
        let tree = Tree::new("none");
        tree.set("CLAUDE.md", "No number here.\n");
        tree.set("crates/agents/briefs/extra.md", "A brief without a role.\n");
        tree.set("crates/agents/prompts/nudge.txt", "Go on.\n");
        let _ = run(&tree.0, true);
        let problems = tree.problems();
        for file in ["CLAUDE.md", "briefs/extra.md", "prompts/nudge.txt"] {
            assert!(problems.contains(file), "{file}: {problems}");
        }
        assert_eq!(problems.lines().count(), 3, "{problems}");
    }

    #[test]
    fn a_projects_brief_additions_are_held_to_their_budget() {
        let tree = Tree::new("project");
        tree.set(
            "examples/a/.mandalia/project.toml",
            "# budget: 5 bytes\n[brief]\nnotes = \"notes.md\"\n[[pipeline]]\nbrief = \"Read it all\"\n",
        );
        tree.set(
            "examples/a/notes.md",
            "<!-- budget: 10 bytes -->\nUse tabs.\n",
        );
        let _ = run(&tree.0, true);
        let problems = tree.problems();
        assert!(
            problems.contains("examples/a/notes.md: project notes"),
            "{problems}"
        );
        assert!(problems.contains("step brief 1"), "{problems}");
    }

    #[test]
    fn an_instruction_file_is_found_whatever_its_name_is_spelled_or_where_it_sits() {
        let tree = Tree::new("names");
        let files = [
            "Claude.md",
            "sub/agents.MD",
            "GEMINI.md",
            ".cursorrules",
            ".github/copilot-instructions.md",
            ".claude/commands/go.md",
            "tools/SKILL.md",
            "crates/agents/prompts/nudge",
            "crates/agents/prompts/NUDGE.TXT",
            "crates/agents/src/extra.yaml",
        ];
        for file in files {
            tree.set(file, "Do it.\n");
        }
        tree.set("crates/agents/Cargo.toml", "[package]\n");
        tree.set("crates/agents/src/lib.rs", "\n");
        tree.set("crates/agents/examples/review.json", "{}\n");
        tree.set(".claude/worktrees/copy/CLAUDE.md", "A copy of the tree.\n");
        let _ = run(&tree.0, true);
        let problems = tree.problems();
        for file in files {
            assert!(
                problems.contains(&format!("{file}: ")),
                "{file}: {problems}"
            );
        }
        assert_eq!(problems.lines().count(), files.len(), "{problems}");
    }

    #[test]
    fn a_second_brief_file_does_not_borrow_the_roles_budget() {
        let tree = Tree::new("second");
        tree.set("crates/agents/briefs/review.more.md", "Also this.\n");
        let _ = run(&tree.0, true);
        assert!(
            tree.problems()
                .contains("review.more.md: prompt text has no byte budget"),
            "{}",
            tree.problems()
        );
    }

    #[test]
    fn a_budget_is_written_once() {
        let tree = Tree::new("twice");
        tree.set(
            "CLAUDE.md",
            "<!-- budget: 900 bytes -->\nWrite it so:\n<!-- budget: 9999 bytes -->\n",
        );
        let _ = run(&tree.0, true);
        assert!(
            tree.problems()
                .contains("CLAUDE.md: more than one budget line"),
            "{}",
            tree.problems()
        );
    }

    #[test]
    fn a_projects_own_manifest_is_read_wherever_it_is() {
        let tree = Tree::new("own");
        tree.set(
            ".mandalia/project.toml",
            "[[pipeline]]\nbrief = \"Read it all\"\n",
        );
        let _ = run(&tree.0, true);
        assert!(
            tree.problems().contains("step brief 1"),
            "{}",
            tree.problems()
        );
    }

    #[test]
    fn line_endings_change_neither_a_size_nor_the_list() {
        let tree = Tree::new("crlf");
        assert_eq!(run(&tree.0, true), Ok(()));
        let list = fs::read_to_string(tree.0.join(INVENTORY)).unwrap();
        tree.set("docs/agent-text.md", &list.replace('\n', "\r\n"));
        tree.set("crates/agents/briefs/review.md", "Check the change.\r\n");
        assert_eq!(tree.problems(), "");
    }

    #[test]
    fn a_raised_budget_is_not_taken_quietly() {
        let tree = Tree::new("raised");
        assert_eq!(run(&tree.0, true), Ok(()));
        tree.set(
            "crates/agents/roles/review.toml",
            "brief_budget_bytes = 9000\n",
        );
        assert!(tree.problems().contains("is not what the tree holds"));
    }
}
