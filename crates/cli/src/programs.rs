//! After setup with an answers file: the programs its AI accounts need are installed into
//! the instance, when the answers accept their terms. Nothing here stops setup: everything
//! else works without them.

use crate::output::out;
use providers::Program;
use setup::host::Host;
use setup::model::Answers;
use setup::programs;
use setup::steps::Tables;
use std::sync::atomic::AtomicBool;

/// `test_server` is `None` in the product.
pub(crate) fn install(host: &Host, tables: &Tables, answers: &Answers, test_server: Option<&str>) {
    let instance = &answers.instance.name;
    for needed in programs::needed(tables, answers) {
        out(one(host, instance, &needed, test_server));
    }
}

/// What came of one program, in a sentence.
fn one(
    host: &Host,
    instance: &str,
    needed: &programs::Needed<'_>,
    test_server: Option<&str>,
) -> String {
    let program: &Program = needed.program;
    let named = format!("{} {}", program.name, program.version);
    if !needed.accepted {
        return format!(
            "{named} was not installed. Read its terms at {}, then set accept_terms = true for the account that uses it.",
            program.terms_link
        );
    }
    let root = host.instance_dir(instance);
    if program.checked_copy(providers::platform_here()).is_ok()
        && !adapters::program::installed(&root, program)
    {
        // It is large: silence for minutes would look like a setup that stopped.
        out(format!("Downloading {named}. This can take some minutes."));
    }
    let done = programs::record(host, instance, program).and_then(|()| {
        let cancel = AtomicBool::new(false);
        adapters::program::install(&root, program, test_server, &mut |_| {}, &cancel)
    });
    match done {
        Ok(()) => format!("{named} is installed."),
        Err(why) => format!("{named} was not installed. {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use setup::programs::Needed;

    #[test]
    fn the_answers_file_installs_nothing_without_accepted_terms() {
        let dir = std::env::temp_dir().join(format!("cli-programs-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("programs").join("mandalia")).unwrap();
        let host = Host::sandbox(&dir);
        let tables = Tables::load().unwrap();
        let program = tables
            .catalogue
            .adapters
            .iter()
            .find_map(|a| a.program.as_ref())
            .unwrap();
        let mut needed = Needed {
            program,
            accepted: false,
        };
        let said = one(&host, "home", &needed, None);
        assert!(said.contains("set accept_terms = true"), "{said}");
        assert!(!host.instance_dir("home").join("programs").exists());
        // The shipped row has no checksum: it says so plainly and fetches nothing.
        needed.accepted = true;
        let said = one(&host, "home", &needed, None);
        assert!(said.contains("does not name a checked copy"), "{said}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
