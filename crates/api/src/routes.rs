//! The one route table. The dispatcher, the OpenAPI document and the parity table are all made
//! from it, so a handler that is not here cannot be reached.

use crate::dispatch::{Answer, App, Call};
use crate::error::ApiError;
use crate::handlers::{
    care, config, drafts, git, insight, needs, ops, projects, secrets, setup, system, tickets,
    work, worker,
};
use crate::shape::{Defs, Shape};
use crate::types::*;
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// No sign-in needed.
    Public,
    /// The window session, or an admin token.
    Window,
    /// An admin token (the shell's session secret counts for the grant of a window).
    Admin,
    /// A worker's token, on the workers' listener only.
    Runner,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Public => "public",
            Role::Window => "window",
            Role::Admin => "admin",
            Role::Runner => "runner",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// The control of the app that does the same thing (an id of `web/src/app/controls.ts`).
    App(&'static str),
    /// It only reads; the named view shows it.
    Shows(&'static str),
    /// No control, with the reason.
    Automation(&'static str),
}

pub(crate) type Schema = fn(&mut Defs) -> Value;

#[derive(Clone, Copy)]
pub(crate) enum Input {
    None,
    Json(Schema),
    /// Raw bytes.
    Bytes,
}

#[derive(Clone, Copy)]
pub(crate) enum Output {
    Json(Schema),
    /// Not JSON: the content type.
    Other(&'static str),
}

pub(crate) type Handler = fn(&App, &mut Call) -> Result<Answer, ApiError>;
pub(crate) type Check = fn(&App, &mut Call) -> Result<(), ApiError>;

pub struct Route {
    pub method: &'static str,
    /// With `{name}` for a part the caller fills in.
    pub path: &'static str,
    pub role: Role,
    pub summary: &'static str,
    pub control: Control,
    /// True when the route gives the engine a command and takes `Idempotency-Key`.
    pub command: bool,
    pub(crate) input: Input,
    pub(crate) output: Output,
    /// The names of the query parameters it takes; any other is refused.
    pub query: &'static [&'static str],
    /// The largest body it takes, in bytes.
    pub(crate) max_body: usize,
    /// True when only a worker that has registered may call.
    pub(crate) registered: bool,
    /// What else is asked of a worker before any of its upload is read.
    pub(crate) may: Option<Check>,
    pub(crate) handler: Handler,
}

impl Route {
    /// True for a route of the workers' listener.
    pub fn for_workers(&self) -> bool {
        self.path.starts_with("/runner/v1/")
    }

    const fn query(mut self, names: &'static [&'static str]) -> Route {
        self.query = names;
        self
    }

    const fn takes(mut self, schema: Schema) -> Route {
        self.input = Input::Json(schema);
        self
    }

    const fn takes_bytes(mut self, max_body: usize) -> Route {
        self.input = Input::Bytes;
        self.max_body = max_body;
        self
    }

    const fn command(mut self) -> Route {
        self.command = true;
        self
    }

    const fn gives(mut self, content_type: &'static str) -> Route {
        self.output = Output::Other(content_type);
        self
    }

    const fn registered(mut self) -> Route {
        self.registered = true;
        self
    }

    const fn only_if(mut self, check: Check) -> Route {
        self.may = Some(check);
        self
    }

    const fn up_to(mut self, max_body: usize) -> Route {
        self.max_body = max_body;
        self
    }
}

const SMALL: usize = 64 * 1024;
const REPORT: usize = 8 * 1024 * 1024;
const LOG: usize = 1024 * 1024;
pub(crate) const BLOB: usize = 64 * 1024 * 1024;
/// What a worker says it wants of the saved code.
const WANTS: usize = 8 * 1024 * 1024;
const PAGED: &[&str] = &["after", "limit"];

#[allow(clippy::too_many_arguments)]
const fn route(
    method: &'static str,
    path: &'static str,
    role: Role,
    control: Control,
    summary: &'static str,
    output: Schema,
    handler: Handler,
) -> Route {
    Route {
        method,
        path,
        role,
        summary,
        control,
        command: false,
        input: Input::None,
        output: Output::Json(output),
        query: &[],
        max_body: SMALL,
        registered: false,
        may: None,
        handler,
    }
}

use Control::{App as On, Automation, Shows};
use Role::{Admin, Public, Runner, Window};

const SCRIPTS: Control = Automation("The workers' own protocol; no person uses it.");

/// Every address this crate answers, apart from the interface's own files.
pub const ROUTES: &[Route] = &[
    route(
        "GET",
        "/healthz",
        Public,
        Automation("The supervisor's check that the program is up."),
        "The program is up.",
        Health::shape,
        system::healthz,
    ),
    route(
        "GET",
        "/readyz",
        Public,
        Automation("The supervisor's check that work can go on."),
        "Work is going on and can be saved.",
        Health::shape,
        system::readyz,
    ),
    route(
        "GET",
        "/enter/{code}",
        Public,
        Automation("The window opens it once, when it starts."),
        "Turns a single-use address into the window's sign-in.",
        Empty::shape,
        system::enter,
    )
    .gives("text/plain"),
    route(
        "POST",
        "/api/v1/session/grant",
        Admin,
        Automation("The app's shell asks for it before the window loads."),
        "Makes a single-use address for a new window.",
        Grant::shape,
        system::grant,
    ),
    route(
        "GET",
        "/api/v1/openapi.json",
        Window,
        Automation("For programs that use the interface."),
        "This description of the interface.",
        <Value as Shape>::shape,
        system::openapi,
    ),
    route(
        "GET",
        "/api/v1/status",
        Window,
        Shows("home"),
        "What is going on, for the top bar.",
        Status::shape,
        system::status,
    ),
    route(
        "GET",
        "/api/v1/stream",
        Window,
        Shows("home"),
        "Every audit event as it happens, and a tick.",
        Empty::shape,
        system::stream,
    )
    .gives("text/event-stream"),
    route(
        "GET",
        "/api/v1/projects",
        Window,
        Shows("projects"),
        "The projects.",
        <Page<Project>>::shape,
        projects::list,
    )
    .query(PAGED),
    route(
        "POST",
        "/api/v1/projects",
        Window,
        On("projects.add"),
        "Adds a project from a folder or an address.",
        Project::shape,
        projects::create,
    )
    .takes(CreateProjectBody::shape)
    .command(),
    route(
        "GET",
        "/api/v1/projects/{id}",
        Window,
        Shows("projects"),
        "One project.",
        Project::shape,
        projects::one,
    ),
    route(
        "DELETE",
        "/api/v1/projects/{id}",
        Window,
        On("projects.stop"),
        "Stops using a project; its folder is left alone.",
        Removed::shape,
        projects::remove,
    )
    .command(),
    route(
        "GET",
        "/api/v1/folders",
        Window,
        Shows("projects"),
        "The folders a person may choose from.",
        FolderListing::shape,
        projects::folders,
    )
    .query(&["path"]),
    route(
        "GET",
        "/api/v1/projects/{id}/manifest",
        Window,
        Shows("projects"),
        "How the project is checked, as text.",
        ManifestView::shape,
        projects::manifest,
    ),
    route(
        "POST",
        "/api/v1/projects/{id}/manifest",
        Window,
        On("projects.settings.save"),
        "Files a request that saves how the project is checked.",
        TicketSummary::shape,
        projects::save_manifest,
    )
    .takes(ManifestBody::shape)
    .up_to(SMALL * 4)
    .command(),
    route(
        "GET",
        "/api/v1/projects/{id}/onboard",
        Window,
        Shows("projects"),
        "The proposal of how to check a project.",
        OnboardView::shape,
        drafts::onboard,
    ),
    route(
        "POST",
        "/api/v1/projects/{id}/onboard",
        Window,
        On("projects.onboard.ask_again"),
        "Reads a project and proposes how to check it.",
        OnboardView::shape,
        drafts::start_onboard,
    )
    .command(),
    route(
        "POST",
        "/api/v1/projects/{id}/onboard/accept",
        Window,
        On("projects.onboard.accept"),
        "Files a request that saves the proposal.",
        TicketSummary::shape,
        drafts::accept_onboard,
    )
    .command(),
    route(
        "POST",
        "/api/v1/drafts",
        Window,
        On("home.add_request"),
        "Has requests written up from what was typed.",
        DraftView::shape,
        drafts::create,
    )
    .takes(CreateDraftBody::shape)
    .up_to(SMALL * 4)
    .command(),
    route(
        "GET",
        "/api/v1/drafts/{id}",
        Window,
        Shows("home"),
        "One draft, as far as it is.",
        DraftView::shape,
        drafts::one,
    ),
    route(
        "POST",
        "/api/v1/drafts/{id}/revise",
        Window,
        On("home.draft.change"),
        "Writes a draft up again from changed words or an answer.",
        DraftView::shape,
        drafts::revise,
    )
    .takes(ReviseDraftBody::shape)
    .up_to(SMALL * 4)
    .command(),
    route(
        "POST",
        "/api/v1/drafts/{id}/start",
        Window,
        On("home.draft.start"),
        "Files the requests of a ready draft.",
        StartDraftResponse::shape,
        drafts::start,
    )
    .command(),
    route(
        "DELETE",
        "/api/v1/drafts/{id}",
        Window,
        On("home.draft.cancel"),
        "Throws a draft away.",
        Removed::shape,
        drafts::remove,
    )
    .command(),
    route(
        "GET",
        "/api/v1/tickets",
        Window,
        Shows("home"),
        "The requests and tasks, newest first.",
        <Page<TicketSummary>>::shape,
        tickets::list,
    )
    .query(&["after", "limit", "project", "state", "needs_human"]),
    route(
        "POST",
        "/api/v1/tickets",
        Window,
        Automation(
            "A request is made through a draft, which the person can read and change first.",
        ),
        "Files a request.",
        TicketSummary::shape,
        tickets::create,
    )
    .takes(CreateTicketBody::shape)
    .up_to(SMALL * 4)
    .command(),
    route(
        "GET",
        "/api/v1/tickets/{id}",
        Window,
        Shows("request"),
        "One request with its history.",
        TicketDetail::shape,
        tickets::one,
    ),
    route(
        "GET",
        "/api/v1/tickets/{id}/diff",
        Window,
        Shows("advanced.request"),
        "What a request changed.",
        TicketDiff::shape,
        tickets::diff,
    ),
    route(
        "POST",
        "/api/v1/tickets/{id}/cancel",
        Window,
        On("request.cancel"),
        "Cancels a request.",
        TicketOnly::shape,
        tickets::cancel,
    )
    .command(),
    route(
        "POST",
        "/api/v1/tickets/{id}/restart",
        Window,
        On("request.restart"),
        "Tries a stuck request again, with a change if given.",
        TicketSummary::shape,
        tickets::restart,
    )
    .takes(RestartBody::shape)
    .command(),
    route(
        "POST",
        "/api/v1/tickets/{id}/undo",
        Window,
        On("request.undo"),
        "Files a request that takes a published change back.",
        TicketOnly::shape,
        tickets::undo,
    )
    .command(),
    route(
        "GET",
        "/api/v1/needs-you",
        Window,
        Shows("needs_you"),
        "What waits for the person, oldest first.",
        <Page<NeedsYouItem>>::shape,
        needs::list,
    )
    .query(&["after", "limit", "project"]),
    route(
        "POST",
        "/api/v1/questions/{id}/answer",
        Window,
        On("home.need.answer"),
        "Answers a question, or skips a to-do.",
        Answered::shape,
        needs::answer,
    )
    .takes(AnswerBody::shape)
    .command(),
    route(
        "POST",
        "/api/v1/approvals/{step}/decide",
        Window,
        On("home.need.approve"),
        "Approves, or asks for changes.",
        Decided::shape,
        needs::decide,
    )
    .takes(DecideBody::shape)
    .command(),
    route(
        "GET",
        "/api/v1/runs",
        Window,
        Shows("advanced.runs"),
        "The runs, newest first.",
        <Page<RunSummary>>::shape,
        work::runs,
    )
    .query(PAGED),
    route(
        "GET",
        "/api/v1/runs/{id}",
        Window,
        Shows("advanced.runs"),
        "One run with its steps.",
        RunDetail::shape,
        work::run,
    ),
    route(
        "GET",
        "/api/v1/runs/{id}/artifacts",
        Window,
        Shows("advanced.runs"),
        "The files a run produced.",
        RunArtifacts::shape,
        work::artifacts,
    ),
    route(
        "POST",
        "/api/v1/projects/{id}/pipelines/{pipeline}/start",
        Window,
        Automation("Steps start by themselves or from a schedule."),
        "Starts a project's own steps.",
        RunSummary::shape,
        work::start,
    )
    .takes(StartPipelineBody::shape)
    .command(),
    route(
        "GET",
        "/api/v1/attempts/{id}",
        Window,
        Shows("advanced.request"),
        "One attempt.",
        AttemptDetail::shape,
        work::attempt,
    ),
    route(
        "GET",
        "/api/v1/attempts/{id}/log",
        Window,
        Shows("advanced.request"),
        "An attempt's log from a place in it.",
        LogChunk::shape,
        work::log,
    )
    .query(&["from"]),
    route(
        "GET",
        "/api/v1/blobs/{hash}",
        Window,
        Shows("advanced.runs"),
        "A file that a step produced.",
        <Value as Shape>::shape,
        work::blob,
    )
    .gives("application/octet-stream"),
    route(
        "GET",
        "/api/v1/activity",
        Window,
        Shows("home"),
        "What happened, newest first, in plain sentences.",
        <Page<ActivityLine>>::shape,
        work::activity,
    )
    .query(&["after", "limit", "project", "ticket"]),
    route(
        "POST",
        "/api/v1/pause",
        Window,
        On("app.pause"),
        "Stops new work from starting.",
        Status::shape,
        ops::pause,
    )
    .command(),
    route(
        "POST",
        "/api/v1/resume",
        Window,
        On("app.resume"),
        "Lets work start again.",
        Status::shape,
        ops::resume,
    )
    .command(),
    route(
        "GET",
        "/api/v1/services",
        Window,
        Shows("advanced.services"),
        "The services.",
        <Page<ServiceInfo>>::shape,
        ops::services,
    )
    .query(PAGED),
    route(
        "POST",
        "/api/v1/services/{id}/enable",
        Window,
        On("advanced.service.enable"),
        "Switches a service on.",
        ServiceInfo::shape,
        ops::service_on,
    )
    .command(),
    route(
        "POST",
        "/api/v1/services/{id}/disable",
        Window,
        On("advanced.service.disable"),
        "Switches a service off.",
        ServiceInfo::shape,
        ops::service_off,
    )
    .command(),
    route(
        "GET",
        "/api/v1/schedules",
        Window,
        Shows("advanced.schedules"),
        "The schedules.",
        <Page<ScheduleInfo>>::shape,
        ops::schedules,
    )
    .query(PAGED),
    route(
        "POST",
        "/api/v1/schedules/{id}/enable",
        Window,
        On("advanced.schedule.enable"),
        "Switches a schedule on.",
        ScheduleInfo::shape,
        ops::schedule_on,
    )
    .command(),
    route(
        "POST",
        "/api/v1/schedules/{id}/disable",
        Window,
        On("advanced.schedule.disable"),
        "Switches a schedule off.",
        ScheduleInfo::shape,
        ops::schedule_off,
    )
    .command(),
    route(
        "POST",
        "/api/v1/schedules/{id}/run",
        Window,
        On("advanced.schedule.run"),
        "Runs a schedule now.",
        RunSummary::shape,
        ops::schedule_run,
    )
    .command(),
    route(
        "GET",
        "/api/v1/metrics",
        Window,
        Shows("advanced.budget"),
        "How the work is going, in numbers.",
        Metrics::shape,
        insight::metrics,
    ),
    route(
        "GET",
        "/api/v1/incidents",
        Window,
        Shows("advanced.system"),
        "The problems.",
        <Page<Incident>>::shape,
        insight::incidents,
    )
    .query(PAGED),
    route(
        "POST",
        "/api/v1/incidents/{id}/clear",
        Window,
        On("advanced.incident.clear"),
        "Marks a problem as dealt with.",
        Incident::shape,
        insight::clear,
    )
    .command(),
    route(
        "GET",
        "/api/v1/incidents/{id}/replay",
        Window,
        Shows("advanced.system"),
        "What happened before a problem.",
        IncidentReplay::shape,
        insight::replay,
    ),
    route(
        "GET",
        "/api/v1/runners",
        Window,
        Shows("advanced.system"),
        "The workers.",
        <Page<Worker>>::shape,
        ops::runners,
    )
    .query(PAGED),
    route(
        "POST",
        "/api/v1/runners/tokens",
        Window,
        On("settings.workers.add"),
        "Makes a one-time code for another worker.",
        WorkerToken::shape,
        ops::runner_token,
    ),
    route(
        "GET",
        "/api/v1/roles",
        Window,
        Shows("settings.agents"),
        "The six roles.",
        <Page<RoleInfo>>::shape,
        system::roles,
    )
    .query(PAGED),
    route(
        "GET",
        "/api/v1/config/schema",
        Window,
        Shows("settings"),
        "What every setting is: its words, type, default and where it shows.",
        SchemaView::shape,
        config::schema,
    ),
    route(
        "GET",
        "/api/v1/config",
        Window,
        Shows("settings"),
        "The settings in use, their version and which are locked.",
        ConfigValues::shape,
        config::get,
    ),
    route(
        "PATCH",
        "/api/v1/config",
        Window,
        On("settings.save"),
        "Saves what changed, from the version it was read at.",
        ConfigSaved::shape,
        config::patch,
    )
    .takes(ConfigPatchBody::shape)
    .command(),
    route(
        "GET",
        "/api/v1/config/history",
        Window,
        Shows("settings.advanced"),
        "The earlier versions of the settings.",
        <Page<HistoryEntry>>::shape,
        config::history,
    )
    .query(PAGED),
    route(
        "POST",
        "/api/v1/config/history/{version}/restore",
        Window,
        On("settings.history.restore"),
        "Goes back to an earlier version of the settings.",
        ConfigSaved::shape,
        config::restore,
    )
    .command(),
    route(
        "GET",
        "/api/v1/personal",
        Window,
        Shows("settings.look"),
        "Your own choices of look and notices.",
        <Value as Shape>::shape,
        config::personal,
    ),
    route(
        "PATCH",
        "/api/v1/personal",
        Window,
        On("settings.personal.change"),
        "Changes your own choices.",
        <Value as Shape>::shape,
        config::patch_personal,
    )
    .takes(PersonalPatchBody::shape)
    .command(),
    route(
        "GET",
        "/api/v1/secrets",
        Window,
        Shows("settings.keys"),
        "The keys by name; never a value.",
        <Page<SecretInfo>>::shape,
        secrets::list,
    )
    .query(PAGED),
    route(
        "PUT",
        "/api/v1/secrets/{name}",
        Window,
        On("settings.secret.store"),
        "Stores or replaces a key. The body is the value.",
        SecretInfo::shape,
        secrets::put,
    )
    .takes_bytes(SMALL),
    route(
        "POST",
        "/api/v1/secrets/{name}/test",
        Window,
        On("settings.secret.test"),
        "Tries a stored key with its provider.",
        SecretTestResult::shape,
        secrets::test,
    ),
    route(
        "DELETE",
        "/api/v1/secrets/{name}",
        Window,
        On("settings.secret.remove"),
        "Removes a stored key.",
        Removed::shape,
        secrets::remove,
    )
    .command(),
    route(
        "GET",
        "/api/v1/catalogue",
        Window,
        Shows("setup"),
        "The ways to sign in that this version offers.",
        Catalogue::shape,
        setup::catalogue,
    ),
    route(
        "GET",
        "/api/v1/setup",
        Window,
        Shows("setup"),
        "How far setup has come.",
        SetupState::shape,
        setup::get,
    ),
    route(
        "POST",
        "/api/v1/setup/{step}",
        Window,
        On("settings.account.add"),
        "Does or skips one step of setup.",
        SetupState::shape,
        setup::run,
    )
    .takes(SetupStepBody::shape)
    .command(),
    route(
        "GET",
        "/api/v1/backups",
        Window,
        Shows("settings.backups"),
        "The backups.",
        <Page<BackupView>>::shape,
        care::backups,
    )
    .query(PAGED),
    route(
        "POST",
        "/api/v1/backups",
        Window,
        On("settings.backups.make"),
        "Makes a backup now and tries it out.",
        BackupView::shape,
        care::back_up,
    )
    .command(),
    route(
        "POST",
        "/api/v1/backups/{id}/restore",
        Window,
        On("settings.backups.restore"),
        "Puts a backup in place at the next start.",
        BackupRestore::shape,
        care::restore,
    )
    .command(),
    route(
        "GET",
        "/api/v1/doctor",
        Window,
        Shows("advanced.system"),
        "Checks the installation.",
        DoctorReport::shape,
        care::doctor_report,
    ),
    route(
        "GET",
        "/api/v1/heartbeat",
        Window,
        Shows("advanced.system"),
        "When the regular check last ran, and how long each part took.",
        Heartbeat::shape,
        care::heartbeat,
    ),
    route(
        "POST",
        "/api/v1/doctor/{id}/repair",
        Window,
        On("advanced.doctor.repair"),
        "Repairs what a check found, changing nothing you chose.",
        DoctorCheck::shape,
        care::repair,
    )
    .command(),
    route(
        "GET",
        "/api/v1/about",
        Window,
        Shows("settings.about"),
        "Version and licences.",
        About::shape,
        system::about,
    ),
    route(
        "GET",
        "/api/v1/parity",
        Window,
        Automation("The check that every action has a control."),
        "Each action with the app control that does the same.",
        ParityTable::shape,
        system::parity,
    ),
    route(
        "POST",
        "/runner/v1/register",
        Runner,
        SCRIPTS,
        "A worker says what it can do.",
        Registered::shape,
        worker::register,
    )
    .takes(RegisterBody::shape)
    .command(),
    route(
        "POST",
        "/runner/v1/claim",
        Runner,
        SCRIPTS,
        "A worker asks for work, and waits for some.",
        Assignments::shape,
        worker::claim,
    )
    .takes(ClaimBody::shape)
    .command(),
    route(
        "POST",
        "/runner/v1/heartbeat",
        Runner,
        SCRIPTS,
        "A worker says it is alive and learns what to stop.",
        HeartbeatAnswer::shape,
        worker::heartbeat,
    )
    .takes(HeartbeatBody::shape)
    .up_to(SMALL * 4)
    .command(),
    route(
        "POST",
        "/runner/v1/log",
        Runner,
        SCRIPTS,
        "A worker sends part of an attempt's log.",
        LogStored::shape,
        worker::log,
    )
    .takes_bytes(LOG)
    .query(&["attempt", "offset"]),
    route(
        "POST",
        "/runner/v1/report",
        Runner,
        SCRIPTS,
        "A worker says how an attempt ended.",
        ReportAnswer::shape,
        worker::report,
    )
    .takes(ReportBody::shape)
    .up_to(REPORT)
    .command(),
    route(
        "PUT",
        "/runner/v1/blob",
        Runner,
        SCRIPTS,
        "A worker sends a file.",
        Stored::shape,
        worker::blob,
    )
    .takes_bytes(BLOB)
    .query(&["attempt"])
    .registered()
    .only_if(worker::may_send),
    route(
        "GET",
        "/runner/v1/blob/{hash}",
        Runner,
        SCRIPTS,
        "A worker fetches a file an earlier step stored.",
        Stored::shape,
        worker::fetch_blob,
    )
    .gives("application/octet-stream")
    .query(&["attempt"])
    .registered(),
    route(
        "GET",
        "/runner/v1/git/{repository}/info/refs",
        Runner,
        SCRIPTS,
        "A worker asks what the saved code of a project holds.",
        Empty::shape,
        git::advertise,
    )
    .gives("application/x-git-advertisement")
    .query(&["service"])
    .registered()
    .only_if(git::may),
    route(
        "POST",
        "/runner/v1/git/{repository}/git-upload-pack",
        Runner,
        SCRIPTS,
        "A worker fetches the saved code of a project it has work in.",
        Empty::shape,
        git::fetch,
    )
    .takes_bytes(WANTS)
    .gives("application/x-git-upload-pack-result")
    .registered()
    .only_if(git::may),
    route(
        "POST",
        "/runner/v1/git/{repository}/git-receive-pack",
        Runner,
        SCRIPTS,
        "A worker sends the branch of a request it works on.",
        Empty::shape,
        git::push,
    )
    .takes_bytes(adapters::smart_http::PUSH_CAP)
    .gives("application/x-git-receive-pack-result")
    .registered()
    .only_if(git::may),
];
