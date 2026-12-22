//! Reading a file once, at the boundary: text in, a typed `Config` out, with every problem
//! named by its key path.

use crate::def::{Block, D, Def, Form, Need, Schema, Seed};
use crate::keys::{CONFIG, SCHEMA_VERSION};
use crate::model::{Auth, Config, ForgeKind, RuntimeKind};
use crate::value::{check, get_path, set_path, valid_id};
use domain::names::PRODUCT;
use serde_json::{Map, Value as Json};
use std::collections::BTreeSet;
use toml::Value as Toml;

/// A problem or a warning, named by the key it is about. It never repeats a written value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// The key path, such as `limits.max_parallel` or `runtime_account[main].auth`; empty for the whole file.
    pub path: String,
    pub message: String,
}

impl Issue {
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> Issue {
        Issue {
            path: path.into(),
            message: message.into(),
        }
    }
}

impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.path.is_empty() {
            write!(f, "{}", self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

pub type Problem = Issue;
pub type Warning = Issue;

/// The result of reading a file. Use `config` only when `problems` is empty; otherwise it is the
/// best reading there was, with defaults where a value was refused.
#[derive(Clone, Debug)]
pub struct Parsed {
    pub config: Config,
    pub warnings: Vec<Warning>,
    pub problems: Vec<Problem>,
}

/// What reading a table of text gave, before it becomes a typed value.
pub(crate) struct Filled {
    pub json: Json,
    pub problems: Vec<Issue>,
    pub warnings: Vec<Issue>,
}

fn toml_get<'a>(table: &'a toml::Table, path: &str) -> Option<&'a Toml> {
    let mut parts = path.split('.');
    let mut cur = table.get(parts.next()?)?;
    for part in parts {
        let Toml::Table(t) = cur else {
            return None;
        };
        cur = t.get(part)?;
    }
    Some(cur)
}

fn newer_schema(table: &toml::Table) -> Option<Issue> {
    let Some(Toml::Integer(n)) = table.get("schema") else {
        return None;
    };
    (*n > SCHEMA_VERSION).then(|| {
        Issue::new(
            "schema",
            format!(
                "This file was written by a newer version of {PRODUCT} (file layout {n}); this version understands layout {SCHEMA_VERSION} and older. Update {PRODUCT}, or put back an earlier copy of the file."
            ),
        )
    })
}

fn fill_scalars(schema: &Schema, table: &toml::Table, f: &mut Filled) {
    for def in schema.defs {
        match toml_get(table, def.path) {
            Some(v) => match check(def, v) {
                Ok(j) => set_path(&mut f.json, def.path, j),
                Err(m) => {
                    f.problems.push(Issue::new(def.path, m));
                    if let Some(j) = def.default.to_json() {
                        set_path(&mut f.json, def.path, j);
                    }
                }
            },
            None => {
                if let Some(j) = def.default.to_json() {
                    set_path(&mut f.json, def.path, j);
                }
            }
        }
    }
}

/// The element a seed stands for: field defaults, then the seed's own values, then its id.
fn seeded(block: &Block, seed_id: &str, set: &[(&str, D)]) -> Json {
    let mut obj = Map::new();
    for def in block.fields {
        if let Some(j) = def.default.to_json() {
            obj.insert(def.key().to_string(), j);
        }
    }
    for (key, d) in set {
        if let Some(j) = d.to_json() {
            obj.insert((*key).to_string(), j);
        }
    }
    if block.form == Form::Array {
        obj.insert("id".to_string(), Json::String(seed_id.to_string()));
    }
    Json::Object(obj)
}

