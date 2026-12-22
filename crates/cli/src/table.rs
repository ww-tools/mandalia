//! The one table of commands. The command line reads its words from it, and the help,
//! `docs/cli.md` and the parity answer are written from it, so none of them can differ.

use crate::make::{self, Make};
use crate::plain::Show;

/// One option: its name, the word that stands for its value (empty for a switch) and what it
/// does.
pub(crate) struct Opt {
    pub name: &'static str,
    pub value: &'static str,
    pub help: &'static str,
}

const fn opt(name: &'static str, value: &'static str, help: &'static str) -> Opt {
    Opt { name, value, help }
}

/// The commands that need no request of their own.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Local {
    Setup,
    Doctor,
    Uninstall,
    SecretList,
    Agents,
    Serve,
    Stop,
    ConfigCheck,
    ConfigShow,
    Replay,
    /// A worker of its own (`runner`).
    Worker,
    /// What a worker starts inside a step's container.
    StepPlay,
    /// The model relay a worker puts beside a step that may reach only its model.
    Relay,
    Parity,
    Watch,
    Blob,
    Version,
    /// Signing an account in with the program's own sign-in, and out.
    SignIn,
    SignOut,
    Help,
}

#[derive(Clone, Copy)]
pub(crate) enum Run {
    /// One request to a route of the kernel.
    Api(&'static str, &'static str, Make, Show),
    /// Work of its own. The route it reads, if it reads one; else why no control of the app
    /// does this, or which control does.
    Local(Local, Reach),
}

