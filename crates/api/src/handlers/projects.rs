//! Projects, the folders a person may choose from, and how a project is checked.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{drafts, page};
use crate::server::CodeFrom;
use crate::types::*;
use domain::command::{Command, NewProject, NewTicket};
use domain::manifest::{MANIFEST_MAX, Manifest};
use domain::model::draft::OnboardState;
use domain::model::infra::Project as Record;
use domain::names;
use domain::state::State;
use domain::types::{ProjectId, ProjectKey, sha256_hex};
use std::path::{Path, PathBuf};

const MAX_FOLDERS: usize = 500;

fn shown(state: &State, project: &Record) -> Project {
    let source = match (&project.folder, &project.remote) {
        (Some(folder), _) => ProjectSourceView {
            kind: "folder".to_string(),
            path: Some(folder.clone()),
            url: None,
        },
        (None, remote) => ProjectSourceView {
            kind: "address".to_string(),
            path: None,
            url: remote.clone(),
        },
    };
    let mine = || state.tickets().values().filter(|t| t.project == project.id);
    Project {
        id: project.id.to_string(),
        name: project.name.clone(),
        key: project.key.to_string(),
        source,
        folder: project.folder.clone().unwrap_or_default(),
        existing_folder: project.folder.is_some(),
        default_branch: project.default_branch.clone(),
        onboarding: onboarding(state, project).to_string(),
        has_checks: !project.manifest.gates.is_empty(),
        warnings: project.manifest_warnings.clone(),
        counts: ProjectCounts {
            requests_open: mine().filter(|t| !t.state.is_closed()).count() as u64,
            needs_you: mine().filter(|t| t.needs_human()).count() as u64,
        },
    }
}

/// A project that already has checks counts as set up, however they got there.
fn onboarding(state: &State, project: &Record) -> &'static str {
    match state.onboarding(&project.id).map(|o| &o.state) {
        Some(OnboardState::Accepted { .. }) => "accepted",
        Some(OnboardState::Ready { .. }) => "proposed",
        Some(OnboardState::Reading { .. } | OnboardState::Failed { .. }) | None => {
            if project.manifest.gates.is_empty() {
                "none"
            } else {
                "accepted"
            }
        }
    }
}

pub fn list(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let state = app.state();
    let items = state
        .projects()
        .values()
        .filter(|p| !p.removed)
        .map(|p| (p.id.to_string(), shown(&state, p)))
        .collect();
    page(call, items)
}

fn project_id(call: &mut Call) -> Result<ProjectId, ApiError> {
    call.id("id", "project", |t| ProjectId::parse(t).ok())
}

fn find<'a>(state: &'a State, id: &ProjectId) -> Result<&'a Record, ApiError> {
    state
        .active_project(id)
        .ok_or_else(|| ApiError::not_found("There is no such project."))
}

pub fn one(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = project_id(call)?;
    let state = app.state();
    Answer::json(&shown(&state, find(&state, &id)?))
}

/// Stops using a project. Nothing on the person's computer is touched: not the folder, and
/// not the kept copy of the code.
pub fn remove(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = project_id(call)?;
    call.concerns("project", &id);
    let state = app.state();
    find(&state, &id)?;
    let mine = state.tickets().values().filter(|t| t.project == id);
    let open = mine.filter(|t| !t.state.is_closed()).count();
    let mut runs = state.runs().values();
    let running = runs.any(|r| r.project == id && !r.state.is_terminal());
    if open > 0 || running {
        let why = match open {
            0 => "Some of its steps are still running. Wait for them to finish, then try again."
                .to_string(),
            1 => {
                "1 request is not finished. Cancel or finish it first, then stop using the project."
                    .to_string()
            }
            n => format!(
                "{n} requests are not finished. Cancel or finish them first, then stop using the project."
            ),
        };
        return Err(ApiError::conflict(format!("{why} Nothing was changed.")));
    }
    app.submit(
        call,
        Command::RemoveProject {
            project: id.clone(),
        },
    )?;
    Answer::json(&Removed {
        removed: id.to_string(),
    })
}

// ------------------------------------------------------------------- folders

