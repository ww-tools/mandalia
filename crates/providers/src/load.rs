//! Reads the adapters' files. Unknown fields are refused, and every problem of
//! every file is listed, not only the first.

use crate::{
    Adapter, AuthOption, Catalogue, Expiry, Login, Mode, OptionKind, Platform, Probe, Program,
    Ranking, RevokeHint, SecretField, Terms,
};
use toml::{Table, Value};

/// One table being read. Each key is taken once; what is left is unknown.
struct Read<'a> {
    table: Table,
    at: String,
    problems: &'a mut Vec<String>,
}

impl Read<'_> {
    fn say(&mut self, what: &str) {
        self.problems.push(format!("{}: {what}", self.at));
    }

    fn take(&mut self, key: &str) -> Option<Value> {
        self.table.remove(key)
    }

    fn wrong(&mut self, key: &str, wanted: &str) {
        self.say(&format!("`{key}` must be {wanted}"));
    }

    fn optional(&mut self, key: &str) -> Option<String> {
        let value = self.take(key)?;
        let text = value.as_str().filter(|text| !text.is_empty());
        if text.is_none() {
            self.wrong(key, "text that is not empty");
        }
        text.map(str::to_string)
    }

    /// Text that may be left out or empty.
    fn loose(&mut self, key: &str) -> String {
        match self.take(key) {
            None => String::new(),
            Some(Value::String(text)) => text,
            Some(_) => {
                self.wrong(key, "text");
                String::new()
            }
        }
    }

    fn text(&mut self, key: &str) -> String {
        if !self.table.contains_key(key) {
            self.say(&format!("`{key}` is missing"));
        }
        self.optional(key).unwrap_or_default()
    }

    fn address(&mut self, key: &str) -> String {
        let text = self.text(key);
        // Plain HTTP reaches only this computer: a stand-in in a test.
        if !(text.is_empty()
            || text.starts_with("https://")
            || text.starts_with("http://127.0.0.1:"))
        {
            self.wrong(key, "an https address");
        }
        text
    }

    fn number(&mut self, key: &str) -> Option<u64> {
        let value = self.take(key)?;
        let found = value
            .as_integer()
            .filter(|n| *n > 0)
            .and_then(|n| u64::try_from(n).ok());
        if found.is_none() {
            self.wrong(key, "a number above zero");
        }
        found
    }

    fn list(&mut self, key: &str) -> Vec<Value> {
        match self.take(key) {
            None => Vec::new(),
            Some(Value::Array(items)) => items,
            Some(_) => {
                self.wrong(key, "a list");
                Vec::new()
            }
        }
    }

    fn texts(&mut self, key: &str) -> Vec<String> {
        let items = self.list(key);
        let count = items.len();
        let texts: Vec<String> = items
            .into_iter()
            .filter_map(|v| v.as_str().filter(|s| !s.is_empty()).map(str::to_string))
            .collect();
        if texts.len() != count {
            self.wrong(key, "a list of texts, none empty");
        }
        texts
    }

    /// A choice written as one of the given words.
    fn word<T: Copy>(&mut self, key: &str, choices: &[(T, &str)], otherwise: T) -> T {
        let text = self.text(key);
        let found = choices.iter().find(|(_, word)| *word == text);
        if found.is_none() && !text.is_empty() {
            let words: Vec<&str> = choices.iter().map(|(_, w)| *w).collect();
            self.wrong(key, &format!("one of {}", words.join(", ")));
        }
        found.map_or(otherwise, |(value, _)| *value)
    }

    fn nested<T>(
        &mut self,
        table: Value,
        name: &str,
        read: impl FnOnce(&mut Read<'_>) -> T,
    ) -> Option<T> {
        let Value::Table(table) = table else {
            self.wrong(name, "a table");
            return None;
        };
        let mut inner = Read {
            table,
            at: format!("{} {name}", self.at),
            problems: self.problems,
        };
        let value = read(&mut inner);
        inner.finish();
        Some(value)
    }

    fn sub<T>(&mut self, key: &str, read: impl FnOnce(&mut Read<'_>) -> T) -> Option<T> {
        let table = self.take(key)?;
        self.nested(table, key, read)
    }

    fn needed<T>(&mut self, key: &str, read: impl FnOnce(&mut Read<'_>) -> T) -> Option<T> {
        if !self.table.contains_key(key) {
            self.say(&format!("`{key}` is missing"));
        }
        self.sub(key, read)
    }

    fn each<T>(&mut self, key: &str, read: impl Fn(&mut Read<'_>) -> T) -> Vec<T> {
        let items = self.list(key);
        items
            .into_iter()
            .enumerate()
            .filter_map(|(i, item)| self.nested(item, &format!("{key} {}", i + 1), &read))
            .collect()
    }

    fn finish(&mut self) {
        let left: Vec<String> = self.table.keys().cloned().collect();
        for key in left {
            self.say(&format!("`{key}` is not a field that is known"));
        }
    }
}

fn login(r: &mut Read<'_>) -> Login {
    match r.text("kind").as_str() {
        "interactive_command" => {
            let argv = r.texts("argv");
            if argv.is_empty() {
                r.say("`argv` names no command");
            }
            Login::InteractiveCommand { argv }
        }
        "browser_code" => Login::BrowserCode {
            start_url: r.address("start_url"),
        },
        other => {
            if other != "secret" && !other.is_empty() {
                r.wrong("kind", "one of secret, interactive_command, browser_code");
            }
            let fields = r.each("fields", |f| SecretField {
                name: f.text("name"),
                label: f.text("label"),
            });
            for field in &fields {
                let plain = |c: char| c.is_ascii_lowercase() || c == '_';
                if !field.name.chars().all(plain) {
                    r.say("a field's name is lower-case letters and `_`");
                }
            }
            Login::Secret { fields }
        }
    }
}

fn probe(r: &mut Read<'_>) -> (Probe, String) {
    let kind = r.text("kind");
    let says = r.text("says");
    let probe = match kind.as_str() {
        "http" => {
            let headers = r.list("headers");
            let count = headers.len();
            let headers: Vec<[String; 2]> = headers
                .into_iter()
                .filter_map(|pair| match pair.as_array().map(Vec::as_slice) {
                    Some([Value::String(name), Value::String(value)]) => {
                        Some([name.clone(), value.clone()])
                    }
                    _ => None,
                })
                .collect();
            if headers.len() != count {
                r.wrong("headers", "a list of [name, value] pairs");
            }
            Probe::Http {
                url: r.address("url"),
                auth_header: r.text("auth_header"),
                auth_prefix: r.loose("auth_prefix"),
                headers,
                identity_pointer: r.loose("identity_pointer"),
                list_pointer: r.loose("list_pointer"),
                list_key: r.loose("list_key"),
                scopes_header: r.loose("scopes_header"),
            }
        }
        "program" => {
            let argv = r.texts("argv");
            if argv.is_empty() {
                r.say("`argv` names no command");
            }
            Probe::Program { argv }
        }
        other => {
            if other != "none" && !other.is_empty() {
                r.wrong("kind", "one of http, program, none");
            }
            Probe::None
        }
    };
    (probe, says)
}

fn option(r: &mut Read<'_>, adapter: &str, kind: OptionKind) -> AuthOption {
    let id = r.text("id");
    if !id.is_empty() && !id.starts_with(&format!("{adapter}.")) {
        r.say("`id` starts with the adapter's name and a dot");
    }
    let mode = r.word("mode", &Mode::ALL, Mode::None);
    let terms = r.sub("terms", |t| Terms {
        note: t.loose("note"),
        link: t.address("link"),
    });
    let login = r.needed("login", login);
    let (probe, probe_says) = r
        .needed("probe", probe)
        .unwrap_or((Probe::None, String::new()));
    let revoke_hint = r.needed("revoke_hint", |h| RevokeHint {
        page: h.loose("page"),
        menu_path: h.text("menu_path"),
    });
    let revoke_hint = revoke_hint.unwrap_or(RevokeHint {
        page: String::new(),
        menu_path: String::new(),
    });
    let login = login.unwrap_or(Login::Secret { fields: Vec::new() });
    if mode != Mode::None {
        if !revoke_hint.page.starts_with("https://") {
            r.say("`revoke_hint` needs a page, an https address");
        }
        if probe == Probe::None {
            r.say("`probe` must be able to test what is signed in to");
        }
        if matches!(&login, Login::Secret { fields } if fields.len() != 1) {
            r.say("`login` of the secret kind asks for exactly one value");
        }
    }
    let expiry = [
        (Expiry::FromProbe, "from_probe"),
        (Expiry::Ask, "ask"),
        (Expiry::None, "none"),
    ];
    let recommended = match r.take("recommended") {
        None => false,
        Some(Value::Boolean(yes)) => yes,
        Some(_) => {
            r.wrong("recommended", "true or false");
            false
        }
    };
    let parallel = r.number("parallel").and_then(|n| {
        let held = u32::try_from(n).ok();
        if held.is_none() {
            r.wrong("parallel", "a smaller number");
        }
        held
    });
    AuthOption {
        id,
        adapter: adapter.to_string(),
        kind,
        provider: r.text("provider"),
        mode,
        label: r.text("label"),
        summary: r.text("summary"),
        how_to: r.loose("how_to"),
        recommended,
        not_yet: r.optional("not_yet"),
        terms,
        login,
        probe,
        probe_says,
        revoke_hint,
        expiry: r.word("expiry", &expiry, Expiry::None),
        hosts: r.texts("hosts"),
        env: r.loose("env"),
        token_shapes: r.texts("token_shapes"),
        parallel,
    }
}

fn program(r: &mut Read<'_>) -> Program {
    let name = r.text("name");
    let version = r.text("version");
    let platforms = r.each("platform", |p| {
        let row = Platform {
            id: p.text("id"),
            url: p.address("url"),
            size: p.number("size"),
            sha256: p.optional("sha256"),
        };
        if !row.url.contains(&format!("/{version}/")) {
            p.say("`url` is not an address of this version");
        }
        let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
        if let Some(sum) = &row.sha256
            && !(sum.len() == 64 && sum.chars().all(hex))
        {
            p.wrong("sha256", "64 lower-case hex digits");
        }
        row
    });
    for (i, row) in platforms.iter().enumerate() {
        if platforms[..i].iter().any(|before| before.id == row.id) {
            r.say(&format!("the copy for `{}` is declared twice", row.id));
        }
    }
    if platforms.is_empty() {
        r.say("`platform` names no copy");
    }
    Program {
        name,
        version,
        terms_link: r.address("terms_link"),
        checked: r.text("checked"),
        platforms,
    }
}

fn adapter(r: &mut Read<'_>) -> Adapter {
    let name = r.text("adapter");
    let kinds = [
        (OptionKind::Runtime, "runtime"),
        (OptionKind::Forge, "forge"),
    ];
    let kind = r.word("kind", &kinds, OptionKind::Runtime);
    let options = r.list("option");
    let options: Vec<AuthOption> = options
        .into_iter()
        .enumerate()
        .filter_map(|(i, item)| {
            r.nested(item, &format!("option {}", i + 1), |o| {
                option(o, &name, kind)
            })
        })
        .collect();
    if options.is_empty() {
        r.say("there is no `option`");
    }
    Adapter {
        adapter: name,
        kind,
        checked: r.text("checked"),
        notes: r.texts("notes"),
        program: r.sub("program", program),
        models: r.sub("models", |m| Ranking {
            small: m.texts("small"),
            standard: m.texts("standard"),
            large: m.texts("large"),
            reviewer: m.texts("reviewer"),
        }),
        options,
    }
}

pub(crate) fn catalogue(files: &[(&str, &str)]) -> Result<Catalogue, Vec<String>> {
    let mut problems = Vec::new();
    let mut adapters: Vec<Adapter> = Vec::new();
    for (file, text) in files {
        let table = match text.parse::<Table>() {
            Ok(table) => table,
            Err(e) => {
                let before = e.span().and_then(|span| text.get(..span.start));
                let line = before.map_or(1, |b| b.matches('\n').count() + 1);
                problems.push(format!("{file}: line {line}: {}", e.message()));
                continue;
            }
        };
        let mut read = Read {
            table,
            at: file.to_string(),
            problems: &mut problems,
        };
        let found = adapter(&mut read);
        read.finish();
        adapters.push(found);
    }
    let mut seen: Vec<&str> = Vec::new();
    for found in &adapters {
        let names = std::iter::once(found.adapter.as_str())
            .chain(found.options.iter().map(|o| o.id.as_str()));
        for name in names {
            if seen.contains(&name) {
                problems.push(format!("`{name}` is declared twice"));
            }
            seen.push(name);
        }
    }
    if problems.is_empty() {
        Ok(Catalogue { adapters })
    } else {
        Err(problems)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const GOOD: &str = include_str!("../data/claude-code.toml");

    fn problems(text: &str) -> Vec<String> {
        catalogue(&[("t.toml", text)]).err().unwrap_or_default()
    }

    #[test]
    fn every_problem_is_listed_and_an_unknown_field_is_refused() {
        let text = GOOD
            .replace("checked = \"2026-12-21\"\nnotes", "extra = 1\nnotes")
            .replace("mode = \"api_key\"", "mode = \"magic\"\ncolour = \"red\"")
            .replace("version = \"2.1.352\"", "version = \"3\"\nshade = 2")
            .replace("kind = \"program\"", "kind = \"guess\"");
        let found = problems(&text).join("\n");
        for wanted in [
            "`extra` is not a field",
            "`colour` is not a field",
            "`shade` is not a field",
            "`checked` is missing",
            "`mode` must be one of",
            "`url` is not an address of this version",
            "`kind` must be one of http",
        ] {
            assert!(found.contains(wanted), "{wanted}: {found}");
        }
    }

    #[test]
    fn the_browser_sign_in_reads_and_bad_values_do_not() {
        let start = "kind = \"browser_code\"\nstart_url = \"https://example.com/a\"";
        let argv = "kind = \"interactive_command\"\nargv = [\"claude\", \"auth\", \"login\"]";
        let text = GOOD.replace(argv, start);
        assert!(text.contains(start) && problems(&text).is_empty());
        let text = GOOD.replace(argv, "kind = \"browser_code\"\nstart_url = \"ftp://x\"");
        assert_eq!(problems(&text).len(), 1);
        let text = GOOD.replace("parallel = 1", "parallel = 0\nnot_yet = \"\"");
        assert_eq!(problems(&text).len(), 2);
        let twice = catalogue(&[("a", GOOD), ("b", GOOD)]).unwrap_err();
        assert!(
            twice.iter().any(|p| p.contains("declared twice")),
            "{twice:?}"
        );
        assert!(problems("adapter = ")[0].contains("line 1"));
    }

    #[test]
    fn a_limit_too_large_to_hold_and_a_second_copy_of_a_platform_are_refused() {
        let text = GOOD.replace("parallel = 1", "parallel = 4294967296");
        assert_eq!(problems(&text).len(), 1, "{:?}", problems(&text));
        let text = GOOD.replace("id = \"linux-arm64\"", "id = \"linux-x64\"");
        let found = problems(&text).join("\n");
        assert!(found.contains("declared twice"), "{found}");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(512))]

        #[test]
        fn fuzz_the_loader_takes_any_text(text in ".{0,400}") {
            let _ = catalogue(&[("t", &text)]);
        }

        #[test]
        fn fuzz_the_loader_takes_a_damaged_file(at in 0..GOOD.len(), cut in 0..200usize, put in "[\\[\\]={}\"a-z0-9 \n.]{0,20}") {
            let mut bytes = GOOD.as_bytes().to_vec();
            let end = (at + cut).min(bytes.len());
            bytes.splice(at..end, put.into_bytes());
            let _ = catalogue(&[("t", &String::from_utf8_lossy(&bytes))]);
        }
    }
}
