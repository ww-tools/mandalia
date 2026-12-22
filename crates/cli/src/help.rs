//! The help, `docs/cli.md` and the parity answer, all written from the table of commands.

use crate::table::{COMMANDS, Cmd, Local, Reach, Run};
use api::routes::{Control, ROUTES};
use serde_json::{Value, json};

const HEAD: &str =
    "mandalia: the command line. People use the mandalia window; this is for scripts.";

const GLOBAL: &str = "\
With any command:
  --data-root FOLDER   the data folder of the work engine
  --instance NAME      the installed instance to use (home unless said)
  --root FOLDER        a test root: everything is inside it and nothing is installed
  --json               print the answer as it came

It ends with 0 when done, 1 when a check failed or the answer was no, 2 when the command was
wrong or broke, and 3 when the computer must restart before setup can go on.";

fn usage(cmd: &Cmd) -> String {
    let mut line = format!("mandalia {}", cmd.name);
    if !cmd.args.is_empty() {
        line.push(' ');
        line.push_str(cmd.args);
    }
    line
}

/// The commands whose name is `words` or starts with it.
pub(crate) fn matching(words: &str) -> Vec<&'static Cmd> {
    let exact: Vec<&Cmd> = COMMANDS.iter().filter(|c| c.name == words).collect();
    if !exact.is_empty() {
        return exact;
    }
    let start = format!("{words} ");
    COMMANDS
        .iter()
        .filter(|c| c.name.starts_with(&start))
        .collect()
}

pub(crate) fn overview() -> String {
    let width = COMMANDS.iter().map(|c| usage(c).len()).max().unwrap_or(0);
    let mut text = format!("{HEAD}\n\n");
    // The relay is a part of the workers, not a command anybody types.
    for cmd in COMMANDS
        .iter()
        .filter(|c| !matches!(c.run, Run::Local(Local::Relay, _)))
    {
        text.push_str(&format!("  {:<width$}  {}\n", usage(cmd), cmd.about));
    }
    text.push('\n');
    text.push_str(GLOBAL);
    text
}

pub(crate) fn of(cmd: &Cmd) -> String {
    let mut text = format!("{}\n  {}\n", usage(cmd), cmd.about);
    for option in cmd.options {
        let name = format!("{} {}", option.name, option.value);
        text.push_str(&format!("  {:<28} {}\n", name.trim_end(), option.help));
    }
    text.trim_end().to_string()
}

/// The app's control for a route, or why there is none.
fn route_control(method: &str, path: &str) -> (Option<&'static str>, Option<&'static str>) {
    let route = ROUTES.iter().find(|r| r.method == method && r.path == path);
    match route.map(|r| r.control) {
        Some(Control::App(id) | Control::Shows(id)) => (Some(id), None),
        Some(Control::Automation(why)) => (None, Some(why)),
        None => (None, None),
    }
}

/// The control of the app that does what a command does, or the reason there is none.
pub(crate) fn control(cmd: &Cmd) -> (Option<&'static str>, Option<&'static str>) {
    let reach = match cmd.run {
        Run::Api(method, path, ..) => Reach::Route(method, path),
        Run::Local(_, reach) => reach,
    };
    match reach {
        Reach::Route(method, path) => route_control(method, path),
        Reach::App(id) => (Some(id), None),
        Reach::Automation(why) => (None, Some(why)),
    }
}

/// Every action of the interface and every command, with the app control for each.
pub(crate) fn parity() -> Vec<Value> {
    let interface = api::parity_rows()
        .into_iter()
        .map(|r| json!(r))
        .collect::<Vec<_>>();
    let commands = COMMANDS.iter().map(|cmd| {
        let (control, automation_only) = control(cmd);
        json!({
            "command": usage(cmd),
            "surface": "cli",
            "control": control,
            "automation_only": automation_only,
        })
    });
    interface.into_iter().chain(commands).collect()
}

#[cfg(test)]
fn document() -> String {
    let mut text = String::from(
        "# The command line\n\n\
         Made from the table of commands in `crates/cli/src/table.rs`. Do not edit it by hand:\n\
         run the tests of the `cli` crate with `MANDALIA_UPDATE_GOLDEN=1`.\n\n",
    );
    text.push_str(&format!("```text\n{GLOBAL}\n```\n"));
    for cmd in COMMANDS {
        text.push_str(&format!(
            "\n## {}\n\n```text\n{}\n```\n\n",
            cmd.name,
            of(cmd)
        ));
        match control(cmd) {
            (Some(id), _) => text.push_str(&format!("In the app: `{id}`.\n")),
            (None, why) => text.push_str(&format!(
                "Not in the app: {}\n",
                why.unwrap_or("no reason is recorded.")
            )),
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    fn golden(path: PathBuf, got: &str) {
        if std::env::var("MANDALIA_UPDATE_GOLDEN").is_ok() {
            std::fs::write(&path, got).unwrap();
        }
        let kept =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            got,
            kept,
            "{} differs; if it should, run once with MANDALIA_UPDATE_GOLDEN=1",
            path.display()
        );
    }

    fn here() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn the_help_of_every_command_matches_the_kept_file() {
        let mut all = overview();
        for cmd in COMMANDS {
            all.push_str("\n\n----\n");
            all.push_str(&of(cmd));
        }
        all.push('\n');
        golden(here().join("golden/help.txt"), &all);
    }

    #[test]
    fn the_document_of_the_commands_matches_the_table() {
        golden(here().join("../../docs/cli.md"), &document());
    }

    #[test]
    fn every_route_has_a_command_or_a_stated_reason() {
        let commands: BTreeSet<(&str, &str)> = COMMANDS
            .iter()
            .filter_map(|c| match c.run {
                Run::Api(method, path, ..) => Some((method, path)),
                Run::Local(_, Reach::Route(method, path)) => Some((method, path)),
                Run::Local(..) => None,
            })
            .collect();
        for route in ROUTES {
            let reason = matches!(route.control, Control::Automation(why) if !why.is_empty());
            assert!(
                reason || commands.contains(&(route.method, route.path)),
                "{} {} has no command and no reason",
                route.method,
                route.path
            );
        }
        for (method, path) in commands {
            assert!(
                ROUTES.iter().any(|r| r.method == method && r.path == path),
                "a command names {method} {path}, which the kernel does not answer"
            );
        }
    }

    #[test]
    fn every_command_has_a_control_or_a_reason_and_a_name_of_its_own() {
        let mut names = BTreeSet::new();
        for cmd in COMMANDS {
            assert!(names.insert(cmd.name), "{} is there twice", cmd.name);
            let (control, why) = control(cmd);
            assert!(control.is_some() || why.is_some(), "{}", cmd.name);
        }
    }
}