/// The element as the file wrote it. A key it leaves out takes the default of the key, except
/// for a named block that is seeded (`profiles.small`): there it takes the seed's own value, so
/// that stating one key of an effort does not reset its other numbers.
fn fill_element(
    block: &Block,
    tbl: &toml::Table,
    label: &str,
    seed_of: Option<&Seed>,
    f: &mut Filled,
) -> Json {
    let seeded_values = seed_of
        .filter(|_| block.form == Form::Map)
        .map(|seed| seeded(block, seed.id, seed.set));
    let scripted = matches!(tbl.get("runtime"), Some(Toml::String(s)) if s == "scripted");
    let mut obj = Map::new();
    for def in block.fields {
        let path = format!("{label}.{}", def.key());
        match tbl.get(def.key()) {
            Some(v) => match check(def, v) {
                Ok(j) => {
                    obj.insert(def.key().to_string(), j);
                }
                Err(m) => {
                    f.problems.push(Issue::new(path, m));
                    if let Some(j) = def.default.to_json() {
                        obj.insert(def.key().to_string(), j);
                    }
                }
            },
            None => {
                let from_seed = seeded_values.as_ref().and_then(|s| s.get(def.key()));
                if let Some(j) = from_seed {
                    obj.insert(def.key().to_string(), j.clone());
                } else if let Some(j) = def.default.to_json() {
                    obj.insert(def.key().to_string(), j);
                } else if def.need == Need::Required
                    || (def.need == Need::UnlessScripted && !scripted)
                {
                    f.problems
                        .push(Issue::new(path, "must be stated; it has no default"));
                }
            }
        }
    }
    for key in tbl.keys() {
        if block.field(key).is_none() && !(block.form == Form::Map && key == "id") {
            f.warnings.push(Issue::new(
                format!("{label}.{key}"),
                "is not a key mandalia knows and is ignored",
            ));
        }
    }
    Json::Object(obj)
}

fn element_label(block: &Block, index: usize, tbl: &toml::Table) -> String {
    match tbl.get("id") {
        Some(Toml::String(id)) if valid_id(id) => format!("{}[{id}]", block.name),
        _ => format!("{}[#{}]", block.name, index + 1),
    }
}

fn fill_array_block(block: &Block, table: &toml::Table, f: &mut Filled) {
    let mut out: Vec<Json> = Vec::new();
    match table.get(block.name) {
        None => {}
        Some(Toml::Array(items)) => {
            for (i, item) in items.iter().enumerate() {
                if let Toml::Table(t) = item {
                    let label = element_label(block, i, t);
                    out.push(fill_element(block, t, &label, None, f));
                } else {
                    f.problems.push(Issue::new(
                        block.name,
                        "every item must be a block written as [[name]]",
                    ));
                }
            }
        }
        Some(
            Toml::Table(_)
            | Toml::String(_)
            | Toml::Integer(_)
            | Toml::Float(_)
            | Toml::Boolean(_)
            | Toml::Datetime(_),
        ) => {
            f.problems.push(Issue::new(
                block.name,
                format!("must be written as [[{}]] blocks", block.name),
            ));
        }
    }
    for seed in block.seed {
        if !out
            .iter()
            .any(|e| e.get("id").and_then(Json::as_str) == Some(seed.id))
        {
            out.push(seeded(block, seed.id, seed.set));
        }
    }
    // Sorted by id, so the same settings read the same whatever order the file lists them in.
    out.sort_by(|a, b| {
        a.get("id")
            .and_then(Json::as_str)
            .cmp(&b.get("id").and_then(Json::as_str))
    });
    if let Json::Object(root) = &mut f.json {
        root.insert(block.name.to_string(), Json::Array(out));
    }
}

fn fill_map_block(block: &Block, table: &toml::Table, f: &mut Filled) {
    let mut out: Map<String, Json> = Map::new();
    match table.get(block.name) {
        None => {}
        Some(Toml::Table(entries)) => {
            for (name, item) in entries {
                let label = format!("{}.{name}", block.name);
                if !valid_id(name) {
                    f.problems.push(Issue::new(label, "the name must be a short name: lowercase letters, digits, `-` and `_`, starting with a letter"));
                } else if let Toml::Table(t) = item {
                    let seed = block.seed.iter().find(|s| s.id == name.as_str());
                    let j = fill_element(block, t, &label, seed, f);
                    out.insert(name.clone(), j);
                } else {
                    f.problems.push(Issue::new(label, "must be a table"));
                }
            }
        }
        Some(
            Toml::Array(_)
            | Toml::String(_)
            | Toml::Integer(_)
            | Toml::Float(_)
            | Toml::Boolean(_)
            | Toml::Datetime(_),
        ) => {
            f.problems.push(Issue::new(
                block.name,
                format!("must be written as [{}.<name>] tables", block.name),
            ));
        }
    }
    for seed in block.seed {
        if !out.contains_key(seed.id) {
            out.insert(seed.id.to_string(), seeded(block, seed.id, seed.set));
        }
    }
    if let Json::Object(root) = &mut f.json {
        root.insert(block.name.to_string(), Json::Object(out));
    }
}

