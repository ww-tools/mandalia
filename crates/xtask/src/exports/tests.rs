//! The check on small trees written here: what it must report, and what it must not.

use super::*;

/// A library `low`, and a library `high` that depends on it.
fn tree(low: &str, high: &str) -> BTreeMap<String, String> {
    let manifest =
        |name: &str, deps: &str| format!("[package]\nname = \"{name}\"\n[dependencies]\n{deps}");
    [
        ("crates/low/Cargo.toml", manifest("low", "")),
        ("crates/low/src/lib.rs", low.to_string()),
        ("crates/high/Cargo.toml", manifest("high", "low = \"1\"\n")),
        ("crates/high/src/lib.rs", high.to_string()),
    ]
    .into_iter()
    .map(|(path, text)| (path.to_string(), text))
    .collect()
}

fn found(files: &BTreeMap<String, String>) -> String {
    match check(files, &BTreeMap::new()) {
        Ok(()) => String::new(),
        Err(problems) => problems.join("\n"),
    }
}

#[test]
fn an_item_no_other_crate_names_is_reported() {
    let shown = found(&tree(
        "pub fn used() {}\npub fn alone() {}\npub struct Lost;\npub const SPARE: u8 = 1;\n\
         pub(crate) fn inner() {}\nfn private() {}\npub mod nowhere {}\n",
        "fn f() { low::used() }\n",
    ));
    for name in ["fn alone", "struct Lost", "const SPARE", "mod nowhere"] {
        assert!(shown.contains(&format!("`pub {name}`")), "{name}: {shown}");
    }
    assert_eq!(shown.lines().count(), 4, "{shown}");
}

#[test]
fn a_type_in_the_signature_of_a_used_item_stays() {
    let low = "pub struct Answer { pub part: Part, hidden: Hidden }\npub struct Part;\n\
               pub struct Hidden;\npub enum Why { Because(Cause) }\npub struct Cause;\n\
               pub fn ask(x: Vec<Option<Given>>) -> Result<Answer, Why> { todo() }\n\
               pub struct Given;\npub struct Iter;\npub struct Each;\n\
               impl Iterator for Iter { type Item = Each; }\npub fn iter() -> Iter { Iter }\n\
               pub mod m { pub struct Deep; }\npub use m::Deep as Far;\n";
    let shown = found(&tree(
        low,
        "fn f() { low::ask(); low::iter(); let x: low::Far; }\n",
    ));
    assert!(shown.contains("`pub struct Hidden`"), "{shown}");
    assert!(shown.contains("`pub mod m`"), "{shown}");
    assert_eq!(shown.lines().count(), 2, "{shown}");
}

#[test]
fn comments_strings_and_the_crates_own_tests_are_not_uses() {
    let low = "pub fn alone() {}\n#[cfg(test)]\npub fn helper() {}\nfn after() {}\n\
               pub fn second() {}\n#[cfg(test)]\nmod tests { fn t() { super::alone() } }\n";
    let high = "// low::alone()\n/* low::second() */\nconst A: &str = \"alone second\";\n\
                const B: &str = r#\"\" alone\"#;\n";
    let shown = found(&tree(low, high));
    assert!(
        shown.contains("`pub fn alone`") && shown.contains("`pub fn second`"),
        "{shown}"
    );
    assert!(!shown.contains("helper"), "{shown}");
}

#[test]
fn a_crate_that_cannot_reach_the_item_is_no_user() {
    let mut files = tree("pub fn alone() {}\n", "");
    files.insert(
        "crates/other/Cargo.toml".into(),
        "[package]\nname = \"other\"\n".into(),
    );
    files.insert(
        "crates/other/src/lib.rs".into(),
        "fn f() { x.alone() }\n".into(),
    );
    assert!(found(&files).contains("`pub fn alone`"));
}

#[test]
fn tests_documentation_tests_and_macros_are_users() {
    let low = "//! ```compile_fail\n//! low::in_doc();\n//! ```\npub fn in_doc() {}\n\
               pub fn in_test() {}\npub struct Made;\nmacro_rules! make { () => { Made } }\n";
    let mut files = tree(low, "");
    files.insert(
        "crates/low/tests/t.rs".into(),
        "fn f() { low::in_test() }\n".into(),
    );
    assert_eq!(found(&files), "");
}

