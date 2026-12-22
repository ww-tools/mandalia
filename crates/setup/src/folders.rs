//! Where things go: the application folder, the projects folder, and the
//! folders of projects the person already has. Everything here looks and
//! reports. Nothing here changes the machine.

use crate::host::{Host, existing_ancestor as nearest_folder};
use crate::model::{Answers, Check, Verdict};
use serde::Serialize;

use std::path::{Component, Path, PathBuf};

/// The name of the folder the application is put in.
pub(crate) const APP_FOLDER: &str = "mandalia";
/// The most folders one listing shows.
const MAX_LISTED: usize = 400;

/// A path as parts that compare the way the system compares them.
fn parts(path: &Path) -> Vec<String> {
    path.components()
        .filter_map(|part| match part {
            Component::Prefix(prefix) => Some(prefix.as_os_str().to_string_lossy().to_string()),
            Component::Normal(name) => Some(name.to_string_lossy().to_string()),
            Component::RootDir | Component::CurDir | Component::ParentDir => None,
        })
        .map(|part| {
            if cfg!(windows) {
                part.to_lowercase()
            } else {
                part
            }
        })
        .collect()
}

pub fn same(a: &Path, b: &Path) -> bool {
    parts(a) == parts(b)
}

/// True when `inner` is `outer` or somewhere inside it.
pub fn inside(inner: &Path, outer: &Path) -> bool {
    let (inner, outer) = (parts(inner), parts(outer));
    !outer.is_empty() && inner.starts_with(&outer)
}

/// The folder the application goes in for what the person chose: the chosen
/// folder itself when it is already named mandalia, else a folder of that
/// name inside it.
pub(crate) fn install_target(host: &Host, chosen: &str) -> PathBuf {
    if chosen.is_empty() {
        return host.default_install.clone();
    }
    let path = PathBuf::from(chosen);
    let named = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(APP_FOLDER));
    if named { path } else { path.join(APP_FOLDER) }
}

/// Where new projects go.
pub(crate) fn projects_home(host: &Host, answers: &Answers) -> PathBuf {
    if answers.folders.projects.is_empty() {
        host.default_projects.clone()
    } else {
        PathBuf::from(&answers.folders.projects)
    }
}

impl Host {
    /// This host with the application folder the answers choose. Once the
    /// application is installed its folder is fixed, whatever the answers say.
    pub fn placed(&self, answers: &Answers) -> Host {
        // Look again each time: setup may have installed it a moment ago.
        let mut host = self.clone().located();
        if !host.installed() {
            host.install_dir = install_target(self, &answers.folders.install);
        }
        host
    }
}

/// A folder that already holds a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    pub id: String,
    pub path: PathBuf,
}

impl Repository {
    pub(crate) fn has_git(&self, host: &Host) -> bool {
        host.exists(&self.path.join(".git"))
    }
}

/// A project id made from a folder's name: lower-case letters, digits and
/// hyphens, starting with a letter, and not one already taken.
pub fn project_id(folder: &Path, taken: &[String]) -> String {
    let name = folder
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut id = String::new();
    for c in name.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    if !id.starts_with(|c: char| c.is_ascii_lowercase()) {
        id.insert_str(0, "project-");
    }
    let base: String = id.trim_end_matches('-').chars().take(26).collect();
    let base = base.trim_end_matches('-').to_string();
    (1..)
        .map(|n| {
            if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|candidate| !taken.contains(candidate))
        .unwrap_or_default()
}

/// The project folders in the answers, each with the id it gets. The ids are
/// given in the order of the paths, so the same folders give the same ids
/// whatever order they were typed in. (A folder named twice is refused by
/// `problems` before anything is written.)
pub fn repositories(answers: &Answers) -> Vec<Repository> {
    let mut texts: Vec<&String> = answers.folders.repositories.iter().collect();
    texts.sort();
    let mut out: Vec<Repository> = Vec::new();
    for text in texts {
        let path = PathBuf::from(text);
        let taken: Vec<String> = out.iter().map(|r| r.id.clone()).collect();
        out.push(Repository {
            id: project_id(&path, &taken),
            path,
        });
    }
    out
}

/// Folders a file-syncing program keeps in step with a server. A repository
/// in one can be damaged while agents work in it.
fn looks_synced(path: &Path) -> Option<&'static str> {
    const NAMES: [(&str, &str); 5] = [
        ("onedrive", "OneDrive"),
        ("dropbox", "Dropbox"),
        ("google drive", "Google Drive"),
        ("icloud drive", "iCloud Drive"),
        ("iclouddrive", "iCloud Drive"),
    ];
    path.components().find_map(|part| {
        let Component::Normal(name) = part else {
            return None;
        };
        let name = name.to_string_lossy().to_lowercase();
        NAMES
            .iter()
            .find(|(start, _)| name.starts_with(start))
            .map(|(_, shown)| *shown)
    })
}

