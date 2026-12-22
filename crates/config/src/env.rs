//! Overrides from the environment: `MANDALIA_` plus the key path in upper snake case, with `__`
//! between levels (`MANDALIA_LIMITS__MAX_PARALLEL`). The caller reads the environment and passes
//! the pairs, so this is a pure function.
//!
//! Plain keys and the keys of the profiles can be overridden. The other repeated blocks cannot,
//! because a variable name cannot say which block it means.

use crate::def::{Def, Ty};
use crate::keys::CONFIG;
use crate::model::Config;
use crate::parse::{Issue, cross_check, typed};
use crate::value::{check, set_path};
use domain::names::ENV_PREFIX;
use toml::Value as Toml;

/// A key that an environment variable decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locked {
    pub path: String,
    pub variable: String,
    /// Said to the person in the Settings view.
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct Overridden {
    pub config: Config,
    pub locked: Vec<Locked>,
    pub problems: Vec<Issue>,
    pub warnings: Vec<Issue>,
}

/// The variable name for a key path.
pub fn variable_name(path: &str) -> String {
    let upper: String = path
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else if c == '.' {
                '\u{0}'
            } else {
                '_'
            }
        })
        .collect();
    format!("{ENV_PREFIX}{}", upper.replace('\u{0}', "__"))
}

/// A variable's text as the file's value for a key of this type.
fn as_toml(def: &Def, text: &str) -> Toml {
    match def.ty {
        Ty::Int { .. } | Ty::Percent | Ty::Minutes { .. } => text
            .trim()
            .parse::<i64>()
            .map_or_else(|_| Toml::String(text.to_string()), Toml::Integer),
        Ty::Money { .. } => text
            .trim()
            .parse::<i64>()
            .map(Toml::Integer)
            .or_else(|_| text.trim().parse::<f64>().map(Toml::Float))
            .unwrap_or_else(|_| Toml::String(text.to_string())),
        Ty::Bool => match text.trim().to_ascii_lowercase().as_str() {
            "true" => Toml::Boolean(true),
            "false" => Toml::Boolean(false),
            _ => Toml::String(text.to_string()),
        },
        Ty::List { .. } => Toml::Array(
            text.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| Toml::String(s.to_string()))
                .collect(),
        ),
        Ty::Text { .. } | Ty::Id | Ty::OneOf(_) | Ty::Timestamp | Ty::Secret | Ty::TimeOfDay => {
            Toml::String(text.to_string())
        }
    }
}