#[test]
fn a_program_offers_nothing() {
    let mut files = tree("", "");
    files.insert(
        "crates/low/src/main.rs".into(),
        "pub fn helper() {}\nfn main() {}\n".into(),
    );
    assert!(found(&files).contains("main.rs:1: `pub fn helper`"));
}

#[test]
fn a_file_no_mod_line_leads_to_is_reported() {
    let mut files = tree(
        "mod a;\n#[path = \"elsewhere.rs\"]\nmod b;\nmod inline { mod c; }\n",
        "",
    );
    for file in ["a/mod.rs", "elsewhere.rs", "inline/c.rs", "orphan.rs"] {
        files.insert(format!("crates/low/src/{file}"), String::new());
    }
    assert_eq!(
        found(&files),
        "crates/low/src/orphan.rs: no `mod` line leads to this file"
    );
}

#[test]
fn an_exception_needs_a_reason_and_must_still_be_needed() {
    let files = tree("pub fn alone() -> Kind {}\npub struct Kind;\n", "");
    let keep = |key: &str, reason: &str| {
        let list = BTreeMap::from([(key.to_string(), reason.to_string())]);
        check(&files, &list).map_err(|p| p.join("\n"))
    };
    let key = "crates/low/src/lib.rs:alone";
    assert_eq!(keep(key, "the next milestone calls it"), Ok(()));
    assert!(keep(key, " ").is_err_and(|e| e.contains("has no reason")));
    assert!(keep("crates/low/src/lib.rs:gone", "why").is_err_and(|e| e.contains("is not needed")));
}

#[test]
fn a_name_written_in_a_string_that_rust_reads_as_code_is_a_use() {
    let low = "pub fn fallback() {}\npub mod shape {}\npub const WIDTH: u8 = 1;\npub const ALONE: u8 = 1;\n";
    let high = "use low::*;\n#[derive(Deserialize)]\nstruct S {\n\
                #[serde(default = \"low::fallback\", with = \"low::shape\")]\na: u8,\n}\n\
                fn f() { println!(\"{WIDTH:>4} {{ALONE}} ALONE\"); }\n";
    assert_eq!(
        found(&tree(low, high)),
        "crates/low/src/lib.rs:4: `pub const ALONE` is used by no other crate; \
         make it pub(crate) or private, or remove it"
    );
}

#[test]
fn block_documentation_comments_and_raw_pointers_are_users() {
    let low = "/** Used so:\n * ```\n * low::in_block();\n * ```\n */\npub fn in_block() {}\n\
               pub struct Pointed;\n";
    let high = "fn f(x: *const Pointed) {}\n";
    assert_eq!(found(&tree(low, high)), "");
}

#[test]
fn only_a_bare_test_condition_confines_an_item_to_tests() {
    let low = "#[cfg(any(test, feature = \"hooks\"))]\npub fn hook() {}\n\
               #[cfg(all(test, unix))]\npub fn helper() {}\nmod t;\n";
    let mut files = tree(low, "");
    files.insert(
        "crates/low/src/t.rs".into(),
        "#![cfg(test)]\npub fn one() {}\npub fn two() {}\n".into(),
    );
    assert_eq!(
        found(&files),
        "crates/low/src/lib.rs:2: `pub fn hook` is used by no other crate; \
         make it pub(crate) or private, or remove it"
    );
}

#[test]
fn modules_named_in_macros_includes_and_platform_attributes_are_reached() {
    let low = "cfg_if::cfg_if! { if #[cfg(unix)] { mod unix; } }\n\
               include!(\"table.rs\");\n\
               #[cfg_attr(windows, path = \"win.rs\")]\nmod imp;\n\
               #[path = \"deep/away.rs\"]\nmod away;\n";
    let mut files = tree(low, "");
    for file in [
        "unix.rs",
        "table.rs",
        "win.rs",
        "imp.rs",
        "deep/away.rs",
        "deep/near.rs",
    ] {
        files.insert(format!("crates/low/src/{file}"), String::new());
    }
    files.insert("crates/low/src/deep/away.rs".into(), "mod near;\n".into());
    assert_eq!(found(&files), "");
}