fn warn_unknown(schema: &Schema, table: &toml::Table, prefix: &str, f: &mut Filled) {
    for (key, value) in table {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        let known_key = schema.defs.iter().any(|d| d.path == path);
        let known_block = prefix.is_empty() && schema.block(key).is_some();
        let known_table = schema
            .defs
            .iter()
            .any(|d| d.path.starts_with(&format!("{path}.")));
        if known_key || known_block {
            continue;
        }
        match value {
            Toml::Table(t) if known_table => warn_unknown(schema, t, &path, f),
            // A table of keys written as one value: its keys would silently take their defaults.
            Toml::Array(_)
            | Toml::String(_)
            | Toml::Integer(_)
            | Toml::Float(_)
            | Toml::Boolean(_)
            | Toml::Datetime(_)
                if known_table =>
            {
                f.problems.push(Issue::new(
                    path.clone(),
                    format!("must be a table of keys written as [{path}]"),
                ));
            }
            Toml::Table(_)
            | Toml::Array(_)
            | Toml::String(_)
            | Toml::Integer(_)
            | Toml::Float(_)
            | Toml::Boolean(_)
            | Toml::Datetime(_) => {
                f.warnings.push(Issue::new(
                    path,
                    "is not a key mandalia knows and is ignored",
                ));
            }
        }
    }
}

/// Read a table against a schema: check every value, fill defaults, collect problems and warnings.
pub(crate) fn fill(schema: &Schema, table: &toml::Table) -> Filled {
    let mut f = Filled {
        json: Json::Object(Map::new()),
        problems: Vec::new(),
        warnings: Vec::new(),
    };
    let empty = toml::Table::new();
    let table = if let Some(problem) = newer_schema(table) {
        f.problems.push(problem);
        &empty
    } else {
        table
    };
    fill_scalars(schema, table, &mut f);
    for block in schema.blocks {
        match block.form {
            Form::Array => fill_array_block(block, table, &mut f),
            Form::Map => fill_map_block(block, table, &mut f),
        }
    }
    warn_unknown(schema, table, "", &mut f);
    f
}

/// Parse text that is TOML, or say where it is not.
pub(crate) fn read_table(text: &str) -> Result<toml::Table, Issue> {
    text.parse::<toml::Table>().map_err(|e| {
        let line = e
            .span()
            .and_then(|s| text.get(..s.start))
            .map_or(1, |before| before.matches('\n').count() + 1);
        Issue::new(
            "",
            format!("The file is not valid TOML (line {line}): {}.", e.message()),
        )
    })
}

/// The typed value for a filled document. On the unreachable case that the stored form does not
/// fit the types, a problem is added and the defaults of the types are used.
pub(crate) fn typed<T: serde::de::DeserializeOwned + Default>(
    json: Json,
    problems: &mut Vec<Issue>,
) -> T {
    match serde_json::from_value::<T>(json) {
        Ok(v) => v,
        Err(e) => {
            problems.push(Issue::new("", format!("Internal error: the settings do not fit their types ({e}). This is a bug in {PRODUCT}.")));
            T::default()
        }
    }
}

fn duplicates<'a>(ids: impl Iterator<Item = &'a str>, kind: &str, out: &mut Vec<Issue>) {
    let mut seen = BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            out.push(Issue::new(
                format!("{kind}[{id}].id"),
                "is used by more than one block; every name must be different",
            ));
        }
    }
}

