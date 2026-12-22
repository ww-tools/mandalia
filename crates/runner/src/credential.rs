//! The credential's way into an agent step. The assignment names the account, never a value:
//! a runner that holds credentials looks the value up, writes it to a file of the attempt that
//! only the step's user reads, mounts that file into the step and removes it when the container
//! is gone. Every exact occurrence of the value is taken out of what the step prints and leaves
//! behind before any of it is stored.

use crate::checks;
use crate::sandbox::Halt;
use crate::task::Job;
use adapters::containers::Mount;
use adapters::leak::{Secret, Secrets, Sought};
use adapters::sign_in::{self, StepSignIn};
use domain::model::attempt::EnvDetail;
use domain::names::PRODUCT;
use domain::types::AccountId;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Instant;

const SHELL: &str = "/bin/sh";
/// Where the file is inside the step.
const INSIDE: &str = "/run/credential";
/// The folder below the data root that holds one folder for each attempt.
const FOLDER: &str = "run";
const REMOVED: &[u8] = b"[removed]";
/// A line of a longer value that is at least this long is removed on its own too.
const SHORTEST: usize = 6;
/// The longest word of a secret's shape that is waited for before it is taken out.
const TOKEN_MOST: usize = 4096;

/// One account's credential: the value, and the variable the agent program reads it from.
pub struct Held {
    pub variable: String,
    pub value: String,
}

/// Looks up an account's credential. `None` for an account that needs none. The words of a
/// failure are for a person and never hold a value.
pub type Credentials = Arc<dyn Fn(&AccountId) -> Result<Option<Held>, String> + Send + Sync>;

/// What the name of an account's key is, for a person.
fn key_of(account: &AccountId) -> String {
    format!("the key of the AI account {account}")
}

/// What must not leave in a step's work: every value handed to a step, and every account's
/// key as it is now, which a run of this program before may have handed out.
pub(crate) fn sought(
    handed: Arc<Mutex<BTreeMap<String, String>>>,
    shapes: Arc<Mutex<BTreeSet<String>>>,
    credentials: Option<Credentials>,
    accounts: Vec<AccountId>,
    data_root: PathBuf,
) -> Secrets {
    Arc::new(move || {
        let now = accounts.iter().filter_map(|account| {
            let held = credentials.as_ref()?(account).ok()??;
            Some((held.value, key_of(account)))
        });
        let mut all: Vec<(String, String)> = now.collect();
        all.extend(
            crate::lock(&handed)
                .iter()
                .map(|(v, n)| (v.clone(), n.clone())),
        );
        let mut known = crate::lock(&shapes).clone();
        known.extend(sign_in::token_shapes(&data_root, &accounts));
        Sought::new(
            all.into_iter().map(|(value, name)| Secret { value, name }),
            known.iter().map(String::as_str),
        )
    })
}

/// The variable of the step that names the variable its program wants the value in. It is a
/// name, not a secret.
fn naming_variable() -> String {
    format!("{}_CREDENTIAL_VARIABLE", PRODUCT.to_uppercase())
}

fn read_given(named: Option<String>, file: &Path) -> Result<Option<(String, String)>, String> {
    let Some(variable) = named else {
        return Ok(None);
    };
    let value = fs::read_to_string(file)
        .map_err(|_| "the sign-in for this step cannot be read".to_string())?;
    Ok(Some((variable, value.trim().to_string())))
}

/// For the `step` command inside a step: the variable to set for the program it starts, and
/// its value. `None` in a step that was given no credential.
pub fn given_credential() -> Result<Option<(String, String)>, String> {
    read_given(std::env::var(naming_variable()).ok(), Path::new(INSIDE))
}

/// The agent program's command behind a shell that sets the variable the program wants to the
/// value in the mounted file, so that the value is in no create call, label or argument. A shell
/// is in every image a step runs in; our own program is not in a project's own image. A value
/// that cannot be read ends the step: `export` alone would hide that and start the program.
/// The shell and `cat` are named by their whole path: an image's `PATH` may lead into the
/// workspace, and a program planted there must not be the one that reads the key.
pub(crate) fn behind_the_key(command: Vec<String>) -> Vec<String> {
    let set = format!(
        "k=$(/bin/cat {INSIDE}) && export \"${}=$k\" && unset k && exec \"$@\"",
        naming_variable()
    );
    let mut all = checks::shell(&set);
    all[0] = SHELL.to_string();
    all.push("sh".to_string());
    all.extend(command);
    all
}

