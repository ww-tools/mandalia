//! What a product's steps and app need beyond Node and a browser, as `mandalia.json` and a plan
//! name it. This is the only check of those names.
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The most Debian packages one product names.
pub const PACKAGES: usize = 30;
/// Debian's own compiler: its version cannot be chosen.
pub const C_VERSION: &str = "14";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Language {
    C,
    Go,
    Java,
    Python,
    Rust,
}

use Language::{C, Go, Java, Python, Rust};

impl Language {
    const ALL: [Language; 5] = [Python, Rust, Go, Java, C];

    /// As written in `mandalia.json`, and the folder its code lies in.
    pub fn key(self) -> &'static str {
        match self {
            C => "c",
            Go => "go",
            Java => "java",
            Python => "python",
            Rust => "rust",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            C => "C and C++",
            Go => "Go",
            Java => "Java",
            Python => "Python",
            Rust => "Rust",
        }
    }

    /// The official registry of its packages. Go's proxy passes on its checksum database too.
    pub fn registries(self) -> &'static [&'static str] {
        match self {
            C => &[],
            Go => &["proxy.golang.org"],
            Java => &["repo.maven.apache.org"],
            Python => &["pypi.org", "files.pythonhosted.org"],
            Rust => &["index.crates.io", "static.crates.io"],
        }
    }

    fn ending(self) -> Option<&'static str> {
        match self {
            C => None,
            Go => Some(".go"),
            Java => Some(".java"),
            Python => Some(".py"),
            Rust => Some(".rs"),
        }
    }

    /// The files in its folder that name the exact versions of its packages.
    pub fn locks(self) -> &'static [&'static str] {
        match self {
            C => &[],
            Go => &["go/go.mod"],
            Java => &["java/pom.xml"],
            Python => &["python/requirements.txt"],
            Rust => &["rust/Cargo.toml", "rust/Cargo.lock"],
        }
    }

    fn check_version(self, v: &str) -> Result<(), String> {
        let parts: Vec<&str> = v.split('.').collect();
        let digits = v.len() <= 20 && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        let exact = match self {
            C => v == C_VERSION,
            Java => digits && (3..=4).contains(&parts.len()),
            Go | Python | Rust => digits && parts.len() == 3,
        };
        if exact {
            return Ok(());
        }
        Err(match self {
            C => format!("The C and C++ compiler is Debian's own, so its version cannot be chosen: write \"c\": \"{C_VERSION}\", not {}.", shown(v)),
            Go | Java | Python | Rust => format!("{} needs an exact version of digits and dots, such as {}, not {}.", self.name(), self.example(), shown(v)),
        })
    }

    fn example(self) -> &'static str {
        match self {
            C => C_VERSION,
            Go => "1.25.5",
            Java => "21.0.5",
            Python => "3.13.11",
            Rust => "1.92.0",
        }
    }
}

fn shown(s: &str) -> String {
    format!("\"{}\"", s.chars().take(80).collect::<String>())
}

/// Debian's rule for a package's name. One ending in `-` would tell apt to remove it.
fn is_package(name: &str) -> bool {
    (2..=100).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && !name.ends_with('-')
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"+.-".contains(&b))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Tools {
    #[default]
    Web,
    Rust,
    /// Rust, and Python with PyTorch.
    RustMl,
    /// Languages and Debian packages by name; never empty.
    Named {
        languages: BTreeMap<Language, String>,
        packages: BTreeSet<String>,
    },
}