/// The folder as it really is, when it is inside one a person may use.
fn inside(app: &App, path: &str) -> Result<PathBuf, ApiError> {
    let missing = || ApiError::new(404, "folder_missing", "That folder could not be found.");
    let real = Path::new(path).canonicalize().map_err(|_| missing())?;
    let allowed = app
        .config
        .folder_roots
        .iter()
        .filter_map(|root| root.canonicalize().ok())
        .any(|root| real.starts_with(root));
    if !allowed {
        return Err(ApiError::new(
            403,
            "folder_not_allowed",
            "That folder is not one you can choose.",
        ));
    }
    if !real.is_dir() {
        return Err(missing());
    }
    Ok(real)
}

/// Work runs in a project's folder, so it may not hold the records and keys, or be in them.
fn apart_from_records(app: &App, folder: &Path) -> Result<(), ApiError> {
    let data = app
        .config
        .root
        .canonicalize()
        .map_err(|_| ApiError::server("The data folder could not be read."))?;
    if folder.starts_with(&data) || data.starts_with(folder) {
        return Err(ApiError::new(
            403,
            "folder_not_allowed",
            "That folder holds what is kept about your work, so it cannot be a project.",
        ));
    }
    Ok(())
}

fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

fn entry(path: &Path) -> FolderEntry {
    FolderEntry {
        name: folder_name(path),
        path: path.display().to_string(),
    }
}

pub fn folders(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let roots: Vec<FolderEntry> = app
        .config
        .folder_roots
        .iter()
        .filter_map(|r| r.canonicalize().ok())
        .map(|r| entry(&r))
        .collect();
    let path = call.query.get("path").cloned().unwrap_or_default();
    if path.is_empty() {
        return Answer::json(&FolderListing {
            path,
            parent: None,
            folders: roots.clone(),
            roots,
        });
    }
    let real = inside(app, &path)?;
    let mut folders: Vec<FolderEntry> = std::fs::read_dir(&real)
        .map_err(|_| ApiError::new(403, "folder_not_allowed", "That folder cannot be opened."))?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| entry(&e.path()))
        .collect();
    folders.sort_by(|a, b| a.name.cmp(&b.name));
    folders.truncate(MAX_FOLDERS);
    let parent = real
        .parent()
        .filter(|_| !roots.iter().any(|r| Path::new(&r.path) == real))
        .map(|p| p.display().to_string());
    Answer::json(&FolderListing {
        path: real.display().to_string(),
        parent,
        roots,
        folders,
    })
}

// ----------------------------------------------------------------- manifest

/// The manifest file of a project's folder, or nothing when it has none.
fn manifest_text(folder: &Path) -> Result<Option<String>, ApiError> {
    let unreadable = || ApiError::server("The project setup file could not be read.");
    let file = folder
        .join(names::MANIFEST_DIR)
        .join(names::PROJECT_MANIFEST);
    let Ok(real) = file.canonicalize() else {
        return Ok(None);
    };
    let root = folder.canonicalize().map_err(|_| unreadable())?;
    let small = std::fs::metadata(&real).is_ok_and(|m| m.is_file() && m.len() <= MANIFEST_MAX);
    if !real.starts_with(root) || !small {
        return Err(unreadable());
    }
    std::fs::read_to_string(real)
        .map(Some)
        .map_err(|_| unreadable())
}

fn parse_manifest(text: &str) -> Result<Manifest, ApiError> {
    Manifest::parse(text).map_err(|problems| {
        let list: Vec<(String, String)> =
            problems.into_iter().map(|p| (p.path, p.message)).collect();
        ApiError::invalid(&list)
    })
}

/// A number that changes when the text does (six bytes of its digest).
fn version_of(text: &str) -> u64 {
    u64::from_str_radix(&sha256_hex(text.as_bytes())[..12], 16).unwrap_or(0)
}

fn current_text(project: &Record) -> Result<String, ApiError> {
    Ok(match &project.folder {
        Some(folder) => manifest_text(Path::new(folder))?.unwrap_or_default(),
        None => String::new(),
    })
}

pub fn manifest(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = project_id(call)?;
    let state = app.state();
    let text = current_text(find(&state, &id)?)?;
    Answer::json(&ManifestView {
        project: id.to_string(),
        version: version_of(&text),
        text,
    })
}