/// The values to take out of a step's output.
#[derive(Default)]
pub(crate) struct Redaction {
    /// Longest first.
    needles: Vec<Vec<u8>>,
    /// How a secret whose value is not known begins.
    shapes: Vec<Vec<u8>>,
}

impl Redaction {
    #[cfg(test)]
    fn of(value: &str) -> Redaction {
        Redaction::of_all([value])
    }

    fn of_all<'a>(values: impl IntoIterator<Item = &'a str>) -> Redaction {
        let mut needles: Vec<Vec<u8>> = values
            .into_iter()
            .flat_map(|value| {
                let lines = value.lines().map(str::trim).filter(|l| l.len() >= SHORTEST);
                std::iter::once(value.trim()).chain(lines)
            })
            .filter(|n| !n.is_empty())
            .map(|n| n.as_bytes().to_vec())
            .collect();
        needles.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        needles.dedup();
        Redaction {
            needles,
            shapes: Vec::new(),
        }
    }

    /// Also takes out every word that begins like one of `shapes`.
    fn and_shapes<'a>(mut self, shapes: impl IntoIterator<Item = &'a str>) -> Redaction {
        self.shapes = shapes.into_iter().map(|s| s.as_bytes().to_vec()).collect();
        self
    }

    /// The length of a secret of a known shape at the start of `rest`; `None` to wait for
    /// more of it, 0 when there is none.
    fn shaped(&self, rest: &[u8], more: bool) -> Option<usize> {
        for shape in &self.shapes {
            if let Some(after) = rest.strip_prefix(shape.as_slice()) {
                let word = |b: &&u8| b.is_ascii_alphanumeric() || b"_-".contains(b);
                let length = after.iter().take_while(word).count();
                if more && length == after.len() && length < TOKEN_MOST {
                    return None;
                }
                return Some(if length == 0 { 0 } else { shape.len() + length });
            }
            if more && shape.starts_with(rest) {
                return None;
            }
        }
        Some(0)
    }

    /// Cleans as much of `bytes` as can be judged and says how much that was. With `more` to
    /// come, an end that may be the start of a value is left for the next look.
    fn pass(&self, bytes: &[u8], more: bool) -> (Vec<u8>, usize) {
        let mut out = Vec::with_capacity(bytes.len());
        let mut at = 0;
        while at < bytes.len() {
            let rest = &bytes[at..];
            if more
                && self
                    .needles
                    .iter()
                    .any(|n| n.len() > rest.len() && n.starts_with(rest))
            {
                break;
            }
            let known = self.needles.iter().find(|n| rest.starts_with(n));
            let length = match known {
                Some(found) => found.len(),
                None => match self.shaped(rest, more) {
                    Some(length) => length,
                    None => break,
                },
            };
            if length > 0 {
                out.extend_from_slice(REMOVED);
                at += length;
            } else {
                out.push(bytes[at]);
                at += 1;
            }
        }
        (out, at)
    }

    pub(crate) fn clean(&self, bytes: &[u8]) -> Vec<u8> {
        self.pass(bytes, false).0
    }

    /// The same for a stream: `held` keeps what cannot be judged yet.
    pub(crate) fn feed(&self, held: &mut Vec<u8>, bytes: &[u8]) -> Vec<u8> {
        held.extend_from_slice(bytes);
        let (out, used) = self.pass(held, true);
        held.drain(..used);
        out
    }

    fn text(&self, text: &str) -> String {
        String::from_utf8_lossy(&self.clean(text.as_bytes())).into_owned()
    }

    /// Every text of a report.
    pub(crate) fn value(&self, value: Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.text(&text)),
            Value::Array(items) => Value::Array(items.into_iter().map(|v| self.value(v)).collect()),
            Value::Object(map) => Value::Object(
                map.into_iter()
                    .map(|(k, v)| (self.text(&k), self.value(v)))
                    .collect(),
            ),
            other @ (Value::Null | Value::Bool(_) | Value::Number(_)) => other,
        }
    }
}