impl Tools {
    fn read(v: &Value) -> Result<Tools, String> {
        match v {
            Value::String(s) if s == "web" => Ok(Tools::Web),
            Value::String(s) if s == "rust" => Ok(Tools::Rust),
            Value::String(s) if s == "rust-ml" => Ok(Tools::RustMl),
            Value::Object(all) => Tools::named(all),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) => {
                Err(format!("\"tools\" must be web, rust, rust-ml or {{ \"languages\", \"packages\" }}, not {}.", shown(v.as_str().unwrap_or(&v.to_string()))))
            }
        }
    }

    fn named(all: &serde_json::Map<String, Value>) -> Result<Tools, String> {
        if let Some(key) = all.keys().find(|k| !matches!(k.as_str(), "languages" | "packages")) {
            return Err(format!("\"tools\" takes \"languages\" and \"packages\", not {}.", shown(key)));
        }
        let mut languages = BTreeMap::new();
        if let Some(v) = all.get("languages") {
            for (key, version) in v.as_object().ok_or("\"languages\" must be a list such as { \"python\": \"3.13.11\" }.")? {
                let known = Language::ALL.into_iter().find(|l| l.key() == key);
                let l = known.ok_or_else(|| format!("{} is not a language mandalia has: python, rust, go, java or c.", shown(key)))?;
                let version = version.as_str().ok_or_else(|| format!("The version of {} must be written as text, such as \"{}\".", l.name(), l.example()))?;
                l.check_version(version)?;
                languages.insert(l, version.to_owned());
            }
        }
        let mut packages = BTreeSet::new();
        if let Some(v) = all.get("packages") {
            for name in v.as_array().ok_or("\"packages\" must be a list of Debian's package names.")? {
                let name = name.as_str().filter(|n| is_package(n));
                let name = name.ok_or_else(|| format!("{} is not the name of a Debian package: small letters, digits, +, - and . only.", shown(&v.to_string())))?;
                packages.insert(name.to_owned());
            }
        }
        if packages.len() > PACKAGES {
            return Err(format!("{} packages; name at most {PACKAGES}.", packages.len()));
        }
        Ok(if languages.is_empty() && packages.is_empty() { Tools::Web } else { Tools::Named { languages, packages } })
    }

    pub fn languages(&self) -> impl Iterator<Item = (Language, &str)> {
        let named = match self {
            Tools::Named { languages, .. } => Some(languages),
            Tools::Web | Tools::Rust | Tools::RustMl => None,
        };
        named.into_iter().flatten().map(|(l, v)| (*l, v.as_str()))
    }

    /// The registries a step of such a product reaches beside the fixed names. The fixed sets have none.
    pub fn registries(&self) -> Vec<&'static str> {
        self.languages().flat_map(|(l, _)| l.registries()).copied().collect()
    }

    /// In a few words, for the person.
    pub fn words(&self) -> String {
        match self {
            Tools::Web => "mandalia's own tools".into(),
            Tools::Rust => "Rust".into(),
            Tools::RustMl => "Rust, Python and PyTorch".into(),
            Tools::Named { packages, .. } => {
                let mut all: Vec<String> = self.languages().map(|(l, v)| format!("{} {v}", l.name())).collect();
                all.extend(packages.iter().cloned());
                all.join(", ")
            }
        }
    }

    /// Why work holding `files` may not pass: a language with code but without the file that fixes
    /// its packages' versions. `read` gives the text of one of `files`.
    pub fn lock_refusal(&self, files: &[&str], read: impl Fn(&str) -> String) -> Option<String> {
        for (l, _) in self.languages() {
            let Some(ending) = l.ending() else { continue };
            if !files.iter().any(|f| f.ends_with(ending) && !f.starts_with("vendor/")) {
                continue;
            }
            if let Some(lock) = l.locks().iter().find(|lock| !files.contains(lock)) {
                return Some(format!("{} is missing. {} code needs it, with the exact version of every package.", lock, l.name()));
            }
            let why = match l {
                Python => {
                    loose_requirement(&read("python/requirements.txt")).map(|line| format!("python/requirements.txt must name an exact version (name==1.2.3) on every line, not {}.", shown(&line)))
                }
                Go => (read("go/go.mod").contains("require") && !files.contains(&"go/go.sum")).then(|| "go/go.sum is missing. It fixes what go.mod requires.".to_owned()),
                Java => loose_pom(&read("java/pom.xml")).then(|| "java/pom.xml must give exact versions: no ranges, LATEST, RELEASE or SNAPSHOT.".to_owned()),
                C | Rust => None,
            };
            if why.is_some() {
                return why;
            }
        }
        None
    }
}

/// The first line of a requirements file that is not one package at one version.
fn loose_requirement(text: &str) -> Option<String> {
    let joined = text.replace("\\\r\n", " ").replace("\\\n", " ");
    joined
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .find(|line| {
            let wanted = line.split([';', '#']).next().unwrap_or("").split(" --hash=").next().unwrap_or("").trim();
            let Some((name, version)) = wanted.split_once("==") else { return true };
            let plain = |s: &str, more: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
            !(plain(name.trim(), "-_.[],") && !name.starts_with('-') && plain(version.trim(), ".+!-_"))
        })
        .map(str::to_owned)
}

fn loose_pom(text: &str) -> bool {
    text.split("<version>").skip(1).filter_map(|rest| rest.split_once("</version>")).any(|(v, _)| v.contains(['[', '(', ',']) || v.contains("SNAPSHOT") || matches!(v.trim(), "LATEST" | "RELEASE"))
}

