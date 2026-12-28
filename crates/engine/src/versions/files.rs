//! Writing a number into a product's own package.json, Cargo.toml and lock files. Only the number
//! changes: the rest of each file stays as it was written.
use std::collections::BTreeSet;
use std::ops::Range;

/// What a new project says before it has any version.
const UNSET: [&str; 2] = ["0.0.0", "0.1.0"];

/// Whether this file of a product is one that may carry its number. Copies of other work are not:
/// packages, vendored libraries, and the folder the product itself `shares`, whose every change
/// is a new version of the library to the products that use it.
pub(super) fn own(path: &str, shares: Option<&str>) -> bool {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    matches!(name, "package.json" | "package-lock.json" | "Cargo.toml" | "Cargo.lock")
        && !folder.split('/').any(|f| matches!(f, "node_modules" | "vendor" | "target" | "fixtures" | "testdata"))
        && !shares.is_some_and(|s| path.strip_prefix(s).is_some_and(|rest| rest.starts_with('/')))
}

/// Where each text value of a JSON file stands, with the names that lead to it.
fn texts(json: &str) -> Vec<(Vec<&str>, Range<usize>)> {
    let bytes = json.as_bytes();
    let (mut found, mut open, mut at): (_, Vec<Option<&str>>, usize) = (vec![], vec![], 0);
    while at < bytes.len() {
        match bytes[at] {
            b'{' | b'[' => open.push(None),
            b'}' | b']' => {
                open.pop();
            }
            b'"' => {
                let start = at + 1;
                at = start;
                while at < bytes.len() && bytes[at] != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
                let Some(text) = json.get(start..at) else { break };
                if json[at + 1..].trim_start().starts_with(':') {
                    if let Some(name) = open.last_mut() {
                        *name = Some(text);
                    }
                } else {
                    found.push((open.iter().map(|n| n.unwrap_or("[]")).collect(), start..at));
                }
            }
            _ => {}
        }
        at += 1;
    }
    found
}

fn replace(text: &str, mut at: Vec<Range<usize>>, with: &str) -> String {
    at.sort_by_key(|r| std::cmp::Reverse(r.start));
    let mut all = text.to_owned();
    for r in at {
        all.replace_range(r, with);
    }
    all
}

fn top_version(json: &str) -> Option<(Range<usize>, &str)> {
    texts(json).into_iter().find(|(path, _)| *path == ["version"]).map(|(_, r)| (r.clone(), &json[r]))
}

/// The value of `key = "value"` on a line, and where it stands.
fn value<'a>(line: &'a str, key: &str) -> Option<(Range<usize>, &'a str)> {
    let rest = line.trim_start().strip_prefix(key)?.trim_start().strip_prefix('=')?.trim_start().strip_prefix('"')?;
    let start = line.len() - rest.len();
    let len = rest.find('"')?;
    Some((start..start + len, &rest[..len]))
}

#[derive(Default)]
struct Crate {
    name: Option<String>,
    version: Option<String>,
    inherits: bool,
}

/// A Cargo.toml with the number in place of one the product carries, what its package is, and the
/// workspace's number when that was changed.
fn manifest(text: &str, number: &str, carried: &BTreeSet<&str>) -> (String, Crate, bool) {
    let (mut section, mut found, mut shared) = (String::new(), Crate::default(), false);
    let lines: Vec<String> = text
        .split_inclusive('\n')
        .map(|line| {
            let bare = line.trim();
            if bare.starts_with('[') {
                section = bare.to_owned();
            }
            let own = matches!(section.as_str(), "[package]" | "[workspace.package]");
            if section == "[package]" {
                if let Some((_, name)) = value(line, "name") {
                    found.name = Some(name.to_owned());
                }
                if bare.starts_with("version") && bare.contains("workspace") {
                    found.inherits = true;
                }
            }
            match value(line, "version").filter(|(_, v)| own && carried.contains(v)) {
                Some((at, old)) => {
                    if section == "[package]" {
                        found.version = Some(old.to_owned());
                    } else {
                        shared = true;
                    }
                    replace(line, vec![at], number)
                }
                None => line.to_owned(),
            }
        })
        .collect();
    (lines.concat(), found, shared)
}