/// Saving is a change like any other: it is filed as a request.
pub fn save_manifest(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let id = project_id(call)?;
    let body: ManifestBody = call.json()?;
    let state = app.state();
    let project = find(&state, &id)?;
    if body.text.len() as u64 > MANIFEST_MAX {
        return Err(ApiError::too_large());
    }
    if body.version != version_of(&current_text(project)?) {
        return Err(ApiError::new(
            409,
            "config_changed",
            "This was changed in the meantime. Load it again.",
        ));
    }
    if parse_manifest(&body.text)?.key != project.key {
        return Err(ApiError::invalid(&[(
            "key".to_string(),
            "The key must stay the same.".to_string(),
        )]));
    }
    // While a proposal waits, saving the setup file is how it is used with changes.
    let waiting = state.onboarding(&id).map(|o| &o.state);
    let used = Command::AcceptOnboard {
        project: id.clone(),
        text: Some(body.text.clone()),
    };
    let new = NewTicket::save_manifest(id.clone(), &body.text);
    let new = Command::CreateTicket(Box::new(new));
    let (now, then) = if matches!(waiting, Some(OnboardState::Ready { .. })) {
        (used, new)
    } else {
        (new, used)
    };
    let reply = match app.send(call, now) {
        // The request key was used for the other way of saving: this is a repeat of a save
        // from before a restart, and the engine holds its answer. Nothing new is done.
        Err(error) if error.status == 409 && call.key.is_some() => app.send(call, then),
        reply => reply,
    }?;
    drafts::filed(app, call, reply)
}

// ----------------------------------------------------------------- creating

fn bad_address() -> ApiError {
    ApiError::new(
        422,
        "address_unreachable",
        "That is not an address a project can be copied from.",
    )
}

/// An address git understands, with no password written into it.
fn address(url: &str) -> Result<String, ApiError> {
    let url = url.trim();
    let sound = url.len() <= 2000 && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    let rest = ["https://", "http://", "ssh://", "git://"]
        .iter()
        .find_map(|scheme| url.strip_prefix(scheme));
    let secret = rest
        .and_then(|r| r.split('/').next())
        .and_then(|authority| authority.rsplit_once('@'))
        .is_some_and(|(user, _)| user.contains(':') || url.starts_with("http"));
    let short = url.starts_with("git@") && url.contains(':');
    let long = rest.is_some_and(|r| !r.is_empty() && !r.starts_with('/'));
    if !sound || secret || !(short || long) {
        return Err(bad_address());
    }
    Ok(url.to_string())
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().map(|c| c.to_ascii_lowercase()) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.chars().take(48).collect();
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "project".to_string()
    } else {
        out.to_string()
    }
}

fn free_id(state: &State, name: &str) -> Result<ProjectId, ApiError> {
    let base = slug(name);
    (1..1000)
        .filter_map(|n| {
            let text = if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            };
            ProjectId::parse(&text).ok()
        })
        .find(|id| state.project(id).is_none())
        .ok_or_else(|| ApiError::conflict("Too many projects have that name."))
}

/// Two to five capitals that no other project has.
fn free_key(state: &State, name: &str) -> Result<ProjectKey, ApiError> {
    let letters: String = name
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let letters = if letters.len() < 2 {
        "PR".to_string()
    } else {
        letters
    };
    let taken = |key: &ProjectKey| state.projects().values().any(|p| &p.key == key);
    let prefixes = [3, 2, 4, 5]
        .into_iter()
        .filter_map(|n| letters.get(..n).map(str::to_string));
    let stem = letters.get(..2).unwrap_or("PR");
    let extended = ('A'..='Z')
        .flat_map(|a| ('A'..='Z').map(move |b| (a, b)))
        .map(|(a, b)| format!("{stem}{a}{b}"));
    prefixes
        .chain(extended)
        .filter_map(|text| ProjectKey::parse(&text).ok())
        .find(|key| !taken(key))
        .ok_or_else(|| ApiError::conflict("No short name is left for this project."))
}

struct Source {
    folder: Option<String>,
    remote: Option<String>,
    name: String,
    manifest: Option<Manifest>,
}