#[test]
fn a_file_outside_the_source_folders_is_reported_too() {
    let mut files = tree("", "");
    files.insert("models/orphan.rs".into(), String::new());
    files.insert("crates/low/stray.rs".into(), String::new());
    assert_eq!(found(&files).lines().count(), 2, "{}", found(&files));
}

#[test]
fn an_exception_covers_one_item_and_not_its_namesakes() {
    let mut files = tree(
        "pub mod a;\nmod b;\npub fn go() { }\n",
        "fn f() { low::a; low::go() }\n",
    );
    files.insert(
        "crates/low/src/a.rs".into(),
        "pub fn twin() -> Kind {}\npub struct Kind;\n".into(),
    );
    files.insert("crates/low/src/b.rs".into(), "pub fn twin() {}\n".into());
    let keep = BTreeMap::from([("crates/low/src/a.rs:twin".to_string(), "why".to_string())]);
    assert_eq!(
        check(&files, &keep).err().unwrap_or_default(),
        [
            "crates/low/src/b.rs:1: `pub fn twin` is used by no other crate; \
          make it pub(crate) or private, or remove it"
        ]
    );
}

#[test]
fn the_name_of_a_parameter_or_a_field_keeps_nothing_public() {
    let low = "pub fn used(state: u8, x: m::Real) {}\npub struct Held { pub size: u8 }\n\
               pub fn held() -> Held {}\npub fn state() {}\npub const size: u8 = 1;\n\
               pub struct Real;\npub mod m {}\n";
    let shown = found(&tree(low, "fn f() { low::used(); low::held(); }\n"));
    assert!(
        shown.contains("`pub fn state`") && shown.contains("`pub const size`"),
        "{shown}"
    );
    assert_eq!(shown.lines().count(), 2, "{shown}");
}

#[test]
fn reach_goes_through_dependencies_and_only_through_them() {
    let mut files = tree(
        "pub fn near() {}\npub fn far() {}\npub fn shown() {}\npub fn alone() {}\n",
        "//! ```\n//! low::shown();\n//! ```\nfn f() { low::near() }\n",
    );
    let mut add = |name: &str, dep: &str, source: &str| {
        files.insert(
            format!("crates/{name}/Cargo.toml"),
            format!("[package]\nname = \"{name}\"\n[dependencies]\n{dep} = \"1\"\n"),
        );
        files.insert(format!("crates/{name}/src/lib.rs"), source.to_string());
    };
    add("top", "high", "fn f() { low::far() }\n");
    add("aside", "serde", "fn f() { alone() }\n");
    add("beside", "aside", "fn f() { alone() }\n");
    assert_eq!(
        found(&files),
        "crates/low/src/lib.rs:4: `pub fn alone` is used by no other crate; \
         make it pub(crate) or private, or remove it"
    );
}

#[test]
fn test_crates_do_not_stand_in_for_an_empty_crates_folder() {
    let root = std::env::temp_dir().join(format!("exports-empty-{}", std::process::id()));
    std::fs::create_dir_all(root.join("crates")).unwrap();
    std::fs::create_dir_all(root.join("tests/t/src")).unwrap();
    std::fs::write(root.join("tests/t/Cargo.toml"), "[package]\nname = \"t\"\n").unwrap();
    std::fs::write(root.join("tests/t/src/lib.rs"), "").unwrap();
    let said = super::run(&root);
    std::fs::remove_dir_all(&root).unwrap();
    let said = said.unwrap_err().join("");
    assert!(said.contains("crates: no Rust file found"), "{said}");
}

#[test]
fn a_folder_that_cannot_be_read_stops_the_check() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = BTreeMap::new();
    // Not there at all is fine; there and unreadable (here: not a folder) is not.
    assert!(gather(here, "no-such-folder", &mut files).is_ok());
    assert!(gather(here, "Cargo.toml", &mut files).is_err());
}
