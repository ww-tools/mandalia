//! The answers file of `10-installer.md` section 8. It is read once, here, into
//! the typed `Answers` that the wizard and `--defaults` also produce; past this
//! point nothing looks at text again.
//!
//! An AI account names a runtime, a provider and a way of signing in; a code host
//! names a kind and a way of signing in. Both must be a row the provider
//! catalogue offers. The credential is a reference (`env:`, `file:`, `secret:`),
//! never the value: a value written there is refused, and no message repeats it.

use crate::catalogue::{AuthOption, Catalogue};
use crate::model::{
    AccountAnswers, Answers, DependencyAnswers, FolderAnswers, InstanceAnswers, LookAnswers,
    OptionKind, ProfileAnswers, ProjectAnswers, ProveAnswers, RunnerAnswers, SCHEMA, check_schema,
};
use serde::Deserialize;

/// What the file holds. Unknown keys are refused: a misspelt key must not be
/// silently ignored, and the old `option = "..."` form is one of them.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FileAnswers {
    schema: Option<u32>,
    folders: FolderAnswers,
    instance: InstanceAnswers,
    dependencies: DependencyAnswers,
    runtime_account: Vec<FileRuntime>,
    forge: Vec<FileForge>,
    profiles: ProfileAnswers,
    runner: RunnerAnswers,
    look: LookAnswers,
    prove: ProveAnswers,
    project: ProjectAnswers,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FileRuntime {
    id: String,
    runtime: String,
    provider: String,
    auth: String,
    accept_terms: bool,
    /// For a mode that holds a key.
    api_key: String,
    /// For a mode that holds a long-lived login.
    credentials: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct FileForge {
    id: String,
    kind: String,
    auth: String,
    accept_terms: bool,
    token: String,
}

/// The catalogue row an account names, or why there is none.
fn row<'a>(
    catalogue: &'a Catalogue,
    kind: OptionKind,
    adapter: &str,
    provider: &str,
    auth: &str,
) -> Option<&'a AuthOption> {
    catalogue.option.iter().find(|row| {
        row.kind == kind
            && row.adapter == adapter
            && row.mode == auth
            && (provider.is_empty() || row.provider == provider)
    })
}

fn runtime_account(
    catalogue: &Catalogue,
    index: usize,
    file: FileRuntime,
) -> Result<AccountAnswers, String> {
    let place = format!("runtime account {}", index + 1);
    let Some(option) = row(
        catalogue,
        OptionKind::Runtime,
        &file.runtime,
        &file.provider,
        &file.auth,
    ) else {
        return Err(format!(
            "{place}: this version offers no such combination of runtime, provider and auth"
        ));
    };
    // The key that holds the reference is the one the catalogue row names.
    let (own, other) = match option.config_key.as_str() {
        "credentials" => (file.credentials, file.api_key),
        _ => (file.api_key, file.credentials),
    };
    if !other.is_empty() {
        return Err(format!(
            "{place}: this way of signing in keeps its reference under `{}`",
            option.config_key
        ));
    }
    Ok(AccountAnswers {
        id: file.id,
        option: option.id.clone(),
        accept_terms: file.accept_terms,
        secret: own,
    })
}

fn forge_account(
    catalogue: &Catalogue,
    index: usize,
    file: FileForge,
) -> Result<AccountAnswers, String> {
    let place = format!("code host {}", index + 1);
    let Some(option) = row(catalogue, OptionKind::Forge, &file.kind, "", &file.auth) else {
        return Err(format!(
            "{place}: this version offers no such kind of code host and way of signing in"
        ));
    };
    Ok(AccountAnswers {
        id: file.id,
        option: option.id.clone(),
        accept_terms: file.accept_terms,
        secret: file.token,
    })
}

/// The accounts that read, with the reason for each that did not.
fn keep_good(
    list: impl Iterator<Item = Result<AccountAnswers, String>>,
    problems: &mut Vec<String>,
) -> Vec<AccountAnswers> {
    let mut kept = Vec::new();
    for item in list {
        match item {
            Ok(account) => kept.push(account),
            Err(e) => problems.push(e),
        }
    }
    kept
}

