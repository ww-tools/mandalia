//! `config.toml` from the answers.

use crate::folders::repositories;
use crate::model::{Answers, OptionKind};
use crate::steps::Tables;
use config::{Auth, Config, Forge, ForgeKind, ProjectFolder, RuntimeAccount, RuntimeKind};
use serde::de::DeserializeOwned;
use std::net::SocketAddr;

/// One value of a one-of key, from the word an adapter's file writes.
fn choice<T: DeserializeOwned>(word: &str, what: &str) -> Result<T, String> {
    serde_json::from_value(serde_json::Value::String(word.to_string()))
        .map_err(|_| format!("{what} is not one this version knows"))
}

/// Every account of a kind, in the order of their ids.
fn by_id(answers: &Answers, kind: OptionKind) -> Vec<&crate::model::AccountAnswers> {
    let mut list: Vec<_> = answers.accounts(kind).iter().collect();
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

fn runtime_accounts(answers: &Answers, tables: &Tables, config: &mut Config) -> Result<(), String> {
    for account in by_id(answers, OptionKind::Runtime) {
        let option = tables
            .catalogue
            .find(&account.option)
            .filter(|o| !o.always_on() && o.kind == OptionKind::Runtime)
            .ok_or_else(|| {
                format!(
                    "account \"{}\": its way of signing in is not offered",
                    account.id
                )
            })?;
        let mut block = RuntimeAccount {
            id: account.id.clone(),
            runtime: choice::<RuntimeKind>(&option.adapter, "the runtime")?,
            provider: Some(option.provider.clone()),
            auth: Some(choice::<Auth>(
                option.mode.as_str(),
                "the way of signing in",
            )?),
            ..RuntimeAccount::default()
        };
        // A sign-in the program keeps has no reference.
        if option.secret_field().is_some() {
            block.api_key = Some(account.secret.clone());
        }
        config.runtime_account.push(block);
    }
    Ok(())
}

fn forges(answers: &Answers, tables: &Tables, config: &mut Config) -> Result<(), String> {
    for account in by_id(answers, OptionKind::Forge) {
        let option = tables
            .catalogue
            .find(&account.option)
            .filter(|o| !o.always_on() && o.kind == OptionKind::Forge)
            .ok_or_else(|| {
                format!(
                    "code host \"{}\": its way of signing in is not offered",
                    account.id
                )
            })?;
        config.forge.push(Forge {
            id: account.id.clone(),
            kind: choice::<ForgeKind>(&option.adapter, "the kind of code host")?,
            token: Some(account.secret.clone()),
            api_url: None,
        });
    }
    Ok(())
}

/// The efforts: a model the person named runs on the first account, by id.
fn profiles(answers: &Answers, config: &mut Config) {
    let first = by_id(answers, OptionKind::Runtime)
        .first()
        .map(|account| account.id.clone());
    for (name, model) in answers.profiles.given() {
        if let (Some(profile), Some(account)) = (config.profiles.get_mut(name), &first) {
            profile.account = account.clone();
            profile.model = model.to_string();
        }
    }
}

/// The settings, and the places the answers themselves name, as a whole
/// `Config`. Every key not named by an answer keeps the default of the release.
/// The one place the answers leave open, the folder for new projects when none
/// is chosen, is set by the caller, which knows the computer.
pub fn render_settings(answers: &Answers, tables: &Tables) -> Result<Config, String> {
    let mut config = Config::defaults();
    config.instance.name = answers.instance.name.clone();
    if let Ok(address) = answers.instance.listen.parse::<SocketAddr>() {
        config.instance.port = address.port();
    }
    config.limits.max_parallel = u32::from(answers.instance.parallel_steps);
    config.runner.builtin.capacity = u32::from(answers.runner.capacity);
    if !answers.folders.projects.is_empty() {
        config.projects.home = answers.folders.projects.clone();
    }
    runtime_accounts(answers, tables, &mut config)?;
    forges(answers, tables, &mut config)?;
    profiles(answers, &mut config);
    config.project = repositories(answers)
        .into_iter()
        .map(|repository| ProjectFolder {
            id: repository.id,
            path: repository.path.display().to_string(),
        })
        .collect();
    config.project.sort_by(|a, b| a.id.cmp(&b.id));
    config.runtime_account.sort_by(|a, b| a.id.cmp(&b.id));
    config.forge.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(config)
}

/// The text of `config.toml` for a first write. It is read back before it is
/// returned, so a value the configuration refuses is a problem here, in words,
/// and never a file nobody can read.
pub fn render_settings_text(config: &Config) -> Result<String, String> {
    let text = config::render(config);
    let parsed = config::parse(&text);
    if parsed.problems.is_empty() {
        Ok(text)
    } else {
        let list: Vec<String> = parsed.problems.iter().map(ToString::to_string).collect();
        Err(format!("the settings are not valid: {}", list.join("; ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AccountAnswers;

    fn tables() -> Tables {
        Tables::load().unwrap()
    }

    fn with_accounts() -> Answers {
        let mut answers = Answers::default();
        for (id, option, secret) in [
            ("zeta", "claude-code.api_key", "env:ZETA_KEY"),
            ("alpha", "claude-code.api_key", "env:ALPHA_KEY"),
        ] {
            answers.runtime_account.push(AccountAnswers {
                id: id.to_string(),
                option: option.to_string(),
                accept_terms: true,
                secret: secret.to_string(),
            });
        }
        answers.forge.push(AccountAnswers {
            id: "gh".to_string(),
            option: "github.token".to_string(),
            accept_terms: false,
            secret: "file:/run/secrets/t".to_string(),
        });
        answers
    }

    #[test]
    fn the_defaults_render_the_defaults_of_the_release() {
        let config = render_settings(&Answers::default(), &tables()).unwrap();
        assert_eq!(
            config::fingerprint(&config),
            config::fingerprint(&Config::defaults())
        );
        assert_eq!(config, Config::defaults());
    }

    #[test]
    fn accounts_come_out_in_the_order_of_their_ids_and_hold_references() {
        let config = render_settings(&with_accounts(), &tables()).unwrap();
        let ids: Vec<&str> = config
            .runtime_account
            .iter()
            .map(|a| a.id.as_str())
            .collect();
        assert_eq!(ids, ["alpha", "scripted", "zeta"]);
        assert_eq!(
            config.runtime_account[0].api_key.as_deref(),
            Some("env:ALPHA_KEY")
        );
        assert_eq!(
            config.runtime_account[0].provider.as_deref(),
            Some("anthropic-api")
        );
        assert_eq!(config.forge[0].id, "gh");
        assert_eq!(
            config.forge[0].token.as_deref(),
            Some("file:/run/secrets/t")
        );
        let text = render_settings_text(&config).unwrap();
        assert!(!text.contains("sk-"));
    }

    #[test]
    fn the_same_answers_in_another_order_give_the_same_text() {
        let first = with_accounts();
        let mut second = first.clone();
        second.runtime_account.reverse();
        let a = render_settings_text(&render_settings(&first, &tables()).unwrap()).unwrap();
        let b = render_settings_text(&render_settings(&second, &tables()).unwrap()).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn a_named_model_runs_on_the_first_account_by_id() {
        let mut answers = with_accounts();
        answers.profiles.small = Some("a-small-model".to_string());
        let config = render_settings(&answers, &tables()).unwrap();
        assert_eq!(config.profiles["small"].model, "a-small-model");
        assert_eq!(config.profiles["small"].account, "alpha");
        assert_eq!(config.profiles["large"].account, "scripted");
    }

    #[test]
    fn the_answers_reach_their_keys() {
        let mut answers = Answers::default();
        answers.instance.name = "work".to_string();
        answers.instance.listen = "127.0.0.1:7811".to_string();
        answers.instance.parallel_steps = 2;
        answers.runner.capacity = 3;
        answers.folders.projects = "/srv/projects".to_string();
        let config = render_settings(&answers, &tables()).unwrap();
        assert_eq!(config.instance.name, "work");
        assert_eq!(config.instance.port, 7811);
        assert_eq!(config.limits.max_parallel, 2);
        assert_eq!(config.runner.builtin.capacity, 3);
        assert_eq!(config.projects.home, "/srv/projects");
    }

    #[test]
    fn a_value_the_configuration_refuses_is_a_problem_in_words() {
        let mut answers = Answers::default();
        answers.instance.listen = "127.0.0.1:80".to_string();
        let config = render_settings(&answers, &tables()).unwrap();
        let error = render_settings_text(&config).unwrap_err();
        assert!(error.contains("instance.port"), "{error}");
    }

    #[test]
    fn the_name_of_the_person_is_nowhere_in_the_settings() {
        let mut answers = with_accounts();
        answers.look.name = "Canary Quill".to_string();
        let config = render_settings(&answers, &tables()).unwrap();
        let text = render_settings_text(&config).unwrap();
        assert!(!text.contains("Canary"));
        assert!(!serde_json::to_string(&config).unwrap().contains("Canary"));
    }
}