/// A Cargo.lock with the number for the product's own packages, which have no source.
fn lock(text: &str, number: &str, names: &BTreeSet<String>) -> String {
    let blocks: Vec<String> = text
        .split("[[package]]")
        .map(|block| {
            let own = block.lines().any(|l| value(l, "name").is_some_and(|(_, n)| names.contains(n))) && !block.lines().any(|l| value(l, "source").is_some());
            let mut before = true;
            block
                .split_inclusive('\n')
                .map(|line| match value(line, "version").filter(|_| own && before) {
                    Some((at, _)) => {
                        before = false;
                        replace(line, vec![at], number)
                    }
                    None => line.to_owned(),
                })
                .collect()
        })
        .collect();
    blocks.join("[[package]]")
}

/// The files that change, of the product's `own` ones, each with its new text. `before` are the
/// numbers of its earlier versions: a file that says one of them, or none yet, carries the
/// product's number. The package.json at the top always does.
pub(super) fn write(files: &[(String, String)], number: &str, before: &[String]) -> Vec<(String, String)> {
    let folder = |path: &str| path.rsplit_once('/').map_or("", |f| f.0).to_owned();
    let name = |path: &str| path.rsplit('/').next().unwrap_or("").to_owned();
    let mut carried: BTreeSet<&str> = before.iter().map(String::as_str).chain(UNSET).collect();
    carried.extend(files.iter().filter(|f| f.0 == "package.json").filter_map(|f| top_version(&f.1)).map(|v| v.1));

    let (mut new, mut crates, mut shared, mut packages) = (vec![], vec![], false, BTreeSet::new());
    for (path, text) in files {
        match name(path).as_str() {
            "Cargo.toml" => {
                let (changed, found, workspace) = manifest(text, number, &carried);
                shared |= workspace;
                crates.push(found);
                new.push((path.clone(), changed));
            }
            "package.json" => match top_version(text) {
                Some((at, old)) if path == "package.json" || carried.contains(old) => {
                    packages.insert(folder(path));
                    new.push((path.clone(), replace(text, vec![at], number)));
                }
                None if path == "package.json" => {
                    if let Some((head, rest)) = text.split_once('{') {
                        let comma = if rest.trim_start().starts_with('}') { "\n" } else { "," };
                        new.push((path.clone(), format!("{head}{{\n  \"version\": \"{number}\"{comma}{rest}")));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    let names: BTreeSet<String> = crates.into_iter().filter(|c| c.version.is_some() || (c.inherits && shared)).filter_map(|c| c.name).collect();
    for (path, text) in files {
        match name(path).as_str() {
            "Cargo.lock" => new.push((path.clone(), lock(text, number, &names))),
            "package-lock.json" => {
                let at = folder(path);
                // Its own entry, and those of the workspace members that changed.
                let members: BTreeSet<&str> = packages
                    .iter()
                    .filter_map(|p| {
                        if *p == at {
                            Some("")
                        } else if at.is_empty() {
                            Some(p.as_str())
                        } else {
                            p.strip_prefix(&at)?.strip_prefix('/')
                        }
                    })
                    .collect();
                let top = members.contains("");
                let places = texts(text).into_iter().filter(|(p, _)| match p[..] {
                    ["version"] => top,
                    ["packages", member, "version"] => members.contains(member),
                    _ => false,
                });
                new.push((path.clone(), replace(text, places.map(|p| p.1).collect(), number)));
            }
            _ => {}
        }
    }
    new.retain(|(path, text)| files.iter().any(|f| f.0 == *path && f.1 != *text));
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(files: &[(&str, &str)], before: &[&str]) -> Vec<(String, String)> {
        let files: Vec<(String, String)> = files.iter().map(|f| (f.0.into(), f.1.into())).collect();
        write(&files, "0.2.0", &before.iter().map(|b| (*b).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn the_number_is_written_into_the_products_own_files_and_nothing_else_changes() {
        let package = "{\n  \"name\": \"shop\",\n  \"version\": \"0.0.0\",\n  \"dependencies\": { \"version\": \"0.0.0\" }\n}\n";
        let lockfile = r#"{"name":"shop","version":"0.0.0","packages":{"":{"version":"0.0.0"},"node_modules/a":{"version":"0.0.0"},"web":{"version":"0.1.0"}}}"#;
        let workspace = "[workspace]\nmembers = [\"engine\"]\n[workspace.package]\nversion = \"0.1.0\"\n[workspace.dependencies]\nserde = { version = \"0.1.0\" }\n";
        let engine = "[package]\r\nname = \"engine\"\r\nversion.workspace = true\r\n";
        let own = "[package]\nname = \"tool\"\nversion = \"7.0.0\"\n";
        let locked = "version = 4\n\n[[package]]\nname = \"engine\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"engine\"\nversion = \"0.1.0\"\nsource = \"registry\"\n\n[[package]]\nname = \"tool\"\nversion = \"7.0.0\"\n";
        let new = written(
            &[
                ("package.json", package),
                ("package-lock.json", lockfile),
                ("web/package.json", r#"{"version": "0.1.0"}"#),
                ("Cargo.toml", workspace),
                ("engine/Cargo.toml", engine),
                ("tool/Cargo.toml", own),
                ("Cargo.lock", locked),
            ],
            &[],
        );
        let of = |path: &str| new.iter().find(|f| f.0 == path).map(|f| f.1.as_str());
        assert_eq!(of("package.json"), Some(package.replacen("0.0.0", "0.2.0", 1).as_str()));
        assert_eq!(of("package-lock.json"), Some(r#"{"name":"shop","version":"0.2.0","packages":{"":{"version":"0.2.0"},"node_modules/a":{"version":"0.0.0"},"web":{"version":"0.2.0"}}}"#));
        assert_eq!(of("web/package.json"), Some(r#"{"version": "0.2.0"}"#));
        assert_eq!(of("Cargo.toml"), Some(workspace.replacen("version = \"0.1.0\"", "version = \"0.2.0\"", 1).as_str()));
        assert_eq!(of("Cargo.lock"), Some(locked.replacen("version = \"0.1.0\"", "version = \"0.2.0\"", 1).as_str()));
        assert_eq!((of("engine/Cargo.toml"), of("tool/Cargo.toml")), (None, None));
    }

    #[test]
    fn a_later_number_replaces_the_one_before_and_a_missing_one_is_added() {
        let new = written(&[("package.json", "{\"version\": \"0.1.0\"}"), ("a/Cargo.toml", "[package]\nname = \"a\"\nversion = \"0.1.5\"\n")], &["0.1.5"]);
        assert!(new.iter().all(|f| f.1.contains("0.2.0")) && new.len() == 2, "{new:?}");
        assert_eq!(written(&[("package.json", "{\n  \"name\": \"a\"\n}")], &[])[0].1, "{\n  \"version\": \"0.2.0\",\n  \"name\": \"a\"\n}");
        assert_eq!(written(&[("package.json", "{}")], &[])[0].1, "{\n  \"version\": \"0.2.0\"\n}");
        assert_eq!(written(&[("package.json", "{\"version\": \"0.2.0\"}")], &[]), []);
    }

    #[test]
    fn copies_of_other_work_are_left_alone() {
        for path in ["package.json", "web/package-lock.json", "engine/Cargo.toml", "Cargo.lock"] {
            assert!(own(path, Some("petal")), "{path}");
        }
        for path in ["vendor/petal/package.json", "web/node_modules/a/package.json", "target/Cargo.toml", "petal/package.json", "src/main.rs", "tests/fixtures/x/package.json"] {
            assert!(!own(path, Some("petal")), "{path}");
        }
    }
}