/// The file of one attempt's credential. It is removed when this is dropped, which is after
/// the step's container is gone.
pub(crate) struct Given {
    folder: PathBuf,
    pub mount: Mount,
    /// The variable of the step that names the program's variable.
    pub env: (String, String),
}

impl Drop for Given {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.folder) {
            crate::note(&format!("a step's sign-in file could not be removed: {e}"));
        }
    }
}

fn write_once(folder: &Path, value: &str) -> std::io::Result<PathBuf> {
    let _ = fs::remove_dir_all(folder);
    fs::create_dir_all(folder)?;
    let file = folder.join("credential");
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o400);
    options.open(&file)?.write_all(value.as_bytes())?;
    Ok(file)
}

/// From here on the attempt's records are cleaned of every value this runner has handed to a
/// step, and of `new`: an agent can leave one in the files for a later step to print.
pub(crate) fn hide_handed(job: &Job<'_>, new: Option<(&str, &AccountId)>) {
    let mut handed = crate::lock(&job.shared.handed);
    handed.extend(new.map(|(value, account)| (value.to_string(), key_of(account))));
    let shapes = crate::lock(&job.shared.shapes);
    let all = Redaction::of_all(handed.keys().map(String::as_str))
        .and_shapes(shapes.iter().map(String::as_str));
    let _ = job.task.redaction.set(all);
}

/// The sign-in folder of the account, readied for this step.
pub(crate) fn signed_in(job: &Job<'_>, account: &AccountId) -> Result<StepSignIn, Halt> {
    // A sign-in or a probe may have the folder: waiting ends with the step.
    let over = || {
        job.task.stopped()
            || job.shared.stopping.load(Ordering::SeqCst)
            || Instant::now() >= job.deadline
    };
    let found = sign_in::for_step(&job.shared.config.data_root, account, &over)
        .map_err(|why| Halt::Infra(EnvDetail::CredentialRejected, why))?;
    let Some(found) = found else {
        if Instant::now() >= job.deadline {
            return Err(Halt::engine(
                "the account's sign-in was in use for too long",
            ));
        }
        return Err(Halt::Stopped);
    };
    crate::lock(&job.shared.shapes).extend(found.token_shapes.iter().cloned());
    hide_handed(job, None);
    Ok(found)
}

/// Writes the account's credential for this attempt, when it has one.
pub(crate) fn give(job: &Job<'_>, account: &AccountId) -> Result<Option<Given>, Halt> {
    let Some(credentials) = &job.shared.config.credentials else {
        return Ok(None);
    };
    let unusable = |why: String| Halt::Infra(EnvDetail::CredentialRejected, why);
    let Some(held) = credentials(account).map_err(unusable)? else {
        hide_handed(job, None);
        return Ok(None);
    };
    hide_handed(job, Some((&held.value, account)));
    let relative = format!("{FOLDER}/{}", job.task.attempt);
    let folder = job.shared.config.data_root.join(&relative);
    let given = Given {
        mount: checks::mount(&format!("{relative}/credential"), INSIDE, true)?,
        env: (naming_variable(), held.variable),
        folder,
    };
    let file = write_once(&given.folder, &held.value)
        .map_err(|e| Halt::engine(format!("the sign-in could not be handed to the step: {e}")))?;
    checks::give(&file)?;
    Ok(Some(given))
}