/// Rules that look at more than one key.
pub(crate) fn cross_check(c: &Config) -> Vec<Problem> {
    let mut out = Vec::new();
    duplicates(
        c.runtime_account.iter().map(|a| a.id.as_str()),
        "runtime_account",
        &mut out,
    );
    duplicates(c.forge.iter().map(|f| f.id.as_str()), "forge", &mut out);
    duplicates(c.project.iter().map(|p| p.id.as_str()), "project", &mut out);
    for (name, p) in &c.profiles {
        if !c.runtime_account.iter().any(|a| a.id == p.account) {
            out.push(Issue::new(
                format!("profiles.{name}.account"),
                format!("names the account `{}`, which is not defined", p.account),
            ));
        }
    }
    for a in &c.runtime_account {
        let label = format!("runtime_account[{}]", a.id);
        if a.runtime == RuntimeKind::ClaudeCode && a.provider.is_none() {
            out.push(Issue::new(
                format!("{label}.provider"),
                "must be stated for this runtime",
            ));
        }
        if a.auth == Some(Auth::ApiKey) && a.api_key.is_none() {
            out.push(Issue::new(
                format!("{label}.api_key"),
                "must be a reference when the account signs in with a key",
            ));
        }
        if a.auth == Some(Auth::Subscription) && a.credentials.is_none() {
            out.push(Issue::new(
                format!("{label}.credentials"),
                "must be a reference when the account signs in with a login",
            ));
        }
    }
    for f in &c.forge {
        if f.kind == ForgeKind::Github && f.token.is_none() {
            out.push(Issue::new(
                format!("forge[{}].token", f.id),
                "must be a reference for this kind of code host",
            ));
        }
    }
    let p = &c.policy;
    if !(p.work_failures_escalate_at < p.work_failures_diagnose_at
        && p.work_failures_diagnose_at < p.work_failures_park_at)
    {
        out.push(Issue::new(
            "policy.work_failures_park_at",
            "the three counts must rise: escalate_at, then diagnose_at, then park_at",
        ));
    }
    out
}

/// Read `config.toml`. Unknown keys are warnings, never errors (L25); a bad value is a problem
/// with its key path; a missing key takes its default.
pub fn parse(text: &str) -> Parsed {
    let table = match read_table(text) {
        Ok(t) => t,
        Err(problem) => {
            let f = fill(&CONFIG, &toml::Table::new());
            let mut problems = vec![problem];
            let config = typed::<Config>(f.json, &mut problems);
            return Parsed {
                config,
                warnings: Vec::new(),
                problems,
            };
        }
    };
    let Filled {
        json,
        mut problems,
        warnings,
    } = fill(&CONFIG, &table);
    let config = typed::<Config>(json, &mut problems);
    if problems.is_empty() {
        problems.extend(cross_check(&config));
    }
    Parsed {
        config,
        warnings,
        problems,
    }
}

impl Config {
    /// The configuration of `setup --defaults`: every profile on the `scripted` account, the
    /// `local` forge, the built-in runner.
    pub fn defaults() -> Config {
        parse("").config
    }

    /// The stored form, one value for each key path (used by fingerprints, rendering and tests).
    pub(crate) fn to_json(&self) -> Json {
        serde_json::to_value(self).unwrap_or(Json::Null)
    }

    /// The value of one plain key in the stored form.
    pub fn get(&self, path: &str) -> Option<Json> {
        get_path(&self.to_json(), path).cloned()
    }
}