fn source(app: &App, body: &SourceBody) -> Result<Source, ApiError> {
    let needed = || ApiError::invalid(&[("source".to_string(), "This is needed.".to_string())]);
    match body.kind.as_str() {
        "folder" => {
            let real = inside(app, body.path.as_deref().ok_or_else(needed)?)?;
            apart_from_records(app, &real)?;
            let manifest = manifest_text(&real)?
                .map(|t| parse_manifest(&t))
                .transpose()?;
            Ok(Source {
                name: folder_name(&real),
                folder: Some(real.display().to_string()),
                remote: None,
                manifest,
            })
        }
        "address" => {
            let url = address(body.url.as_deref().ok_or_else(needed)?)?;
            let last = url
                .trim_end_matches('/')
                .rsplit(['/', ':'])
                .next()
                .unwrap_or("");
            Ok(Source {
                name: last.trim_end_matches(".git").to_string(),
                folder: None,
                remote: Some(url),
                manifest: None,
            })
        }
        "starter" | "host_repo" => Err(ApiError::invalid(&[(
            "source".to_string(),
            "This way of adding a project is not available yet.".to_string(),
        )])),
        _ => Err(ApiError::bad_request("That is not a way to add a project.")),
    }
}

pub fn create(app: &App, call: &mut Call) -> Result<Answer, ApiError> {
    let body = call.json()?;
    add(app, call, body)
}

/// Adds a project, for this route and for setup's step.
pub fn add(app: &App, call: &mut Call, body: CreateProjectBody) -> Result<Answer, ApiError> {
    // One project at a time: two could otherwise be given the same name and the same place.
    let _one = app.registering();
    let source = source(app, &body.source)?;
    let name = body
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    let name = name.map_or_else(|| source.name.clone(), str::to_string);
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::invalid(&[(
            "name".to_string(),
            "Give a name of up to 100 letters.".to_string(),
        )]));
    }
    let state = app.state();
    let same = state
        .projects()
        .values()
        .find(|p| p.folder == source.folder && p.remote == source.remote);
    // Code that was stopped comes back as the project it was, with the copy that was kept:
    // it holds what was published.
    let back = same.filter(|p| p.removed);
    if let Some(project) = same.filter(|p| !p.removed) {
        // A repeat of the request that added it gets it back; anything else is refused.
        let repeat = match &call.key {
            Some(key) => app.engine.read_store(|s| s.idempotent(key))?.is_some(),
            None => false,
        };
        if repeat {
            call.concerns("project", &project.id);
            return Answer::json(&shown(&state, project));
        }
        return Err(ApiError::new(
            409,
            "project_exists",
            "That project is already added.",
        ));
    }
    let id = match back {
        Some(project) => project.id.clone(),
        None => free_id(&state, &name)?,
    };
    let key = match &source.manifest {
        _ if let Some(kept) = back => kept.key.clone(),
        Some(m) if let Some(other) = state.projects().values().find(|p| p.key == m.key) => {
            // A stopped project keeps its short name, and nothing else shows that it does.
            let why = if other.removed {
                "A project you stopped using has this short name. Add its folder again, or change this project's short name."
            } else {
                "Another project already uses this project's short name."
            };
            return Err(ApiError::invalid(&[("key".to_string(), why.to_string())]));
        }
        Some(m) => m.key.clone(),
        None => free_key(&state, &name)?,
    };
    call.concerns("project", &id);
    let from = match (&source.folder, &source.remote) {
        (Some(folder), _) => Some(CodeFrom::Folder(Path::new(folder))),
        (None, Some(address)) => Some(CodeFrom::Address(address)),
        (None, None) => None,
    };
    if let Some(from) = from.filter(|_| back.is_none()) {
        (app.config.copy_code)(&id, from)
            .map_err(|why| ApiError::new(422, "code_not_copied", why))?;
    }
    let default_branch = source.manifest.as_ref().map(|m| m.default_branch.clone());
    app.submit(
        call,
        Command::AddProject(Box::new(NewProject {
            id: id.clone(),
            key,
            name,
            forge: app.config.forge.clone(),
            remote: source.remote,
            default_branch,
            kernel_project: false,
            folder: source.folder,
            manifest: source.manifest,
        })),
    )?;
    let state = app.state();
    Answer::json(&shown(&state, find(&state, &id)?))
}