impl Serialize for Tools {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Tools::Web => s.serialize_str("web"),
            Tools::Rust => s.serialize_str("rust"),
            Tools::RustMl => s.serialize_str("rust-ml"),
            Tools::Named { packages, .. } => json!({ "languages": self.languages().map(|(l, v)| (l.key(), v)).collect::<BTreeMap<_, _>>(), "packages": packages }).serialize(s),
        }
    }
}

impl<'de> Deserialize<'de> for Tools {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Tools, D::Error> {
        Tools::read(&Value::deserialize(d)?).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(v: Value) -> Result<Tools, String> {
        Tools::read(&v)
    }

    #[test]
    fn tools_are_named_strictly_and_nonsense_is_refused() {
        let all = json!({ "languages": { "python": "3.13.11", "rust": "1.92.0", "go": "1.25.5", "java": "21.0.5", "c": "14" }, "packages": ["ffmpeg", "g++", "libstdc++6", "ffmpeg"] });
        let tools = read(all).unwrap();
        assert_eq!(tools.languages().count(), 5);
        assert!(tools.words().contains("Python 3.13.11") && tools.words().contains("ffmpeg"), "{}", tools.words());
        // What is written is what is read.
        assert_eq!(serde_json::from_value::<Tools>(serde_json::to_value(&tools).unwrap()).unwrap(), tools);
        for word in ["web", "rust", "rust-ml"] {
            assert_eq!(serde_json::to_value(read(json!(word)).unwrap()).unwrap(), json!(word));
        }
        assert_eq!(read(json!({})).unwrap(), Tools::Web);

        let many: Vec<String> = (0..=PACKAGES).map(|i| format!("p{i}")).collect();
        for (bad, named) in [
            (json!("cobol"), "cobol"),
            (json!(7), "7"),
            (json!({ "dockerfile": "FROM x" }), "dockerfile"),
            (json!({ "languages": { "ruby": "3.4.1" } }), "ruby"),
            (json!({ "languages": { "python": "3.13" } }), "3.13"),
            (json!({ "languages": { "python": "3.13.1; rm -rf /" } }), "rm -rf"),
            (json!({ "languages": { "python": "latest" } }), "latest"),
            (json!({ "languages": { "python": 3 } }), "Python"),
            (json!({ "languages": { "go": "1..2" } }), "1..2"),
            (json!({ "languages": { "c": "13" } }), "Debian's own"),
            (json!({ "packages": ["FFmpeg"] }), "FFmpeg"),
            (json!({ "packages": ["ffmpeg && curl"] }), "curl"),
            (json!({ "packages": ["git-"] }), "git-"),
            (json!({ "packages": ["-y"] }), "-y"),
            (json!({ "packages": ["a=1"] }), "a=1"),
            (json!({ "packages": "ffmpeg" }), "packages"),
            (json!({ "packages": many }), "at most 30"),
        ] {
            let why = read(bad.clone()).unwrap_err();
            assert!(why.contains(named), "{bad}: {why}");
        }
    }

    #[test]
    fn code_of_a_named_language_needs_its_versions_fixed() {
        let tools = read(json!({ "languages": { "python": "3.13.11", "rust": "1.92.0", "go": "1.25.5", "java": "21.0.5" } })).unwrap();
        let why = |files: &[&str], text: &str| tools.lock_refusal(files, |_| text.to_owned()).unwrap_or_default();
        assert_eq!(why(&["src/App.tsx", "vendor/x/a.py"], ""), "");
        assert!(why(&["python/main.py"], "").starts_with("python/requirements.txt is missing"));
        assert!(why(&["rust/src/main.rs", "rust/Cargo.toml"], "").starts_with("rust/Cargo.lock is missing"));
        let python = ["python/main.py", "python/requirements.txt"];
        assert_eq!(why(&python, "# all\nrequests==2.32.5\nnumpy==2.4.0 ; python_version >= \"3\" \\\n  --hash=sha256:ab\n"), "");
        for loose in ["requests", "requests>=2", "-r other.txt", "--index-url https://evil.example", "x @ https://evil.example/x.whl", "a==1.*"] {
            assert!(why(&python, loose).contains("exact version"), "{loose}");
        }
        assert!(why(&["go/a.go", "go/go.mod"], "require x v1.0.0").contains("go.sum"));
        assert_eq!(why(&["go/a.go", "go/go.mod"], "module x"), "");
        assert!(why(&["java/A.java", "java/pom.xml"], "<version>[1.0,)</version>").contains("exact"));
    }
}