/// Folders that belong to the system and need administrator rights.
fn system_folders() -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }
    [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "SystemRoot",
    ]
    .iter()
    .filter_map(std::env::var_os)
    .map(PathBuf::from)
    .collect()
}

fn outside_test_root(host: &Host, path: &Path) -> bool {
    host.root.as_deref().is_some_and(|root| !inside(path, root))
}

/// Everything about the chosen folders that setup cannot go on with, in
/// words a person can act on. `host` is the host before any choice is applied.
pub fn problems(host: &Host, answers: &Answers) -> Vec<String> {
    let mut out = Vec::new();
    let chosen = &answers.folders;
    let host = &host.placed(answers);
    let target = host.install_dir.clone();

    if host.installed() {
        if !chosen.install.is_empty() && !same(&install_target(host, &chosen.install), &target) {
            out.push(format!(
                "Where to install: mandalia is already installed in {}. To move it, uninstall it, then run setup again and choose the new folder. Your instance and its credentials are kept.",
                target.display()
            ));
        }
    } else if !chosen.install.is_empty() {
        if outside_test_root(host, &target) {
            out.push(
                "Where to install: in a test root, choose a folder inside the test folder."
                    .to_string(),
            );
        } else if system_folders().iter().any(|dir| inside(&target, dir)) {
            out.push(format!(
                "Where to install: {} belongs to Windows and needs administrator rights. mandalia installs for you alone, without them. Choose a folder inside your user folder, or on another drive.",
                target.display()
            ));
        } else if inside(&target, &host.data_dir) || inside(&host.data_dir, &target) {
            out.push(format!(
                "Where to install: keep it apart from {}, where mandalia keeps its data and the progress of setup, so removing one never touches the other.",
                host.data_dir.display()
            ));
        } else if host.is_file(&target) {
            out.push(format!(
                "Where to install: {} is a file, not a folder.",
                target.display()
            ));
        } else if host.is_dir(&target) && host.has_contents(&target) {
            out.push(format!(
                "Where to install: {} already has other things in it. Choose an empty folder, or one that does not exist yet.",
                target.display()
            ));
        } else if !nearest_folder(host, &target).is_absolute() {
            out.push(format!(
                "Where to install: there is no drive or folder to put {} in.",
                target.display()
            ));
        }
    }

    let home = projects_home(host, answers);
    if !chosen.projects.is_empty() {
        if outside_test_root(host, &home) {
            out.push(
                "Projects folder: in a test root, choose a folder inside the test folder."
                    .to_string(),
            );
        } else if host.is_file(&home) {
            out.push(format!(
                "Projects folder: {} is a file, not a folder.",
                home.display()
            ));
        } else if !nearest_folder(host, &home).is_absolute() {
            out.push(format!(
                "Projects folder: there is no drive or folder to put {} in.",
                home.display()
            ));
        }
    }
    if inside(&home, &target) || inside(&target, &home) {
        out.push(
            "Projects folder: keep it apart from the folder mandalia is installed in, so removing one never touches the other."
                .to_string(),
        );
    } else if inside(&home, &host.data_dir) || system_folders().iter().any(|dir| inside(&home, dir))
    {
        out.push(format!(
            "Projects folder: {} is a folder mandalia or Windows keeps for itself. Choose another.",
            home.display()
        ));
    }

    let listed = repositories(answers);
    for (index, repository) in listed.iter().enumerate() {
        let path = &repository.path;
        let place = format!("Project folder {}", path.display());
        if !host.is_dir(path) {
            out.push(format!("{place}: there is no such folder."));
        } else if inside(path, &target) || inside(path, &host.data_dir) {
            out.push(format!(
                "{place}: it is inside a folder mandalia keeps for itself. Choose another."
            ));
        } else if same(path, &home) {
            out.push(format!(
                "{place}: this is the projects folder itself. Add the folders inside it, one for each project."
            ));
        } else if listed
            .iter()
            .take(index)
            .any(|earlier| same(&earlier.path, path))
        {
            out.push(format!("{place}: it is in the list twice."));
        }
    }
    out
}

