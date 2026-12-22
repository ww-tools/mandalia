//! What setup produces, as a pure function of the answers and the tables built
//! into the release (`10-installer.md` section 11.3, rule 2). Nothing in this
//! folder reads the clock, a random number, the environment, the file system or
//! the network, the host's or the user's name, the locale, or the order
//! something was typed in: the structural rule `setup-render-is-pure` refuses
//! the imports that would allow it. Lists come out in a fixed order, by id.
//!
//! - `settings`: `config.toml` as a `config::Config`.
//! - `personal`: `personal.toml` as a `config::Personal`.
//! - `diff`: the changes between two renderings, for `config::patch`.

mod diff;
mod personal;
mod settings;

pub use diff::{personal_changes, settings_changes};
pub use personal::{Look, look_of, render_personal, render_personal_text};
pub use settings::{render_settings, render_settings_text};

#[cfg(test)]
mod tests {
    const SOURCES: [(&str, &str); 4] = [
        ("mod.rs", include_str!("mod.rs")),
        ("settings.rs", include_str!("settings.rs")),
        ("personal.rs", include_str!("personal.rs")),
        ("diff.rs", include_str!("diff.rs")),
    ];

    /// Everything of the crate that the rendering may name. Each is a plain
    /// value or a pure function of the answers; none takes a host.
    const CRATE_ALLOWED: [&str; 4] = [
        "crate::model::",
        "crate::render::",
        "crate::steps::Tables",
        "crate::folders::repositories",
    ];
    const STD_ALLOWED: [&str; 3] = ["std::collections::", "std::net::SocketAddr", "std::path::"];

    /// The words of one kind of path in the production part of a file: every
    /// place `prefix` is followed by a path.
    fn paths_starting(text: &str, prefix: &str) -> Vec<String> {
        let production = text.split("#[cfg(test)]").next().unwrap_or_default();
        production
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .flat_map(|line| {
                line.match_indices(prefix)
                    .map(|(at, _)| {
                        line[at..]
                            .chars()
                            .take_while(|c| {
                                c.is_alphanumeric() || matches!(c, '_' | ':' | '{' | '*')
                            })
                            .collect::<String>()
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// The structural rule reads text, and text can be walked around: a
    /// grouped import, a helper in another module that reads the clock. So the
    /// render folder may name only what is listed here, wherever in the file
    /// it is named, and a name that is not listed fails the build.
    #[test]
    fn r28_the_rendering_names_only_the_answers_the_tables_and_pure_helpers() {
        for (file, text) in SOURCES {
            for path in paths_starting(text, "crate::") {
                assert!(
                    CRATE_ALLOWED.iter().any(|ok| path.starts_with(ok)),
                    "render/{file} names {path}, which the rendering may not use"
                );
            }
            for path in paths_starting(text, "std::") {
                assert!(
                    STD_ALLOWED.iter().any(|ok| path.starts_with(ok)),
                    "render/{file} names {path}, which the rendering may not use"
                );
            }
            // No glob or group hides a path from the lists above.
            for hidden in [
                "crate::*",
                "crate::{",
                "std::{",
                "std::*",
                "use std as",
                "extern crate",
            ] {
                let production = text.split("#[cfg(test)]").next().unwrap_or_default();
                assert!(
                    !production.contains(hidden),
                    "render/{file} uses `{hidden}`, which hides what it imports"
                );
            }
        }
    }

    #[test]
    fn the_checker_of_the_imports_sees_a_walk_around() {
        let sneaky = "use std::{env, fs};\nlet x = crate::host::now();\nuse crate::{host};";
        assert!(
            !paths_starting(sneaky, "crate::")
                .iter()
                .all(|p| CRATE_ALLOWED.iter().any(|ok| p.starts_with(ok)))
        );
        assert!(sneaky.contains("std::{"));
    }
}
