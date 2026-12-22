//! `mandalia setup --defaults` or `--answers FILE` with `--data-root`: writes the settings of a
//! data folder that `mandalia serve` starts from, and installs nothing on the computer.
//!
//! Run again, it changes only what the answers now say differently; what the person changed
//! since stays. No credential is read or tried: the settings keep the reference to it.

use crate::args::Args;
use crate::failure::Failure;
use crate::output::out;
use setup::host::Host;
use setup::model::Answers;
use setup::render::{render_personal_text, render_settings_text, settings_changes};
use setup::steps::Tables;
use std::path::Path;

const SETTINGS: &str = "config.toml";
const PERSONAL: &str = "personal.toml";
/// What the last run asked for, so that the next one knows what the answers changed.
const APPLIED: &str = "setup-applied.toml";
const MARKER: &str = "instance.json";

fn read(path: &Path) -> Result<Option<String>, Failure> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(Failure::from(format!("{} cannot be read", path.display()))),
    }
}

/// Writes through a second file, so that a stop half way leaves the old one.
fn write(path: &Path, text: &str) -> Result<(), Failure> {
    let part = path.with_extension("part");
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, path))
        .map_err(|_| Failure::from(format!("{} cannot be written", path.display())))
}

fn answers(args: &mut Args, tables: &Tables) -> Result<Answers, Failure> {
    let file = args.option("--answers")?;
    let defaults = args.flag("--defaults");
    let answers = match file {
        Some(file) => {
            let text = std::fs::read_to_string(&file)
                .map_err(|_| Failure::from("the answers file cannot be read"))?;
            Answers::from_toml(&text, &tables.catalogue)?
        }
        None if defaults => Answers::default(),
        None => {
            return Err("with --data-root, setup needs --defaults or --answers FILE".into());
        }
    };
    let mut problems = answers.problems();
    problems.extend(
        answers
            .folders
            .repositories
            .iter()
            .filter(|r| !Path::new(r).is_dir())
            .map(|r| format!("There is no folder {r}.")),
    );
    if problems.is_empty() {
        Ok(answers)
    } else {
        Err(Failure::refused(problems.join(" ")))
    }
}

/// The settings text the folder should hold now; `None` when it holds it already.
fn settings_text(data: &Path, want: &config::Config) -> Result<Option<String>, Failure> {
    let Some(existing) = read(&data.join(SETTINGS))? else {
        return Ok(Some(render_settings_text(want)?));
    };
    let parsed = config::parse(&existing);
    let applied = read(&data.join(APPLIED))?.map(|t| config::parse(&t));
    if !parsed.problems.is_empty() {
        return Err(Failure::refused(
            "The settings file has a problem. Run: mandalia config check",
        ));
    }
    let before = applied.map_or_else(|| parsed.config.clone(), |a| a.config);
    let changes = settings_changes(&before, want);
    if changes.is_empty() {
        return Ok(None);
    }
    let text = config::patch(&existing, &changes).map_err(|problems| {
        let list: Vec<String> = problems.iter().map(ToString::to_string).collect();
        Failure::refused(list.join("; "))
    })?;
    Ok((text != existing).then_some(text))
}

/// A folder that is made here is for its owner only: it holds the records and logs.
fn make_folder(path: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

pub(crate) fn setup(mut args: Args, data: &Path, root: Option<String>) -> Result<u8, Failure> {
    let tables = Tables::load()?;
    let dry_run = args.flag("--dry-run");
    let answers = answers(&mut args, &tables)?;
    args.done()?;
    let host = Host::for_root(root)?;
    let want = setup::settings::desired(&host, &answers, &tables)?;
    let text = settings_text(data, &want)?;
    let personal = data.join(PERSONAL);
    if dry_run {
        out("Setup would make these changes. Nothing has been changed.");
        if text.is_some() {
            out(format!("  Write {}", data.join(SETTINGS).display()));
        }
        if !personal.is_file() {
            out(format!("  Write {}", personal.display()));
        }
        return Ok(0);
    }
    make_folder(data).map_err(|_| Failure::from("the data folder cannot be made"))?;
    let mut changed = false;
    if let Some(text) = text {
        write(&data.join(SETTINGS), &text)?;
        out(format!("Wrote {}", data.join(SETTINGS).display()));
        changed = true;
    }
    write(&data.join(APPLIED), &render_settings_text(&want)?)?;
    if !personal.is_file() {
        write(&personal, &render_personal_text(&answers)?)?;
        out(format!("Wrote {}", personal.display()));
        changed = true;
    }
    let marker =
        serde_json::json!({ "schema": setup::model::SCHEMA, "name": answers.instance.name });
    write(&data.join(MARKER), &format!("{marker:#}\n"))?;
    if !changed {
        out("This data folder is set up already. Nothing was changed.");
    }
    if !answers.runtime_account.is_empty() || !answers.forge.is_empty() {
        out("No key was tried. Test each one once mandalia runs: mandalia secrets test NAME");
    }
    out("Start it with: mandalia serve --data-root FOLDER");
    Ok(0)
}