fn synced_note(path: &Path) -> String {
    looks_synced(path).map_or_else(String::new, |name| {
        format!(
            " This folder looks like one {name} keeps in step with its server, which can damage a project while agents work in it. A folder that is not synced is safer."
        )
    })
}

/// The Folders step: what was chosen, checked against this machine.
pub fn checks(host: &Host, answers: &Answers) -> Vec<Check> {
    let found = problems(host, answers);
    if !found.is_empty() {
        return found
            .into_iter()
            .map(|problem| {
                Check::new("folders", "Folders", Verdict::Fail, problem)
                    .fix("Change it on this page, then continue.")
            })
            .collect();
    }
    let host = &host.placed(answers);
    let target = host.install_dir.clone();
    let mut out = vec![Check::new(
        "install-folder",
        "Application",
        Verdict::Pass,
        format!("mandalia goes in {}.", target.display()),
    )];

    let home = projects_home(host, answers);
    let synced = synced_note(&home);
    out.push(Check::new(
        "projects-folder",
        "Projects folder",
        if synced.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Warn
        },
        format!(
            "New projects go in {}, one folder each.{synced}",
            home.display()
        ),
    ));

    for repository in repositories(answers) {
        let synced = synced_note(&repository.path);
        let (verdict, kind) = if repository.has_git(host) {
            (Verdict::Pass, "A Git repository.")
        } else {
            (Verdict::Info, "Not a Git repository yet.")
        };
        out.push(Check::new(
            &format!("project-{}", repository.id),
            &format!("Project \"{}\"", repository.id),
            if synced.is_empty() {
                verdict
            } else {
                Verdict::Warn
            },
            format!(
                "{}. {kind} Setup notes where it is and changes nothing in it.{synced}",
                repository.path.display()
            ),
        ));
    }
    out
}

// ---------------------------------------------------------------- choosing a folder

#[derive(Clone, Debug, Serialize)]
pub struct Spot {
    pub label: String,
    pub path: String,
}

/// What the folder chooser shows: one folder, the folders inside it, and
/// places to start from. Folder names only, never files.
#[derive(Clone, Debug, Serialize)]
pub struct Listing {
    pub path: String,
    /// Empty at the top of a drive.
    pub parent: String,
    pub folders: Vec<String>,
    /// True when there are more folders than the list shows.
    pub more: bool,
    pub places: Vec<Spot>,
    pub note: String,
}

fn places(host: &Host) -> Vec<Spot> {
    let place = |label: &str, path: &Path| Spot {
        label: label.to_string(),
        path: path.display().to_string(),
    };
    if let Some(root) = &host.root {
        return vec![place("Test folder", root)];
    }
    let mut out = Vec::new();
    let home = host.machine().identity().home;
    if host.is_dir(&home) {
        out.push(place("Your user folder", &home));
    }
    if cfg!(windows) {
        for letter in 'C'..='Z' {
            let drive = PathBuf::from(format!("{letter}:\\"));
            if host.is_dir(&drive) {
                out.push(place(&format!("Drive {letter}:"), &drive));
            }
        }
    } else {
        out.push(place("This computer", Path::new("/")));
    }
    out
}