/// Where the same thing is found outside the command line.
#[derive(Clone, Copy)]
pub(crate) enum Reach {
    Route(&'static str, &'static str),
    /// No control of the app, with the reason.
    Automation(&'static str),
    /// A view or control of the app.
    App(&'static str),
}

pub(crate) struct Cmd {
    /// One or two words.
    pub name: &'static str,
    /// The words that follow, as the help writes them.
    pub args: &'static str,
    pub about: &'static str,
    pub options: &'static [Opt],
    pub run: Run,
}

const fn api(
    name: &'static str,
    args: &'static str,
    about: &'static str,
    method: &'static str,
    path: &'static str,
    make: Make,
    show: Show,
) -> Cmd {
    Cmd {
        name,
        args,
        about,
        options: &[],
        run: Run::Api(method, path, make, show),
    }
}

const fn local(
    name: &'static str,
    args: &'static str,
    about: &'static str,
    what: Local,
    reach: Reach,
) -> Cmd {
    Cmd {
        name,
        args,
        about,
        options: &[],
        run: Run::Local(what, reach),
    }
}

impl Cmd {
    const fn with(mut self, options: &'static [Opt]) -> Cmd {
        self.options = options;
        self
    }
}

use Reach::{App, Automation, Route};
use Show::{List, Record};

const PAGED: &[Opt] = &[
    opt("--after", "CURSOR", "Go on from where the last page ended."),
    opt("--limit", "N", "Show at most this many."),
];

const TICKET: Show = List(&["id", "stage", "project", "title"]);
const PROJECT: Show = List(&["id", "key", "name", "folder"]);

/// Every command.
pub(crate) const COMMANDS: &[Cmd] = &[
    local(
        "serve",
        "",
        "Run the work engine for a data folder until it is told to stop.",
        Local::Serve,
        Automation("The app starts and stops it by itself."),
    )
    .with(&[
        opt(
            "--migrate",
            "",
            "Bring older records up to date, after a backup.",
        ),
        opt("--web", "FOLDER", "Where the built interface is."),
        opt(
            "--listen-all",
            "",
            "Answer on every address of this container; publish the port to this computer only.",
        ),
        opt(
            "--session-secret-file",
            "FILE",
            "The secret the app shows to be given a window.",
        ),
        opt(
            "--stop-on-stdin-close",
            "",
            "Stop when the program that started it goes away.",
        ),
    ]),
    local(
        "runner",
        "",
        "Run a worker that takes work from a running work engine.",
        Local::Worker,
        Automation("A worker on another computer has no window."),
    )
    .with(&[
        opt(
            "--kernel",
            "ADDRESS",
            "Where the work engine listens for workers, as host and port.",
        ),
        opt(
            "--token-file",
            "FILE",
            "A file holding the key made with: mandalia tokens new",
        ),
        opt(
            "--name",
            "NAME",
            "What tells this worker's containers apart.",
        ),
    ]),
    local(
        "step play",
        "FILE",
        "Play a practice script; a worker starts this inside a step.",
        Local::StepPlay,
        Automation("The workers' own step; no person uses it."),
    ),
    local(
        "relay",
        "",
        "Pass a step's secure connections to the listed names only; a worker starts this.",
        Local::Relay,
        Automation("The workers' own helper; no person uses it."),
    )
    .with(&[
        opt(
            "--listen",
            "ADDRESS",
            "Where to listen, as address and port.",
        ),
        opt(
            "--from",
            "NETWORK",
            "The only network whose callers are served, such as 172.20.0.0/16.",
        ),
        opt(
            "--allow",
            "NAME",
            "A name that may be reached, as name or name:port (443). May be repeated.",
        ),
        opt(
            "--allow-private",
            "",
            "For tests: let a name point inside the local network.",
        ),
    ]),
    local(
        "stop",
        "",
        "Ask a running work engine to stop.",
        Local::Stop,
        Automation("The app stops it when you quit."),
    ),
    local(
        "setup",
        "",
        "Set up mandalia, or with --data-root only a data folder.",
        Local::Setup,
        App("setup"),
    )
    .with(&[
        opt("--defaults", "", "Every default answer, no questions."),
        opt("--answers", "FILE", "Answers from a file, no questions."),
        opt(
            "--dry-run",
            "",
            "Show what would change and change nothing.",
        ),
        opt(
            "--no-browser",
            "",
            "Serve setup on a local address, with no window.",
        ),
        opt("--resume", "", "Go on after a restart of the computer."),
    ]),
    local(
        "doctor",
        "",
        "Check what setup installed on this computer.",
        Local::Doctor,
        App("advanced.system"),
    )
    .with(&[opt(
        "--fix",
        "",
        "Repair what can be repaired without changing your choices.",
    )]),
    local(
        "uninstall",
        "",
        "Remove what setup installed; your data is kept.",
        Local::Uninstall,
        Automation("The computer's own list of programs removes it."),
    )
    .with(&[
        opt("--yes", "", "Do not ask first."),
        opt(
            "--delete-data",
            "NAME",
            "Also delete the instance with this name.",
        ),
    ]),
    local(
        "secret list",
        "",
        "List the keys an install holds, read from its files; never a value.",
        Local::SecretList,
        App("settings.keys"),
    ),
    local(
        "agents",
        "",
        "List the roles and what each may do.",
        Local::Agents,
        App("settings.agents"),
    )
    .with(&[opt(
        "--brief",
        "ROLE",
        "Print one role's brief as it receives it.",
    )]),
    local(
        "config check",
        "[FILE]",
        "Check a settings file and name every problem.",
        Local::ConfigCheck,
        App("settings"),
    ),
    local(
        "config show",
        "",
        "Show the settings file as it would be used, with no keys.",
        Local::ConfigShow,
        App("settings"),
    ),
    local(
        "replay",
        "INCIDENT|FROM..TO",
        "Play the recorded steps again and show where a problem was decided.",
        Local::Replay,
        Automation("A tool for whoever looks into a fault."),
    )
    .with(&[opt(
        "--save",
        "FOLDER",
        "Write the run as a scenario file into this folder.",
    )]),
    api(
        "status",
        "",
        "What is going on.",
        "GET",
        "/api/v1/status",
        make::nothing,
        Show::Status,
    ),
    local(
        "watch",
        "",
        "Print what happens as it happens.",
        Local::Watch,
        Route("GET", "/api/v1/stream"),
    )
    .with(&[opt("--count", "N", "Stop after this many events.")]),
    api(
        "projects list",
        "",
        "The projects.",
        "GET",
        "/api/v1/projects",
        make::query,
        PROJECT,
    )
    .with(PAGED),
    api(
        "projects show",
        "ID",
        "One project.",
        "GET",
        "/api/v1/projects/{id}",
        make::nothing,
        Record,
    ),
    api(
        "projects add",
        "FOLDER|ADDRESS",
        "Add a project from a folder or an address.",
        "POST",
        "/api/v1/projects",
        make::add_project,
        Record,
    )
    .with(&[opt("--name", "NAME", "What to call it.")]),
    api(
        "projects remove",
        "ID",
        "Stop using a project. Its folder is left alone.",
        "DELETE",
        "/api/v1/projects/{id}",
        make::nothing,
        Record,
    ),
    api(
        "projects folders",
        "",
        "The folders a project may be added from.",
        "GET",
        "/api/v1/folders",
        make::query,
        Record,
    )
    .with(&[opt("--path", "FOLDER", "Look inside this folder.")]),
    api(
        "projects manifest",
        "ID",
        "How the project is checked.",
        "GET",
        "/api/v1/projects/{id}/manifest",
        make::nothing,
        Show::Text("text"),
    ),
    api(
        "projects save-manifest",
        "ID",
        "File a request that changes how the project is checked.",
        "POST",
        "/api/v1/projects/{id}/manifest",
        make::save_manifest,
        Record,
    )
    .with(&[opt("--file", "FILE", "The new text.")]),
    api(
        "projects onboard",
        "ID",
        "Read a project and propose how to check it.",
        "POST",
        "/api/v1/projects/{id}/onboard",
        make::nothing,
        Record,
    ),
    api(
        "projects proposal",
        "ID",
        "Show the proposal of how to check a project.",
        "GET",
        "/api/v1/projects/{id}/onboard",
        make::nothing,
        Record,
    ),
    api(
        "projects accept",
        "ID",
        "File a request that saves the proposal.",
        "POST",
        "/api/v1/projects/{id}/onboard/accept",
        make::nothing,
        Record,
    ),
    api(
        "drafts new",
        "PROJECT TEXT",
        "Have requests written up from what you want.",
        "POST",
        "/api/v1/drafts",
        make::new_draft,
        Record,
    ),
    api(
        "drafts show",
        "ID",
        "Show a draft as far as it is.",
        "GET",
        "/api/v1/drafts/{id}",
        make::nothing,
        Record,
    ),
    api(
        "drafts change",
        "ID TEXT",
        "Say it again, or answer a question.",
        "POST",
        "/api/v1/drafts/{id}/revise",
        make::revise_draft,
        Record,
    ),
    api(
        "drafts start",
        "ID",
        "File the requests of a ready draft.",
        "POST",
        "/api/v1/drafts/{id}/start",
        make::nothing,
        Record,
    ),
    api(
        "drafts drop",
        "ID",
        "Throw a draft away.",
        "DELETE",
        "/api/v1/drafts/{id}",
        make::nothing,
        Record,
    ),
    api(
        "tickets list",
        "",
        "Requests and tasks.",
        "GET",
        "/api/v1/tickets",
        make::query,
        TICKET,
    )
    .with(&[
        opt("--project", "ID", "Only this project."),
        opt("--state", "STAGE", "Only those at this stage."),
        opt("--needs-you", "", "Only those that wait for you."),
        opt("--after", "CURSOR", "Go on from where the last page ended."),
        opt("--limit", "N", "Show at most this many."),
    ]),
    api(
        "tickets show",
        "ID",
        "One request with its history.",
        "GET",
        "/api/v1/tickets/{id}",
        make::nothing,
        Record,
    ),
    api(
        "tickets new",
        "",
        "File a request.",
        "POST",
        "/api/v1/tickets",
        make::new_ticket,
        Record,
    )
    .with(&[
        opt("--project", "ID", "The project it is for."),
        opt("--title", "TEXT", "A short name for it."),
        opt("--body", "TEXT", "What is wanted."),
        opt("--effort", "SIZE", "small, standard or large."),
        opt(
            "--done-when",
            "TEXT",
            "A sentence that must be true; may be repeated.",
        ),
        opt(
            "--check",
            "COMMAND",
            "A command that must succeed; may be repeated.",
        ),
    ]),
    api(
        "tickets diff",
        "ID",
        "What a request changed.",
        "GET",
        "/api/v1/tickets/{id}/diff",
        make::nothing,
        Show::Diff,
    ),
    api(
        "tickets cancel",
        "ID",
        "Cancel a request.",
        "POST",
        "/api/v1/tickets/{id}/cancel",
        make::nothing,
        Record,
    ),
    api(
        "tickets restart",
        "ID",
        "Try a stuck request again.",
        "POST",
        "/api/v1/tickets/{id}/restart",
        make::restart,
        Record,
    )
    .with(&[opt("--change", "TEXT", "What to do differently.")]),
    api(
        "tickets undo",
        "ID",
        "File a request that takes a published change back.",
        "POST",
        "/api/v1/tickets/{id}/undo",
        make::nothing,
        Record,
    ),
    api(
        "needs-you",
        "",
        "What waits for you, oldest first.",
        "GET",
        "/api/v1/needs-you",
        make::query,
        List(&["kind", "id", "ticket", "text", "summary", "cause"]),
    )
    .with(PAGED),
    api(
        "answer",
        "ID CHOICE",
        "Answer a question, or skip a to-do.",
        "POST",
        "/api/v1/questions/{id}/answer",
        make::answer,
        Record,
    ),
    api(
        "approve",
        "STEP",
        "Approve what waits at a step.",
        "POST",
        "/api/v1/approvals/{step}/decide",
        make::approve,
        Record,
    ),
    api(
        "reject",
        "STEP",
        "Ask for changes instead of approving.",
        "POST",
        "/api/v1/approvals/{step}/decide",
        make::reject,
        Record,
    )
    .with(&[opt("--note", "TEXT", "What should change.")]),
    api(
        "runs list",
        "",
        "The runs, newest first.",
        "GET",
        "/api/v1/runs",
        make::query,
        List(&["id", "state", "project", "pipeline", "ticket"]),
    )
    .with(PAGED),
    api(
        "runs show",
        "ID",
        "One run with its steps.",
        "GET",
        "/api/v1/runs/{id}",
        make::nothing,
        Record,
    ),
    api(
        "runs artifacts",
        "ID",
        "The files a run produced.",
        "GET",
        "/api/v1/runs/{id}/artifacts",
        make::nothing,
        Record,
    ),
    api(
        "runs start",
        "PROJECT PIPELINE",
        "Start a project's own steps.",
        "POST",
        "/api/v1/projects/{id}/pipelines/{pipeline}/start",
        make::nothing,
        Record,
    ),
    api(
        "attempts show",
        "ID",
        "One attempt.",
        "GET",
        "/api/v1/attempts/{id}",
        make::nothing,
        Record,
    ),
    api(
        "logs",
        "ATTEMPT",
        "The log of an attempt.",
        "GET",
        "/api/v1/attempts/{id}/log",
        make::query,
        Show::Text("text"),
    )
    .with(&[opt("--from", "BYTE", "Start at this place in the log.")]),
    local(
        "blob",
        "HASH",
        "Write out a file that a step produced.",
        Local::Blob,
        Route("GET", "/api/v1/blobs/{hash}"),
    ),
    api(
        "activity",
        "",
        "What happened, newest first.",
        "GET",
        "/api/v1/activity",
        make::query,
        List(&["at", "sentence", "ticket", "run", "step", "attempt"]),
    )
    .with(&[
        opt("--project", "ID", "Only this project."),
        opt("--ticket", "ID", "Only this request."),
        opt("--after", "CURSOR", "Go on from where the last page ended."),
        opt("--limit", "N", "Show at most this many."),
    ]),
    api(
        "pause",
        "",
        "Stop new work from starting.",
        "POST",
        "/api/v1/pause",
        make::nothing,
        Show::Status,
    ),
    api(
        "resume",
        "",
        "Let work start again.",
        "POST",
        "/api/v1/resume",
        make::nothing,
        Show::Status,
    ),
    api(
        "services list",
        "",
        "The services.",
        "GET",
        "/api/v1/services",
        make::query,
        List(&["id", "status.state", "enabled", "name"]),
    )
    .with(PAGED),
    api(
        "services enable",
        "ID",
        "Switch a service on.",
        "POST",
        "/api/v1/services/{id}/enable",
        make::nothing,
        Record,
    ),
    api(
        "services disable",
        "ID",
        "Switch a service off.",
        "POST",
        "/api/v1/services/{id}/disable",
        make::nothing,
        Record,
    ),
    api(
        "schedules list",
        "",
        "The schedules.",
        "GET",
        "/api/v1/schedules",
        make::query,
        List(&["id", "enabled", "when", "name"]),
    )
    .with(PAGED),
    api(
        "schedules enable",
        "ID",
        "Switch a schedule on.",
        "POST",
        "/api/v1/schedules/{id}/enable",
        make::nothing,
        Record,
    ),
    api(
        "schedules disable",
        "ID",
        "Switch a schedule off.",
        "POST",
        "/api/v1/schedules/{id}/disable",
        make::nothing,
        Record,
    ),
    api(
        "schedules run",
        "ID",
        "Run a schedule now.",
        "POST",
        "/api/v1/schedules/{id}/run",
        make::nothing,
        Record,
    ),
    api(
        "metrics",
        "",
        "How the work is going, in numbers.",
        "GET",
        "/api/v1/metrics",
        make::nothing,
        Record,
    ),
    api(
        "incidents list",
        "",
        "The problems.",
        "GET",
        "/api/v1/incidents",
        make::query,
        List(&["id", "status.state", "summary"]),
    )
    .with(PAGED),
    api(
        "incidents show",
        "ID",
        "What happened before a problem.",
        "GET",
        "/api/v1/incidents/{id}/replay",
        make::nothing,
        Record,
    ),
    api(
        "incidents clear",
        "ID",
        "Mark a problem as dealt with.",
        "POST",
        "/api/v1/incidents/{id}/clear",
        make::nothing,
        Record,
    ),
    api(
        "runners",
        "",
        "The workers.",
        "GET",
        "/api/v1/runners",
        make::query,
        List(&["id", "state", "used", "capacity", "labels"]),
    )
    .with(PAGED),
    api(
        "tokens new",
        "",
        "Make a one-time code for another worker.",
        "POST",
        "/api/v1/runners/tokens",
        make::nothing,
        Record,
    ),
    api(
        "roles",
        "",
        "The roles with their accounts and models.",
        "GET",
        "/api/v1/roles",
        make::query,
        List(&[
            "id",
            "effort",
            "account",
            "model",
            "doing.attempts",
            "doing.first_pass_rate",
        ]),
    )
    .with(PAGED),
    api(
        "config explain",
        "[KEY]",
        "What each setting means.",
        "GET",
        "/api/v1/config/schema",
        make::optional_key,
        Show::Schema,
    ),
    api(
        "config get",
        "[KEY]",
        "The settings in use.",
        "GET",
        "/api/v1/config",
        make::optional_key,
        Show::Values,
    ),
    api(
        "config set",
        "KEY VALUE ...",
        "Change settings.",
        "PATCH",
        "/api/v1/config",
        make::set_config,
        Show::Values,
    ),
    api(
        "config history",
        "",
        "Earlier versions of the settings.",
        "GET",
        "/api/v1/config/history",
        make::query,
        List(&["version", "at", "who", "summary"]),
    )
    .with(PAGED),
    api(
        "config restore",
        "VERSION",
        "Go back to an earlier version of the settings.",
        "POST",
        "/api/v1/config/history/{version}/restore",
        make::nothing,
        Record,
    ),
    api(
        "personal get",
        "",
        "Your own choices of look and notices.",
        "GET",
        "/api/v1/personal",
        make::nothing,
        Record,
    ),
    api(
        "personal set",
        "KEY VALUE ...",
        "Change your own choices.",
        "PATCH",
        "/api/v1/personal",
        make::set_personal,
        Record,
    ),
    api(
        "secrets list",
        "",
        "The keys by name; never a value.",
        "GET",
        "/api/v1/secrets",
        make::query,
        List(&["name", "set", "fingerprint", "label"]),
    )
    .with(PAGED),
    api(
        "secrets set",
        "NAME",
        "Store a key that is read from standard input.",
        "PUT",
        "/api/v1/secrets/{name}",
        make::secret_value,
        Record,
    ),
    api(
        "secrets test",
        "NAME",
        "Try a stored key with its provider.",
        "POST",
        "/api/v1/secrets/{name}/test",
        make::nothing,
        Record,
    ),
    api(
        "secrets remove",
        "NAME",
        "Remove a stored key.",
        "DELETE",
        "/api/v1/secrets/{name}",
        make::nothing,
        Record,
    ),
    api(
        "setup state",
        "",
        "How far setup has come.",
        "GET",
        "/api/v1/setup",
        make::nothing,
        Record,
    ),
    api(
        "setup choices",
        "",
        "The ways to sign in that this version offers.",
        "GET",
        "/api/v1/catalogue",
        make::nothing,
        Record,
    ),
    api(
        "setup step",
        "STEP ACTION",
        "Do or skip one step of setup. A key or a sign-in code is read from standard input.",
        "POST",
        "/api/v1/setup/{step}",
        make::setup_step,
        Record,
    )
    .with(&[
        opt(
            "--capacity",
            "N",
            "How much runs at once, for the workers step.",
        ),
        opt(
            "--folder",
            "FOLDER",
            "The folder of a project, for the project step.",
        ),
        opt("--option", "ID", "The way to connect, from setup choices."),
        opt("--account", "ID", "The AI account the action is about."),
        opt(
            "--accept-terms",
            "",
            "You read the terms and agree to them.",
        ),
        opt(
            "--field",
            "NAME",
            "What the key read from standard input is called; api_key if left out.",
        ),
    ]),
    api(
        "backups list",
        "",
        "The backups.",
        "GET",
        "/api/v1/backups",
        make::query,
        List(&["id", "at", "kind", "verified"]),
    )
    .with(PAGED),
    api(
        "backups make",
        "",
        "Make a backup now and try it out.",
        "POST",
        "/api/v1/backups",
        make::nothing,
        Record,
    ),
    api(
        "backups restore",
        "ID",
        "Put a backup in place at the next start.",
        "POST",
        "/api/v1/backups/{id}/restore",
        make::nothing,
        Record,
    ),
    api(
        "checks",
        "",
        "Check the running installation.",
        "GET",
        "/api/v1/doctor",
        make::nothing,
        Record,
    ),
    api(
        "checks repair",
        "ID",
        "Repair what a check found.",
        "POST",
        "/api/v1/doctor/{id}/repair",
        make::nothing,
        Record,
    ),
    api(
        "heartbeat",
        "",
        "When the regular check last ran, and how long each part took.",
        "GET",
        "/api/v1/heartbeat",
        make::nothing,
        Record,
    ),
    api(
        "about",
        "",
        "Version and licences.",
        "GET",
        "/api/v1/about",
        make::nothing,
        Record,
    ),
    local(
        "account sign-in",
        "ID",
        "Sign an AI account in with the AI program's own sign-in.",
        Local::SignIn,
        Automation("The app gets its own page for this; here the program is typed into."),
    )
    .with(&[opt(
        "--accept-terms",
        "",
        "You read the terms and agree to them.",
    )]),
    local(
        "account sign-out",
        "ID",
        "Sign an AI account out and remove its sign-in from this computer.",
        Local::SignOut,
        Automation("The app gets its own page for this."),
    ),
    local(
        "parity",
        "",
        "Each command and action with the app control that does the same.",
        Local::Parity,
        Route("GET", "/api/v1/parity"),
    ),
    local(
        "version",
        "",
        "The version of this program.",
        Local::Version,
        App("settings.about"),
    ),
    local(
        "help",
        "[COMMAND]",
        "What a command does.",
        Local::Help,
        Automation("Help for the command line itself."),
    ),
];