/// A key's definition by its path; `def_of("limits.max_parallel")`.
pub(crate) fn def_of(path: &str) -> Option<&'static Def> {
    CONFIG.find(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_is_valid_and_gives_the_setup_defaults() {
        let p = parse("");
        assert_eq!(p.problems, vec![]);
        assert_eq!(p.warnings, vec![]);
        assert_eq!(p.config.schema, 1);
        assert_eq!(p.config.runtime_account.len(), 1);
        assert_eq!(p.config.runtime_account[0].id, "scripted");
        assert_eq!(p.config.forge[0].id, "local");
        assert_eq!(p.config.profiles.len(), 4);
        assert!(p.config.profiles.values().all(|p| p.account == "scripted"));
        assert_eq!(p.config.profiles["small"].max_turns, 150);
        assert_eq!(p.config.profiles["large"].timeout_minutes, 90);
        assert_eq!(p.config.instance.port, 7700);
    }

    #[test]
    fn l25_unknown_keys_are_warnings_never_errors() {
        let p = parse(
            "[limits]\nmax_parallel = 3\nfuture_key = 1\n[flags]\nx = true\n[[forge]]\nid = \"local\"\nkind = \"local\"\nwhat = 1\n",
        );
        assert_eq!(p.problems, vec![]);
        let paths: Vec<_> = p.warnings.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(
            paths,
            vec!["forge[local].what", "flags", "limits.future_key"]
        );
        assert_eq!(p.config.limits.max_parallel, 3);
    }

    #[test]
    fn a_file_from_a_newer_schema_is_refused_in_plain_words() {
        let p = parse("schema = 2\n[limits]\nmax_parallel = 3\n");
        assert_eq!(p.problems.len(), 1);
        assert_eq!(p.problems[0].path, "schema");
        assert!(p.problems[0].message.contains("newer version"));
        assert!(p.problems[0].message.contains("Update"));
    }

    #[test]
    fn invalid_values_are_problems_with_the_key_path() {
        let p = parse(
            "[limits]\nmax_parallel = 0\nper_project = \"two\"\n[budget]\nreserve_for_human_percent = 101\n",
        );
        let paths: Vec<_> = p.problems.iter().map(|w| w.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "limits.max_parallel",
                "limits.per_project",
                "budget.reserve_for_human_percent"
            ]
        );
    }

    #[test]
    fn a_value_where_a_reference_belongs_is_refused_and_never_echoed() {
        let secret = "sk-live-abc123SECRET";
        let text = format!(
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"x\"\nauth = \"api_key\"\napi_key = \"{secret}\"\n"
        );
        let p = parse(&text);
        assert!(
            p.problems
                .iter()
                .any(|i| i.path == "runtime_account[main].api_key")
        );
        for i in p.problems.iter().chain(p.warnings.iter()) {
            assert!(!i.to_string().contains(secret), "{i}");
        }
        let ok = parse(&text.replace(secret, "secret:runtime.main.api_key"));
        assert_eq!(ok.problems, vec![]);
    }

    #[test]
    fn auth_has_no_default_except_on_the_scripted_account() {
        let p = parse(
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"x\"\n",
        );
        assert!(p.problems.iter().any(
            |i| i.path == "runtime_account[main].auth" && i.message.contains("must be stated")
        ));
        let p = parse("[[runtime_account]]\nid = \"s\"\nruntime = \"scripted\"\n");
        assert_eq!(p.problems, vec![]);
    }

    #[test]
    fn toml_errors_name_the_line_and_do_not_quote_the_text() {
        let p = parse("a = 1\nb = = \"sk-secret\"\n");
        assert_eq!(p.problems.len(), 1);
        assert!(p.problems[0].message.contains("line 2"));
        assert!(!p.problems[0].message.contains("sk-secret"));
    }

    #[test]
    fn cross_rules_name_the_key() {
        let p = parse("[profiles.small]\naccount = \"nobody\"\n");
        assert!(
            p.problems
                .iter()
                .any(|i| i.path == "profiles.small.account")
        );
        let p = parse("[policy]\nwork_failures_park_at = 2\n");
        assert!(
            p.problems
                .iter()
                .any(|i| i.path == "policy.work_failures_park_at")
        );
        let p = parse(
            "[[forge]]\nid = \"a\"\nkind = \"local\"\n[[forge]]\nid = \"a\"\nkind = \"local\"\n",
        );
        assert!(p.problems.iter().any(|i| i.path == "forge[a].id"));
    }

    #[test]
    fn stating_one_key_of_an_effort_keeps_its_other_numbers() {
        let p = parse("[profiles.small]\nmodel = \"m-2\"\n");
        assert_eq!(p.problems, vec![]);
        let small = &p.config.profiles["small"];
        assert_eq!(
            (small.model.as_str(), small.max_turns, small.timeout_minutes),
            ("m-2", 150, 30),
            "the numbers of the seeded effort stay"
        );
        let large = &parse("[profiles.large]\nmodel = \"m-3\"\n").config.profiles["large"];
        assert_eq!((large.max_turns, large.timeout_minutes), (300, 90));
    }

    #[test]
    fn money_accepts_whole_and_fractional_units() {
        let p = parse("[budget.ticket_cost_ceiling]\nsmall = 2.5\nlarge = 30\n");
        assert_eq!(p.problems, vec![]);
        assert_eq!(p.config.budget.ticket_cost_ceiling.small.0, 2_500_000);
        assert_eq!(p.config.budget.ticket_cost_ceiling.large.0, 30_000_000);
    }

    #[test]
    fn an_unquoted_timestamp_is_accepted() {
        let p = parse("[budget]\nself_work_sprint_until = 2027-01-10T00:00:00Z\n");
        assert_eq!(p.problems, vec![]);
        assert_eq!(
            p.config.budget.self_work_sprint_until.as_deref(),
            Some("2027-01-10T00:00:00Z")
        );
    }
}