impl Answers {
    /// Reads an answers file. Every message says where, never what: a file may
    /// hold a secret pasted where a reference belongs.
    pub fn from_toml(text: &str, catalogue: &Catalogue) -> Result<Answers, String> {
        // A file from a newer release may hold keys this one does not know, so
        // its number is read first and the refusal says why.
        let newer = text
            .parse::<toml::Table>()
            .ok()
            .and_then(|table| table.get("schema").and_then(toml::Value::as_integer))
            .and_then(|n| u32::try_from(n).ok());
        if let Some(found) = newer {
            check_schema("The answers file", found)?;
        }
        let file: FileAnswers = toml::from_str(text).map_err(|e| match e.span() {
            Some(span) => {
                let line = text
                    .get(..span.start)
                    .map_or(0, |before| before.matches('\n').count())
                    + 1;
                format!("answers file: cannot be read near line {line}")
            }
            None => "answers file: cannot be read".to_string(),
        })?;
        let mut problems = Vec::new();
        let runtime = keep_good(
            file.runtime_account
                .into_iter()
                .enumerate()
                .map(|(i, f)| runtime_account(catalogue, i, f)),
            &mut problems,
        );
        let forge = keep_good(
            file.forge
                .into_iter()
                .enumerate()
                .map(|(i, f)| forge_account(catalogue, i, f)),
            &mut problems,
        );
        let answers = Answers {
            schema: file.schema.unwrap_or(SCHEMA),
            folders: file.folders,
            instance: file.instance,
            dependencies: file.dependencies,
            runtime_account: runtime,
            forge,
            runner: file.runner,
            profiles: file.profiles,
            look: file.look,
            prove: file.prove,
            project: file.project,
        };
        problems.extend(answers.problems());
        if problems.is_empty() {
            Ok(answers)
        } else {
            Err(problems.join("; "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANARY: &str = "sk-canary-0123456789";

    fn catalogue() -> Catalogue {
        Catalogue::load().unwrap()
    }

    fn read(text: &str) -> Result<Answers, String> {
        Answers::from_toml(text, &catalogue())
    }

    #[test]
    fn the_example_of_the_spec_reads() {
        let answers = read(
            r#"
schema = 1

[folders]
install = ""
projects = ""
repositories = []

[instance]
name = "home"
listen = "127.0.0.1:7700"

[dependencies]
install_missing = false

[[runtime_account]]
id = "main"
runtime = "claude-code"
provider = "anthropic-api"
auth = "api_key"
accept_terms = true
api_key = "env:MANDALIA_SETUP_RUNTIME_KEY"

[profiles]
small = "a-small-model"

[[forge]]
id = "github"
kind = "github"
auth = "token"
token = "file:/run/secrets/forge_token"

[look]
name = ""
colours = "pink-and-cream"
light = "system"
typefaces = "averia"
text_size = "regular"

[prove]
live_run = false
"#,
        )
        .unwrap();
        assert_eq!(answers.runtime_account[0].option, "claude-code.api_key");
        assert_eq!(
            answers.runtime_account[0].secret,
            "env:MANDALIA_SETUP_RUNTIME_KEY"
        );
        assert_eq!(answers.forge[0].option, "github.token");
        assert_eq!(answers.profiles.small.as_deref(), Some("a-small-model"));
        assert!(answers.runtime_account[0].accept_terms);
    }

    #[test]
    fn a_value_where_a_reference_belongs_is_refused_without_echo() {
        let text = format!(
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"anthropic-api\"\nauth = \"api_key\"\napi_key = \"{CANARY}\"\n\n[[forge]]\nid = \"gh\"\nkind = \"github\"\nauth = \"token\"\ntoken = \"{CANARY}\"\n"
        );
        let error = read(&text).unwrap_err();
        assert!(!error.contains(CANARY), "{error}");
        assert!(error.contains("reference"), "{error}");
        assert_eq!(error.matches("reference").count(), 2, "{error}");
    }

    #[test]
    fn a_broken_answers_file_does_not_echo_its_text() {
        let error = read(&format!("api_key = {CANARY}\n")).unwrap_err();
        assert!(!error.contains(CANARY), "{error}");
        let error = read(&format!("unknown_key = \"{CANARY}\"\n")).unwrap_err();
        assert!(!error.contains(CANARY), "{error}");
        let error = read(&format!(
            "[[runtime_account]]\nid = \"a\"\nruntime = \"{CANARY}\"\n"
        ))
        .unwrap_err();
        assert!(!error.contains(CANARY), "{error}");
        let error = read(&format!("[look]\nlight = \"{CANARY}\"\n")).unwrap_err();
        assert!(!error.contains(CANARY), "{error}");
    }

    #[test]
    fn the_form_of_version_0_3_is_refused() {
        let error = read(
            "[[runtime_account]]\nid = \"main\"\noption = \"claude-code.api_key\"\napi_key = \"env:X\"\n",
        )
        .unwrap_err();
        assert!(error.contains("line"), "{error}");
        assert!(read("[look]\ntheme = \"x\"\nbrand = \"y\"\n").is_err());
    }

    #[test]
    fn an_account_the_catalogue_does_not_offer_is_refused() {
        let error = read(
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"nobody\"\nauth = \"api_key\"\napi_key = \"env:X\"\n",
        )
        .unwrap_err();
        assert!(error.contains("no such combination"), "{error}");
        let error = read(
            "[[forge]]\nid = \"gh\"\nkind = \"github\"\nauth = \"magic\"\ntoken = \"env:X\"\n",
        )
        .unwrap_err();
        assert!(error.contains("no such kind"), "{error}");
    }

    #[test]
    fn the_reference_sits_under_the_key_the_sign_in_mode_names() {
        let error = read(
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"claude-subscription\"\nauth = \"subscription\"\napi_key = \"env:X\"\n",
        )
        .unwrap_err();
        assert!(error.contains("`credentials`"), "{error}");
        let ok = read(
            "[[runtime_account]]\nid = \"main\"\nruntime = \"claude-code\"\nprovider = \"claude-subscription\"\nauth = \"subscription\"\ncredentials = \"env:X\"\naccept_terms = true\n",
        );
        assert!(ok.is_ok(), "{ok:?}");
    }

    #[test]
    fn the_two_accounts_that_are_always_there_cannot_be_added() {
        let error = read(
            "[[runtime_account]]\nid = \"scripted\"\nruntime = \"claude-code\"\nprovider = \"anthropic-api\"\nauth = \"api_key\"\napi_key = \"env:X\"\n",
        )
        .unwrap_err();
        assert!(error.contains("always there"), "{error}");
    }

    #[test]
    fn look_answers_are_checked_in_plain_words() {
        let error = read("[look]\nlight = \"dim\"\ntext_size = \"huge\"\n").unwrap_err();
        assert!(
            error.contains("light: choose one of system, day, lamplight"),
            "{error}"
        );
        assert!(error.contains("text size"), "{error}");
        let long = "x".repeat(41);
        assert!(read(&format!("[look]\nname = \"{long}\"\n")).is_err());
        assert!(read("[look]\nname = \"Wren\"\n").is_ok());
    }

    #[test]
    fn a_model_or_a_live_run_needs_an_account() {
        assert!(read("[profiles]\nsmall = \"m\"\n").is_err());
        assert!(read("[prove]\nlive_run = true\n").is_err());
    }

    #[test]
    fn a_file_from_a_newer_release_is_refused_in_plain_words() {
        let error = read("schema = 99\n[brand_new]\nx = 1\n").unwrap_err();
        assert!(error.contains("newer"), "{error}");
    }

    #[test]
    fn the_parser_never_panics_on_any_text() {
        let strategy = proptest::string::string_regex(
            "[ -~\\n\\t]{0,300}|(\\[\\[?[a-z_.]{0,12}\\]?\\]\\n([a-z_]{1,10} ?= ?(\"[ -~]{0,20}\"|[0-9]{1,5}|true|false|\\[[ -~]{0,10}\\])\\n){0,6}){0,6}",
        )
        .unwrap();
        let catalogue = catalogue();
        proptest::test_runner::TestRunner::default()
            .run(&strategy, |text| {
                let _ = Answers::from_toml(&text, &catalogue);
                Ok(())
            })
            .unwrap();
    }
}
