//! What of the source tree is production code. The complexity budget, the
//! structural rules and the names check all read it through here, so they see
//! the same code: no file that is a test module, and no item behind a
//! `#[cfg(test)]`.

use crate::exports::lex::{self, Tok};
use crate::exports::{parse, test_only_files};
use crate::{look, rust_files};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The files below `<root>/crates` that only a test build compiles.
pub(crate) fn test_files(root: &Path) -> Result<BTreeSet<PathBuf>, Vec<String>> {
    let crates = root.join("crates");
    let mut files = BTreeMap::new();
    for file in rust_files(&crates)? {
        let below = file.strip_prefix(&crates).unwrap_or(&file);
        files.insert(
            below.to_string_lossy().replace('\\', "/"),
            look::text(&file)?,
        );
    }
    Ok(test_only_files(&files)
        .into_iter()
        .map(|below| crates.join(below))
        .collect())
}

/// The source without its comment lines and without what is built for tests
/// only. A removed line stays as an empty one, so line numbers hold.
pub(crate) fn production_code(text: &str) -> String {
    let skipped = test_lines(&lex::lex(text).tokens);
    let mut out = String::new();
    for (at, line) in text.lines().enumerate() {
        let number = at + 1;
        let test = skipped
            .iter()
            .any(|(from, to)| (*from..=*to).contains(&number));
        if !test && !line.trim_start().starts_with("//") {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn punct(tokens: &[(Tok, usize)], at: usize) -> Option<char> {
    match tokens.get(at) {
        Some((Tok::Punct(c), _)) => Some(*c),
        Some((Tok::Ident(_) | Tok::Lit(_), _)) | None => None,
    }
}

fn word(tokens: &[(Tok, usize)], at: usize) -> Option<&str> {
    match tokens.get(at) {
        Some((Tok::Ident(name), _)) => Some(name),
        Some((Tok::Punct(_) | Tok::Lit(_), _)) | None => None,
    }
}

/// The attribute that starts at `at`: the index after it, whether it is an
/// inner one (`#!`), and whether it limits what follows to test builds.
fn attribute(tokens: &[(Tok, usize)], at: usize) -> Option<(usize, bool, bool)> {
    if punct(tokens, at) != Some('#') {
        return None;
    }
    let inner = punct(tokens, at + 1) == Some('!');
    let open = at + 1 + usize::from(inner);
    if punct(tokens, open) != Some('[') {
        return None;
    }
    let mut depth = 0;
    let mut end = open;
    while end < tokens.len() {
        match punct(tokens, end) {
            Some('[') => depth += 1,
            Some(']') => depth -= 1,
            Some(_) | None => {}
        }
        end += 1;
        if depth == 0 {
            break;
        }
    }
    let test = parse::test_only(&tokens[open..end]);
    Some((end, inner, test))
}

/// How the thing behind a `#[cfg(test)]` ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    /// `fn`, `mod`, `impl` and the like: a `;`, or the `}` of its block.
    Item,
    /// `use`, `const`, `let`: only a `;`.
    Statement,
    /// A field, a variant, a match arm or an expression: also a `,`.
    Part,
    /// Everything left in the block, for `#![cfg(test)]`.
    Rest,
}

fn shape(tokens: &[(Tok, usize)], mut at: usize) -> Shape {
    if word(tokens, at) == Some("pub") {
        at += 1;
        if punct(tokens, at) == Some('(') {
            while at < tokens.len() && punct(tokens, at) != Some(')') {
                at += 1;
            }
            at += 1;
        }
    }
    match (word(tokens, at), word(tokens, at + 1)) {
        (Some("const"), Some("fn" | "unsafe" | "async")) => Shape::Item,
        (Some("use" | "const" | "static" | "type" | "let"), _) => Shape::Statement,
        (
            Some(
                "fn" | "mod" | "struct" | "enum" | "union" | "impl" | "trait" | "unsafe" | "async"
                | "extern" | "macro_rules",
            ),
            _,
        ) => Shape::Item,
        _ => Shape::Part,
    }
}

/// Whether the `if` at `at` is the guard of a match arm: its `=>` comes before
/// any block.
fn guard(tokens: &[(Tok, usize)], at: usize) -> bool {
    if word(tokens, at) != Some("if") {
        return false;
    }
    let mut depth = 0;
    for here in at..tokens.len() {
        match punct(tokens, here) {
            Some('{' | ';') if depth == 0 => return false,
            Some('=') if depth == 0 && punct(tokens, here + 1) == Some('>') => return true,
            Some('(' | '[' | '{') => depth += 1,
            Some(')' | ']' | '}') if depth == 0 => return false,
            Some(')' | ']' | '}') => depth -= 1,
            Some(_) | None => {}
        }
    }
    false
}

/// The index of the last token of the thing that starts at `at`.
fn last_of(tokens: &[(Tok, usize)], at: usize, shape: Shape) -> usize {
    let mut depth = 0;
    for here in at..tokens.len() {
        match punct(tokens, here) {
            Some('(' | '[' | '{') => depth += 1,
            Some(close @ (')' | ']' | '}')) => {
                if depth == 0 {
                    return here.saturating_sub(1);
                }
                depth -= 1;
                let goes_on = matches!(punct(tokens, here + 1), Some('=' | '|' | '.' | '?'))
                    || word(tokens, here + 1) == Some("else")
                    || guard(tokens, here + 1);
                let ends = shape == Shape::Item || (shape == Shape::Part && !goes_on);
                if depth == 0 && close == '}' && ends {
                    return here;
                }
            }
            Some(';') if depth == 0 && shape != Shape::Rest => return here,
            Some(',') if depth == 0 && shape == Shape::Part => return here,
            Some(_) | None => {}
        }
    }
    tokens.len().saturating_sub(1)
}

/// The line ranges that only a test build compiles.
fn test_lines(tokens: &[(Tok, usize)]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let start = at;
        let mut test = false;
        let mut rest = false;
        while let Some((end, inner, limits)) = attribute(tokens, at) {
            // `#![allow(..)]` belongs to the block around, not to what follows.
            if inner && !limits {
                break;
            }
            at = end;
            test |= limits;
            rest |= limits && inner;
        }
        if !test {
            at = at.max(start + 1);
            continue;
        }
        let shape = if rest { Shape::Rest } else { shape(tokens, at) };
        let last = last_of(tokens, at, shape).max(at.saturating_sub(1));
        found.push((tokens[start].1, tokens[last].1));
        at = last + 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(text: &str) -> Vec<String> {
        production_code(text)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn a_test_item_is_skipped_alone() {
        let text = "fn a() {}\n#[cfg(test)]\nfn t<A, B>(a: A) -> u8 {\n    if x { '}' } else { \"{\" }\n}\nfn b() {}\n\
                    #[cfg(test)]\nuse x::{a, b};\nconst C: u8 = 1;\n#[cfg(all(test, unix))]\n#[path = \"t.rs\"]\nmod tests;\nfn d() {}\n";
        assert_eq!(
            kept(text),
            ["fn a() {}", "fn b() {}", "const C: u8 = 1;", "fn d() {}"]
        );
    }

    #[test]
    fn a_test_field_arm_or_statement_is_skipped_alone() {
        let text = "struct S {\n    #[cfg(test)]\n    a: u8,\n    b: u8,\n    #[cfg(test)]\n    c: u8\n}\n\
                    fn f() {\n    match x {\n        #[cfg(test)]\n        P { y } => {}\n        _ => {}\n    }\n\
                    \x20   #[cfg(test)]\n    let v = S { a: 1 };\n    #[cfg(test)]\n    self.hook(1, 2);\n    g();\n}\n";
        assert_eq!(
            kept(text),
            [
                "struct S {",
                "b: u8,",
                "}",
                "fn f() {",
                "match x {",
                "_ => {}",
                "}",
                "g();",
                "}"
            ]
        );
    }

    #[test]
    fn an_item_only_tests_have_hides_itself_and_nothing_after_it() {
        let text = "use a;\n#[cfg(test)]\nmod conformance;\n#[cfg(test)]\npub(crate) fn seen(\n    a: u8,\n) -> u8 {\n    let t = \"}\";\n    a\n}\nfn kept() {}\n#[cfg(all(test, unix))]\nstruct Gone {\n    id: u8,\n}\nstruct S {\n    #[cfg(test)]\n    only: u8,\n    stays: u8,\n}\n#[cfg(test)]\nmod tests {\n    fn b() {}\n}\n";
        assert_eq!(
            kept(text),
            ["use a;", "fn kept() {}", "struct S {", "stays: u8,", "}"]
        );
    }

    #[test]
    fn what_other_builds_compile_stays() {
        let text = "#[cfg(not(test))]\nfn a() {}\n#[cfg(any(test, feature = \"h\"))]\nfn b() {}\n\
                    #[cfg_attr(test, allow(unused))]\nfn c() {}\nconst S: &str = \"#[cfg(test)]\";\n";
        assert_eq!(kept(text).len(), 7);
    }

    #[test]
    fn a_test_only_file_has_no_code_and_line_numbers_hold() {
        assert!(kept("#![cfg(test)]\nuse a;\nfn b() {}\n").is_empty());
        let out = production_code("// c\n#[cfg(test)]\nfn t() {}\nfn a() {}\n");
        assert_eq!(out, "\n\n\nfn a() {}\n");
    }

    #[test]
    fn test_modules_and_what_they_declare_are_test_files() {
        let files: BTreeMap<String, String> = [
            (
                "a/src/lib.rs",
                "mod x;\n#[cfg(test)]\nmod helpers;\nmod y;\n",
            ),
            (
                "a/src/x.rs",
                "#[cfg(test)]\n#[path = \"t_x.rs\"]\nmod tests;\n",
            ),
            ("a/src/t_x.rs", ""),
            ("a/src/y/mod.rs", "#[cfg(test)]\nmod tests;\n"),
            ("a/src/y/tests.rs", ""),
            ("a/src/helpers/mod.rs", "mod deeper;\n"),
            ("a/src/helpers/deeper.rs", ""),
        ]
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
        assert_eq!(
            test_only_files(&files).into_iter().collect::<Vec<_>>(),
            [
                "a/src/helpers/deeper.rs",
                "a/src/helpers/mod.rs",
                "a/src/t_x.rs",
                "a/src/y/tests.rs",
            ]
        );
    }

    #[test]
    fn a_test_arm_with_a_guard_is_skipped_whole() {
        let text = "match x {\n    #[cfg(test)]\n    P { y } if y => {\n        boom();\n    }\n    _ => {}\n}\n\
                    #[cfg(test)]\nif a {\n    b();\n}\nif c {\n    d();\n}\n";
        assert_eq!(
            kept(text),
            ["match x {", "_ => {}", "}", "if c {", "d();", "}"]
        );
    }

    #[test]
    fn an_attribute_of_the_whole_file_stays_when_a_test_item_follows() {
        let text = "#![allow(unused)]\n#[cfg(test)]\nmod t;\nfn a() {}\n";
        assert_eq!(kept(text), ["#![allow(unused)]", "fn a() {}"]);
    }

    #[test]
    fn a_condition_that_needs_a_test_build_is_skipped() {
        let text = "#[cfg(all(test, not(windows)))]\nfn a() {}\n\
                    #[cfg(all(test, any(unix, windows)))]\nfn b() {}\n\
                    #[cfg(any(all(test, unix), test))]\nfn c() {}\n\
                    #[cfg(all(not(test), unix))]\nfn d() {}\n\
                    #[cfg(any())]\nfn e() {}\n";
        assert_eq!(
            kept(text),
            [
                "#[cfg(all(not(test), unix))]",
                "fn d() {}",
                "#[cfg(any())]",
                "fn e() {}"
            ]
        );
    }

    #[test]
    fn what_a_file_named_by_its_path_declares_is_a_test_file_too() {
        let files: BTreeMap<String, String> = [
            (
                "a/src/lib.rs",
                "#[cfg(test)]\n#[path = \"t.rs\"]\nmod tests;\n",
            ),
            ("a/src/t.rs", "mod helper;\n"),
            ("a/src/helper.rs", ""),
        ]
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
        assert_eq!(
            test_only_files(&files).into_iter().collect::<Vec<_>>(),
            ["a/src/helper.rs", "a/src/t.rs"]
        );
    }

    #[test]
    fn a_file_the_shipped_build_also_declares_is_counted() {
        let files: BTreeMap<String, String> = [
            ("a/src/lib.rs", "#[cfg(test)]\nmod both;\n"),
            ("a/src/main.rs", "mod both;\n"),
            ("a/src/both.rs", ""),
        ]
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
        assert!(test_only_files(&files).is_empty());
    }

    #[test]
    fn brackets_in_strings_and_comments_do_not_end_or_stretch_a_test_item() {
        let text = r##"fn a() {}
#[cfg(test)] // {
mod tests {
    // }
    /* } /* } */ } */
    const A: &str = "}";
    const B: &str = r#"" }"#;
    const C: char = '}';
    const D: u8 = b'}';
    fn t<'a>(x: &'a str) -> char { '\'' }
    /// }
    fn u() { let _ = ('{', "\"{"); }
}
fn b() {}
#[cfg(test)]
fn v() -> &'static str {
    "{"
}
fn c() {}
"##;
        assert_eq!(kept(text), ["fn a() {}", "fn b() {}", "fn c() {}"]);
    }

    #[test]
    fn test_items_of_one_line_between_code_are_skipped_alone() {
        let text = "#[cfg(test)]\nuse a::b;\nfn a() {}\n#[cfg(test)] use a::{c, d};\nfn b() {}\n\
                    /// Doc.\n#[allow(dead_code)]\n#[cfg(all(test, target_os = \"linux\"))]\nfn t() {}\nfn c() {}\n\
                    #[cfg(test)]\nmod t_x;\nfn d() {}\n#[cfg(test)]\nthread_local! {\n    static N: u8 = 0;\n}\nfn e() {}\n";
        assert_eq!(
            kept(text),
            [
                "fn a() {}",
                "fn b() {}",
                "fn c() {}",
                "fn d() {}",
                "fn e() {}"
            ]
        );
    }

    #[test]
    fn a_test_module_file_named_in_the_middle_is_a_test_file_and_its_neighbour_is_not() {
        let files: BTreeMap<String, String> = [
            (
                "a/src/lib.rs",
                "mod x;\n#[cfg(test)]\nmod t_x;\nmod y;\n#[cfg(test)]\nmod tests {\n    mod t_y;\n}\n",
            ),
            ("a/src/x.rs", ""),
            ("a/src/t_x.rs", "mod helper;\n"),
            ("a/src/t_x/helper.rs", ""),
            ("a/src/y.rs", ""),
            ("a/src/tests/t_y.rs", ""),
        ]
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect();
        assert_eq!(
            test_only_files(&files).into_iter().collect::<Vec<_>>(),
            ["a/src/t_x.rs", "a/src/t_x/helper.rs", "a/src/tests/t_y.rs"]
        );
    }
}