/// Every key an environment variable may set: the plain keys, and the keys of each profile.
fn overridable(config: &Config) -> Vec<(String, &'static Def)> {
    let mut keys: Vec<(String, &'static Def)> = CONFIG
        .defs
        .iter()
        .map(|d| (d.path.to_string(), d))
        .collect();
    if let Some(profiles) = CONFIG.block("profiles") {
        for name in config.profiles.keys() {
            keys.extend(
                profiles
                    .fields
                    .iter()
                    .map(|d| (format!("profiles.{name}.{}", d.key()), d)),
            );
        }
    }
    keys
}

/// Apply the pairs the caller read from the environment. Returns the overridden configuration,
/// which keys are locked and why. A variable with a bad value is a problem and changes nothing.
pub fn apply_env(config: &Config, vars: &[(String, String)]) -> Overridden {
    let mut json = config.to_json();
    let mut locked = Vec::new();
    let mut problems = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for (path, def) in overridable(config) {
        let name = variable_name(&path);
        let Some((_, text)) = vars.iter().find(|(k, _)| *k == name) else {
            continue;
        };
        used.push(name.clone());
        match check(def, &as_toml(def, text)) {
            Ok(value) => {
                set_path(&mut json, &path, value);
                locked.push(Locked {
                    path,
                    reason: format!("Set by the environment variable {name}; change it there."),
                    variable: name,
                });
            }
            Err(message) => problems.push(Issue::new(
                path,
                format!("the environment variable {name} {message}"),
            )),
        }
    }
    let warnings = vars
        .iter()
        .filter(|(k, _)| k.starts_with(ENV_PREFIX) && !used.contains(k))
        .map(|(k, _)| {
            Issue::new(
                "",
                format!("The environment variable {k} matches no key and is ignored."),
            )
        })
        .collect();
    let overridden = typed::<Config>(json, &mut problems);
    if problems.is_empty() {
        problems.extend(cross_check(&overridden));
    }
    let (config, locked) = if problems.is_empty() {
        (overridden, locked)
    } else {
        // Nothing was applied, so nothing is locked.
        (config.clone(), Vec::new())
    };
    Overridden {
        config,
        locked,
        problems,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn names_follow_the_path_in_upper_snake_case() {
        assert_eq!(
            variable_name("limits.max_parallel"),
            "MANDALIA_LIMITS__MAX_PARALLEL"
        );
        assert_eq!(
            variable_name("budget.ticket_cost_ceiling.small"),
            "MANDALIA_BUDGET__TICKET_COST_CEILING__SMALL"
        );
        assert_eq!(
            variable_name("profiles.my-one.model"),
            "MANDALIA_PROFILES__MY_ONE__MODEL"
        );
    }

    #[test]
    fn an_override_changes_the_value_and_locks_the_key() {
        let base = Config::defaults();
        let r = apply_env(
            &base,
            &vars(&[
                ("MANDALIA_LIMITS__MAX_PARALLEL", "9"),
                ("MANDALIA_PROFILES__SMALL__MODEL", "m-1"),
                ("HOME", "x"),
            ]),
        );
        assert_eq!(r.problems, vec![]);
        assert_eq!(r.config.limits.max_parallel, 9);
        assert_eq!(r.config.profiles["small"].model, "m-1");
        let paths: Vec<_> = r.locked.iter().map(|l| l.path.as_str()).collect();
        assert_eq!(paths, vec!["limits.max_parallel", "profiles.small.model"]);
        assert!(r.locked[0].reason.contains("MANDALIA_LIMITS__MAX_PARALLEL"));
    }

    #[test]
    fn a_bad_value_is_a_problem_and_nothing_changes() {
        let base = Config::defaults();
        let r = apply_env(
            &base,
            &vars(&[
                ("MANDALIA_LIMITS__MAX_PARALLEL", "lots"),
                ("MANDALIA_BACKUP__KEEP", "3"),
            ]),
        );
        assert_eq!(r.problems.len(), 1);
        assert_eq!(r.problems[0].path, "limits.max_parallel");
        assert_eq!(r.config, base);
    }

    #[test]
    fn lists_money_and_booleans_are_read_from_text() {
        let base = Config::defaults();
        let r = apply_env(
            &base,
            &vars(&[
                ("MANDALIA_RUNNER__BUILTIN__LABELS", "linux, gpu"),
                ("MANDALIA_BUDGET__WEEKLY_FLOOR", "12.5"),
                ("MANDALIA_RUNNER__BUILTIN__ENABLED", "FALSE"),
            ]),
        );
        assert_eq!(r.problems, vec![]);
        assert_eq!(r.config.runner.builtin.labels, vec!["linux", "gpu"]);
        assert_eq!(r.config.budget.weekly_floor.micros(), 12_500_000);
        assert!(!r.config.runner.builtin.enabled);
    }

    #[test]
    fn a_value_in_a_credential_variable_is_refused_without_echo() {
        let base = Config::defaults();
        let mut c = base.clone();
        c.forge.push(crate::model::Forge {
            id: "gh".into(),
            kind: crate::model::ForgeKind::Github,
            token: Some("secret:t".into()),
            api_url: None,
        });
        let r = apply_env(&c, &vars(&[("MANDALIA_FORGE__TOKEN", "ghp_supersecret")]));
        // Block keys are not overridable: the variable is reported as unused, and its value is not echoed.
        assert_eq!(r.problems, vec![]);
        assert!(
            r.warnings
                .iter()
                .all(|w| !w.message.contains("ghp_supersecret"))
        );
        assert_eq!(r.warnings.len(), 1);
    }

    #[test]
    fn unknown_prefixed_variables_are_warnings() {
        let r = apply_env(&Config::defaults(), &vars(&[("MANDALIA_NOPE", "1")]));
        assert_eq!(r.warnings.len(), 1);
        assert!(r.locked.is_empty());
    }
}