/// Lists the folders inside `path`. An empty path starts at the person's
/// own folder. A folder that does not exist shows the nearest one that does.
pub fn list(host: &Host, path: &str) -> Listing {
    let places = places(host);
    let mut note = String::new();
    let start = if path.is_empty() || !Path::new(path).is_absolute() {
        places
            .first()
            .map_or_else(|| PathBuf::from("."), |place| PathBuf::from(&place.path))
    } else {
        PathBuf::from(path)
    };
    let dir = if host.is_dir(&start) {
        start
    } else {
        note = format!(
            "{} does not exist yet. This is the nearest folder that does.",
            start.display()
        );
        nearest_folder(host, &start)
    };

    let mut folders: Vec<String> = Vec::new();
    match host.machine().list(&dir) {
        Ok(items) => {
            for item in items {
                if item.name.starts_with('.') || item.name.starts_with('$') || item.hidden {
                    continue;
                }
                if item.dir {
                    folders.push(item.name);
                }
            }
        }
        Err(_) => note = "This folder cannot be opened.".to_string(),
    }
    folders.sort_by_key(|name| name.to_lowercase());
    let more = folders.len() > MAX_LISTED;
    folders.truncate(MAX_LISTED);
    Listing {
        path: dir.display().to_string(),
        parent: dir
            .parent()
            .map(|parent| parent.display().to_string())
            .unwrap_or_default(),
        folders,
        more,
        places,
        note,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::fs;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("mandalia-folders-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(&dir).unwrap()
    }

    fn chosen(install: &Path, projects: &Path, repositories: &[&Path]) -> Answers {
        let mut answers = Answers::default();
        answers.folders.install = install.display().to_string();
        answers.folders.projects = projects.display().to_string();
        answers.folders.repositories = repositories
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        answers
    }

    #[test]
    fn the_application_goes_in_a_folder_named_for_it() {
        let root = scratch("target");
        let host = Host::sandbox(&root);
        assert_eq!(install_target(&host, ""), host.default_install);
        let apps = root.join("apps");
        let text = apps.display().to_string();
        assert_eq!(install_target(&host, &text), apps.join("mandalia"));
        let named = apps.join("Mandalia");
        assert_eq!(install_target(&host, &named.display().to_string()), named);
    }

    #[test]
    fn defaults_have_no_problems_and_change_nothing() {
        let root = scratch("defaults");
        let host = Host::sandbox(&root);
        let answers = Answers::default();
        assert_eq!(problems(&host, &answers), Vec::<String>::new());
        let found = checks(&host, &answers);
        assert!(
            found.iter().all(|c| c.verdict == Verdict::Pass),
            "{found:?}"
        );
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn a_folder_with_other_things_in_it_is_refused() {
        let root = scratch("occupied");
        let host = Host::sandbox(&root);
        let busy = root.join("apps").join("mandalia");
        fs::create_dir_all(&busy).unwrap();
        fs::write(busy.join("notes.txt"), "mine").unwrap();
        let answers = chosen(&root.join("apps"), &root.join("work"), &[]);
        let found = problems(&host, &answers);
        assert!(
            found.iter().any(|p| p.contains("other things in it")),
            "{found:?}"
        );
        fs::remove_file(busy.join("notes.txt")).unwrap();
        assert_eq!(problems(&host, &answers), Vec::<String>::new());
    }

    #[test]
    fn a_test_root_keeps_its_folders_inside_itself() {
        let root = scratch("inside");
        let other = scratch("inside-other");
        let host = Host::sandbox(&root);
        let found = problems(&host, &chosen(&other, &other.join("work"), &[]));
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|p| p.contains("inside the test folder")));
    }

    #[test]
    fn the_projects_folder_and_the_application_stay_apart() {
        let root = scratch("apart");
        let host = Host::sandbox(&root);
        let apps = root.join("apps");
        let found = problems(
            &host,
            &chosen(&apps, &apps.join("mandalia").join("work"), &[]),
        );
        assert!(
            found.iter().any(|p| p.contains("keep it apart")),
            "{found:?}"
        );
    }

    #[test]
    fn project_folders_must_exist_and_be_listed_once() {
        let root = scratch("projects");
        let host = Host::sandbox(&root);
        let site = root.join("code").join("My Site");
        fs::create_dir_all(site.join(".git")).unwrap();
        let plain = root.join("code").join("2nd try");
        fs::create_dir_all(&plain).unwrap();
        let gone = root.join("code").join("gone");

        let answers = chosen(&root.join("apps"), &root.join("work"), &[&site, &plain]);
        assert_eq!(problems(&host, &answers), Vec::<String>::new());
        let listed = repositories(&answers);
        // In the order of the paths, not the order they were typed in.
        assert_eq!(listed[0].id, "project-2nd-try");
        assert_eq!(listed[1].id, "my-site");
        assert!(!listed[0].has_git(&host) && listed[1].has_git(&host));
        let found = checks(&host, &answers);
        assert_eq!(found[2].verdict, Verdict::Info);
        assert_eq!(found[3].verdict, Verdict::Pass);

        let answers = chosen(
            &root.join("apps"),
            &root.join("work"),
            &[&site, &gone, &site],
        );
        let found = problems(&host, &answers);
        assert!(
            found.iter().any(|p| p.contains("no such folder")),
            "{found:?}"
        );
        assert!(found.iter().any(|p| p.contains("twice")), "{found:?}");
        // Nothing was written anywhere while looking.
        assert!(!root.join("apps").exists() && !root.join("work").exists());
    }

    #[test]
    fn two_folders_with_one_name_get_two_ids() {
        let taken = vec!["site".to_string()];
        assert_eq!(project_id(Path::new("/a/site"), &[]), "site");
        assert_eq!(project_id(Path::new("/b/Site"), &taken), "site-2");
        assert_eq!(project_id(Path::new("/c/---"), &[]), "project");
        let long = project_id(
            Path::new("/c/a-very-long-folder-name-that-goes-on-and-on"),
            &[],
        );
        assert!(long.len() <= 32 && crate::model::valid_id(&long), "{long}");
    }

    #[test]
    fn a_synced_folder_is_warned_about() {
        let root = scratch("synced");
        let host = Host::sandbox(&root);
        let answers = chosen(
            &root.join("apps"),
            &root.join("OneDrive - Work").join("code"),
            &[],
        );
        let found = checks(&host, &answers);
        assert_eq!(found[1].verdict, Verdict::Warn);
        assert!(found[1].detail.contains("OneDrive"));
    }

    #[test]
    fn the_chooser_lists_folders_and_never_files() {
        let root = scratch("chooser");
        let host = Host::sandbox(&root);
        fs::create_dir_all(root.join("beta")).unwrap();
        fs::create_dir_all(root.join("Alpha")).unwrap();
        fs::create_dir_all(root.join(".hidden")).unwrap();
        fs::write(root.join("file.txt"), "x").unwrap();

        let listing = list(&host, "");
        assert_eq!(listing.path, root.display().to_string());
        assert_eq!(listing.folders, vec!["Alpha", "beta"]);
        assert_eq!(listing.places.len(), 1);

        let missing = root.join("beta").join("not").join("there");
        let listing = list(&host, &missing.display().to_string());
        assert_eq!(listing.path, root.join("beta").display().to_string());
        assert!(listing.note.contains("does not exist yet"));
        assert_eq!(listing.parent, root.display().to_string());
    }
}