/// Removes the files an earlier run of this runner left behind.
pub(crate) fn clear_left_over(data_root: &Path) {
    match fs::remove_dir_all(data_root.join(FOLDER)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            crate::note(&format!("old sign-in files could not be removed: {e}"));
        }
        Ok(()) | Err(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_behind_the_key_holds_no_value_and_keeps_every_argument() {
        let command = behind_the_key(vec!["/opt/program/x".to_string(), "a b".to_string()]);
        assert_eq!(command[..2], ["/bin/sh", "-c"]);
        assert!(
            command[2].starts_with("k=$(/bin/cat /run/credential) && ")
                && command[2].ends_with("exec \"$@\""),
            "{}",
            command[2]
        );
        assert_eq!(command[3..], ["sh", "/opt/program/x", "a b"]);
    }

    #[cfg(unix)]
    #[test]
    fn the_program_does_not_start_when_its_key_cannot_be_read() {
        // There is no such file on the computer the tests run on.
        let command = behind_the_key(vec!["true".to_string()]);
        let out = std::process::Command::new(&command[0])
            .args(&command[1..])
            .env(naming_variable(), "CANARY_KEY")
            .output()
            .unwrap();
        assert!(!out.status.success(), "{out:?}");
    }

    #[cfg(unix)]
    #[test]
    fn l08_the_shell_that_reads_the_key_is_not_one_the_project_can_put_on_the_path() {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("runner-planted-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for name in ["sh", "cat"] {
            let file = folder.join(name);
            fs::write(&file, "#!/bin/sh\n: > \"$0.ran\"\n").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // There is no key file here, so the program itself never starts.
        let command = behind_the_key(vec!["/bin/true".to_string()]);
        std::process::Command::new(&command[0])
            .args(&command[1..])
            .env("PATH", &folder)
            .env(naming_variable(), "CANARY_KEY")
            .output()
            .unwrap();
        let ran = ["sh.ran", "cat.ran"].map(|n| folder.join(n).exists());
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(ran, [false, false]);
    }

    #[test]
    fn a_value_cut_in_pieces_is_still_removed_and_other_output_is_not_held_back() {
        let redaction = Redaction::of("canary-value-123\n");
        let mut held = Vec::new();
        let mut out = redaction.feed(&mut held, b"one can");
        assert_eq!(out, b"one ");
        out.extend(redaction.feed(&mut held, b"ary-value-12"));
        out.extend(redaction.feed(&mut held, b"3 two canary-x\n"));
        assert_eq!(out, b"one [removed] two canary-x\n");
        assert!(held.is_empty());
    }

    #[test]
    fn each_long_line_of_a_longer_value_is_removed_too() {
        let redaction = Redaction::of("{\n \"token\": \"canary-abc\"\n}");
        let said = serde_json::json!({ "a": ["\"token\": \"canary-abc\""], "b": 1 });
        assert_eq!(
            redaction.value(said),
            serde_json::json!({ "a": ["[removed]"], "b": 1 })
        );
        assert_eq!(redaction.clean(b"{}"), b"{}");
    }

    #[test]
    fn a_secret_of_a_known_shape_is_removed_though_its_value_is_not_known() {
        let redaction = Redaction::of_all([]).and_shapes(["sk-ant-"]);
        let mut held = Vec::new();
        let mut out = Vec::new();
        for piece in [
            &b"a sk-"[..],
            b"ant-canary",
            b"_9-z\" and sk-",
            b"ip sk-ant- ",
            b"sk-ant-canary",
        ] {
            out.extend(redaction.feed(&mut held, piece));
        }
        out.extend(redaction.clean(&held));
        assert_eq!(
            String::from_utf8_lossy(&out),
            "a [removed]\" and sk-ip sk-ant- [removed]"
        );
    }

    #[test]
    fn l08_the_key_of_every_account_is_sought_though_no_step_was_given_it_yet() {
        let account = AccountId::parse("main").unwrap();
        let held: Credentials = Arc::new(|_| {
            Ok(Some(Held {
                variable: "A_KEY".to_string(),
                value: "canary-key-of-main".to_string(),
            }))
        });
        let data = std::env::temp_dir().join(format!("runner-sought-{}", std::process::id()));
        let of = |credentials| {
            let accounts = vec![account.clone()];
            sought(
                Arc::default(),
                Arc::default(),
                credentials,
                accounts,
                data.clone(),
            )
        };
        assert!(!of(Some(held))().is_empty());
        assert!(of(None)().is_empty());
        // A sign-in an earlier run of this program made: its value is not known, its shape is.
        fs::create_dir_all(data.join("logins/main")).unwrap();
        let signed_in = of(None)();
        fs::remove_dir_all(&data).unwrap();
        assert!(!signed_in.is_empty());
    }

    #[test]
    fn the_step_reads_the_value_only_when_a_variable_is_named() {
        let file = std::env::temp_dir().join(format!("runner-given-{}", std::process::id()));
        fs::write(&file, "canary-value-123\n").unwrap();
        assert_eq!(read_given(None, &file), Ok(None));
        assert_eq!(
            read_given(Some("A_KEY".to_string()), &file),
            Ok(Some(("A_KEY".to_string(), "canary-value-123".to_string())))
        );
        fs::remove_file(&file).unwrap();
        assert!(read_given(Some("A_KEY".to_string()), &file).is_err());
    }
}
