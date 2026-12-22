//! The project manifest (spec 06 section 3), parsed and validated into types.
//! Every problem names its key path. Unknown keys are warnings, never errors.

use crate::cron::{Cron, Zone};
use crate::time::Span;
use crate::types::{
    ConfigHash, GateId, GateStage, IdError, PipelineId, PipelineRef, ProjectKey, ScheduleId,
    ServiceId, StepName,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// One thing wrong (or suspicious) in a manifest, with where.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.path.is_empty() {
            f.write_str(&self.message)
        } else {
            write!(f, "{}: {}", self.path, self.message)
        }
    }
}

/// A valid manifest and the warnings it earned.
#[derive(Clone, Debug, PartialEq)]
pub struct Parsed {
    pub manifest: Manifest,
    pub warnings: Vec<Problem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageSource {
    /// A project with no manifest: the runner's default image.
    Unspecified,
    Image(String),
    Dockerfile(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cache {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Env {
    pub source: ImageSource,
    pub caches: Vec<Cache>,
    /// Run with network when the lockfile hash changes.
    pub setup: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GateNetwork {
    None,
    /// Open, and the reason it must be.
    Open {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gate {
    pub id: GateId,
    pub stage: GateStage,
    pub run: String,
    pub timeout: Span,
    /// Where the gate writes a JUnit report, so the kernel can see single tests.
    pub junit: Option<String>,
    pub network: GateNetwork,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageRule {
    pub enabled: bool,
    pub min_percent: u32,
    pub lcov: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifySettings {
    pub new_tests_must_fail_on_base: bool,
    pub coverage: CoverageRule,
    pub quarantine_flaky: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedTask {
    pub id: GateId,
    pub run: String,
    pub params: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HealthKind {
    Http { path: String },
    Tcp,
    Command { run: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthCheck {
    pub kind: HealthKind,
    pub interval: Span,
    pub timeout: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceDef {
    pub id: ServiceId,
    pub run: String,
    pub port: Option<u16>,
    pub health: Option<HealthCheck>,
    pub restart_max_per_hour: u32,
    pub route: Option<String>,
    pub auto_deploy: bool,
    pub runner_labels: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Overlap {
    Skip,
    Queue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatchUp {
    None,
    One,
}

/// A ticket a schedule files each time it fires.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketTemplate {
    pub title: String,
    pub body: String,
    /// Each is a command criterion.
    pub commands: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartSpec {
    Pipeline(PipelineRef),
    Command(String),
    Ticket(TicketTemplate),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleDef {
    pub id: ScheduleId,
    pub cron: Cron,
    pub zone: Zone,
    pub start: StartSpec,
    pub overlap: Overlap,
    pub catch_up: CatchUp,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepKind {
    Agent {
        brief: String,
    },
    Command {
        run: String,
        outputs: Vec<String>,
    },
    Gates {
        stage: GateStage,
    },
    Approval {
        default_approved: bool,
        deadline: Span,
    },
    Publish {
        outputs: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineStep {
    pub id: StepName,
    pub kind: StepKind,
    pub needs: Vec<StepName>,
    /// Artifacts by name; each must be produced by a step this one needs.
    pub inputs: Vec<String>,
    pub runner_labels: Vec<String>,
    pub timeout: Option<Span>,
}

impl PipelineStep {
    pub fn outputs(&self) -> &[String] {
        match &self.kind {
            StepKind::Command { outputs, .. } | StepKind::Publish { outputs } => outputs,
            StepKind::Agent { .. } | StepKind::Gates { .. } | StepKind::Approval { .. } => &[],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineDef {
    pub id: PipelineId,
    pub steps: Vec<PipelineStep>,
}

/// A project's definition of how to build, check and run it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub key: ProjectKey,
    pub default_branch: String,
    pub env: Env,
    pub gates: Vec<Gate>,
    pub verify: VerifySettings,
    pub tasks: Vec<NamedTask>,
    pub services: Vec<ServiceDef>,
    pub schedules: Vec<ScheduleDef>,
    pub pipelines: Vec<PipelineDef>,
    pub brief_notes: Option<String>,
}

pub const SCHEMA: u32 = 1;
/// The largest a manifest file may be, in bytes.
pub const MANIFEST_MAX: u64 = 64 * 1024;
/// How many warnings and problems of one file are kept, and how long each may be.
const NOTES_KEPT: usize = 20;
const NOTE_BYTES: usize = 300;
const DEFAULT_GATE_MINUTES: i64 = 20;
/// The longest a timeout or deadline may be written: 400 days, as long as any wait may last.
const MAX_MINUTES: u64 = 400 * 24 * 60;
const MAX_SECONDS: u64 = 24 * 60 * 60;

impl Manifest {
    /// What a project without a manifest gets: no gates, so nothing verifies its changes.
    pub fn default_for(key: &ProjectKey) -> Manifest {
        Manifest {
            schema: SCHEMA,
            key: key.clone(),
            default_branch: "main".to_string(),
            env: Env {
                source: ImageSource::Unspecified,
                caches: Vec::new(),
                setup: Vec::new(),
            },
            gates: Vec::new(),
            verify: default_verify(),
            tasks: Vec::new(),
            services: Vec::new(),
            schedules: Vec::new(),
            pipelines: Vec::new(),
            brief_notes: None,
        }
    }

    pub fn parse(text: &str) -> Result<Manifest, Vec<Problem>> {
        Manifest::parse_with_warnings(text).map(|parsed| parsed.manifest)
    }

    pub fn parse_with_warnings(text: &str) -> Result<Parsed, Vec<Problem>> {
        let table: toml::Table = text.parse().map_err(|e: toml::de::Error| {
            vec![Problem {
                path: String::new(),
                message: e.message().to_string(),
            }]
        })?;
        let mut ctx = Ctx::default();
        let manifest = read_manifest(&table, &mut ctx);
        match manifest {
            Some(manifest) if ctx.problems.is_empty() => Ok(Parsed {
                manifest,
                warnings: ctx.warnings,
            }),
            Some(_) | None => Err(ctx.problems),
        }
    }

    /// The gates a stage runs. A manifest without `merge` gates merges on its `full` gates.
    pub(crate) fn stage_gates(&self, stage: GateStage) -> Vec<&Gate> {
        let own: Vec<&Gate> = self.gates.iter().filter(|g| g.stage == stage).collect();
        if stage == GateStage::Merge && own.is_empty() {
            return self
                .gates
                .iter()
                .filter(|g| g.stage == GateStage::Full)
                .collect();
        }
        own
    }

    pub fn pipeline(&self, id: &PipelineId) -> Option<&PipelineDef> {
        self.pipelines.iter().find(|p| &p.id == id)
    }

    pub fn gate(&self, id: &GateId) -> Option<&Gate> {
        self.gates.iter().find(|g| &g.id == id)
    }

    /// The gate's hash as results are keyed by (spec 04 section 4).
    pub fn config_hash(&self, id: &GateId) -> Option<ConfigHash> {
        self.gate(id).map(|gate| gate.config_hash(&self.env))
    }
}

/// What reading the manifest file of a project's `main` gave (`Command::ManifestRead`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ManifestFound {
    /// `main` has no such file.
    Missing,
    Read {
        manifest: Box<Manifest>,
        warnings: Vec<String>,
    },
    /// There is something in its place that cannot be used, and why, in plain words.
    Unusable { problems: Vec<String> },
}

impl ManifestFound {
    /// The content of the file, parsed here, once.
    pub fn parse(content: &[u8]) -> ManifestFound {
        let Ok(text) = std::str::from_utf8(content) else {
            return ManifestFound::unusable("The file is not readable text.");
        };
        match Manifest::parse_with_warnings(text) {
            Ok(parsed) => ManifestFound::Read {
                manifest: Box::new(parsed.manifest),
                warnings: notes(&parsed.warnings),
            },
            Err(problems) => ManifestFound::Unusable {
                problems: notes(&problems),
            },
        }
    }

    pub fn unusable(why: &str) -> ManifestFound {
        ManifestFound::Unusable {
            problems: vec![why.to_string()],
        }
    }
}

fn notes(all: &[Problem]) -> Vec<String> {
    all.iter()
        .take(NOTES_KEPT)
        .map(|problem| {
            let mut text = problem.to_string();
            let mut end = text.len().min(NOTE_BYTES);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text
        })
        .collect()
}

fn default_verify() -> VerifySettings {
    VerifySettings {
        new_tests_must_fail_on_base: true,
        coverage: CoverageRule {
            enabled: false,
            min_percent: 80,
            lcov: "coverage/lcov.info".to_string(),
        },
        quarantine_flaky: false,
    }
}

impl Gate {
    /// A hash over what decides the gate's result: what it runs, how, and in which
    /// environment. Moving it between stages does not change it; changing the image does.
    pub fn config_hash(&self, env: &Env) -> ConfigHash {
        #[derive(Serialize)]
        struct Input<'a> {
            run: &'a str,
            timeout: Span,
            junit: &'a Option<String>,
            network: &'a GateNetwork,
            env: &'a Env,
        }
        let input = Input {
            run: &self.run,
            timeout: self.timeout,
            junit: &self.junit,
            network: &self.network,
            env,
        };
        let bytes = serde_json::to_vec(&input).unwrap_or_default();
        ConfigHash::of(&bytes)
    }
}

// ------------------------------------------------------------------ reading

#[derive(Default)]
struct Ctx {
    problems: Vec<Problem>,
    warnings: Vec<Problem>,
}

impl Ctx {
    fn problem(&mut self, path: &str, message: impl Into<String>) {
        self.problems.push(Problem {
            path: path.to_string(),
            message: message.into(),
        });
    }
    fn warn(&mut self, path: &str, message: impl Into<String>) {
        self.warnings.push(Problem {
            path: path.to_string(),
            message: message.into(),
        });
    }
    fn id<T>(&mut self, path: &str, parsed: Result<T, IdError>) -> Option<T> {
        match parsed {
            Ok(value) => Some(value),
            Err(error) => {
                self.problem(path, error.why);
                None
            }
        }
    }
}

/// One table being read; remembers which keys were asked for.
struct Tbl<'a> {
    table: &'a toml::Table,
    path: String,
    seen: Vec<&'static str>,
}

impl<'a> Tbl<'a> {
    fn new(table: &'a toml::Table, path: &str) -> Self {
        Tbl {
            table,
            path: path.to_string(),
            seen: Vec::new(),
        }
    }
    fn at(&self, key: &str) -> String {
        if self.path.is_empty() {
            key.to_string()
        } else {
            format!("{}.{key}", self.path)
        }
    }
    fn value(&mut self, key: &'static str) -> Option<&'a toml::Value> {
        self.seen.push(key);
        self.table.get(key)
    }
    fn string(&mut self, ctx: &mut Ctx, key: &'static str) -> Option<String> {
        let value = self.value(key)?;
        let text = value.as_str().map(str::to_string);
        if text.is_none() {
            ctx.problem(&self.at(key), "must be text");
        }
        text
    }
    fn required(&mut self, ctx: &mut Ctx, key: &'static str) -> Option<String> {
        let text = self.string(ctx, key);
        if text.is_none() && !self.table.contains_key(key) {
            ctx.problem(&self.at(key), "is required");
        }
        text.filter(|t| {
            let ok = !t.trim().is_empty();
            if !ok {
                ctx.problem(&self.at(key), "must not be empty");
            }
            ok
        })
    }
    fn uint(&mut self, ctx: &mut Ctx, key: &'static str) -> Option<u64> {
        let value = self.value(key)?;
        let number = value.as_integer().and_then(|n| u64::try_from(n).ok());
        if number.is_none() {
            ctx.problem(&self.at(key), "must be a whole number, zero or more");
        }
        number
    }
    /// A whole number that is at most `max`: a time that would put a deadline out of any
    /// reach (invariant 4) is refused where it is written.
    fn uint_up_to(&mut self, ctx: &mut Ctx, key: &'static str, max: u64) -> Option<u64> {
        let number = self.uint(ctx, key)?;
        if number > max {
            ctx.problem(&self.at(key), format!("must be at most {max}"));
            return None;
        }
        Some(number)
    }
    fn boolean(&mut self, ctx: &mut Ctx, key: &'static str) -> Option<bool> {
        let value = self.value(key)?;
        let flag = value.as_bool();
        if flag.is_none() {
            ctx.problem(&self.at(key), "must be true or false");
        }
        flag
    }
    fn strings(&mut self, ctx: &mut Ctx, key: &'static str) -> Vec<String> {
        let Some(value) = self.value(key) else {
            return Vec::new();
        };
        let Some(items) = value.as_array() else {
            ctx.problem(&self.at(key), "must be a list of text");
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, item) in items.iter().enumerate() {
            match item.as_str() {
                Some(s) if !s.trim().is_empty() => out.push(s.to_string()),
                Some(_) | None => {
                    ctx.problem(&format!("{}[{i}]", self.at(key)), "must be non-empty text")
                }
            }
        }
        out
    }
    fn table(&mut self, ctx: &mut Ctx, key: &'static str) -> Option<Tbl<'a>> {
        let value = self.value(key)?;
        let table = value.as_table().map(|t| Tbl::new(t, &self.at(key)));
        if table.is_none() {
            ctx.problem(&self.at(key), "must be a table");
        }
        table
    }
    fn tables(&mut self, ctx: &mut Ctx, key: &'static str) -> Vec<Tbl<'a>> {
        let Some(value) = self.value(key) else {
            return Vec::new();
        };
        let Some(items) = value.as_array() else {
            ctx.problem(&self.at(key), "must be a list of tables");
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let path = format!("{}[{i}]", self.at(key));
            match item.as_table() {
                Some(t) => out.push(Tbl::new(t, &path)),
                None => ctx.problem(&path, "must be a table"),
            }
        }
        out
    }
    /// Keys nobody asked for are warnings: the file may come from a newer release.
    fn finish(self, ctx: &mut Ctx) {
        for key in self.table.keys() {
            if !self.seen.contains(&key.as_str()) {
                ctx.warn(&self.at(key), "unknown key, ignored");
            }
        }
    }
}

fn read_manifest(table: &toml::Table, ctx: &mut Ctx) -> Option<Manifest> {
    let mut root = Tbl::new(table, "");
    let schema = root.uint(ctx, "schema").unwrap_or(1);
    if schema != u64::from(SCHEMA) {
        ctx.problem(
            "schema",
            format!("this release reads schema {SCHEMA}, the file says {schema}"),
        );
    }
    let key = root
        .required(ctx, "key")
        .and_then(|k| ctx.id("key", ProjectKey::parse(&k)));
    let default_branch = root
        .string(ctx, "default_branch")
        .unwrap_or_else(|| "main".to_string());
    let env = read_env(root.table(ctx, "env"), ctx);
    let gates = read_gates(&mut root, ctx, &env);
    let verify = read_verify(root.table(ctx, "verify"), ctx);
    let tasks = read_tasks(&mut root, ctx);
    let services = read_services(&mut root, ctx);
    let pipelines = read_pipelines(&mut root, ctx);
    let schedules = read_schedules(&mut root, ctx, &pipelines);
    let brief_notes = root.table(ctx, "brief").and_then(|mut brief| {
        let notes = brief.string(ctx, "notes");
        brief.finish(ctx);
        notes
    });
    root.finish(ctx);
    Some(Manifest {
        schema: SCHEMA,
        key: key?,
        default_branch,
        env,
        gates,
        verify,
        tasks,
        services,
        schedules,
        pipelines,
        brief_notes,
    })
}

fn read_env(table: Option<Tbl<'_>>, ctx: &mut Ctx) -> Env {
    let Some(mut t) = table else {
        return Env {
            source: ImageSource::Unspecified,
            caches: Vec::new(),
            setup: Vec::new(),
        };
    };
    let image = t.string(ctx, "image");
    let dockerfile = t.string(ctx, "dockerfile");
    let source = match (image, dockerfile) {
        (Some(image), None) => ImageSource::Image(image),
        (None, Some(path)) => ImageSource::Dockerfile(path),
        (None, None) => ImageSource::Unspecified,
        (Some(_), Some(_)) => {
            ctx.problem(&t.at("image"), "give an image or a dockerfile, not both");
            ImageSource::Unspecified
        }
    };
    let mut caches = Vec::new();
    for mut cache in t.tables(ctx, "caches") {
        let name = cache.required(ctx, "name");
        let path = cache.required(ctx, "path");
        cache.finish(ctx);
        if let (Some(name), Some(path)) = (name, path) {
            caches.push(Cache { name, path });
        }
    }
    let setup = t.strings(ctx, "setup");
    t.finish(ctx);
    Env {
        source,
        caches,
        setup,
    }
}

fn read_gates(root: &mut Tbl<'_>, ctx: &mut Ctx, _env: &Env) -> Vec<Gate> {
    let mut gates: Vec<Gate> = Vec::new();
    for mut t in root.tables(ctx, "gate") {
        let id = t
            .required(ctx, "id")
            .and_then(|id| ctx.id(&t.at("id"), GateId::parse(&id)));
        let stage = match t.required(ctx, "stage").as_deref() {
            Some("fast") => Some(GateStage::Fast),
            Some("full") => Some(GateStage::Full),
            Some("merge") => Some(GateStage::Merge),
            Some(_) => {
                ctx.problem(&t.at("stage"), "must be fast, full or merge");
                None
            }
            None => None,
        };
        let run = t.required(ctx, "run");
        let minutes = t
            .uint_up_to(ctx, "timeout_minutes", MAX_MINUTES)
            .unwrap_or(DEFAULT_GATE_MINUTES as u64);
        if minutes == 0 {
            ctx.problem(&t.at("timeout_minutes"), "must be at least 1");
        }
        let junit = t.string(ctx, "junit");
        let network = read_gate_network(&mut t, ctx);
        t.finish(ctx);
        let (Some(id), Some(stage), Some(run)) = (id, stage, run) else {
            continue;
        };
        if gates.iter().any(|g| g.id == id) {
            ctx.problem(&format!("gate.{id}"), "two gates with this id");
            continue;
        }
        let timeout = Span::from_minutes(i64::try_from(minutes.max(1)).unwrap_or(i64::MAX));
        gates.push(Gate {
            id,
            stage,
            run,
            timeout,
            junit,
            network,
        });
    }
    gates
}

fn read_gate_network(t: &mut Tbl<'_>, ctx: &mut Ctx) -> GateNetwork {
    let network = t.string(ctx, "network");
    let reason = t.string(ctx, "reason");
    match network.as_deref() {
        None | Some("none") => GateNetwork::None,
        Some("open") => match reason.filter(|r| !r.trim().is_empty()) {
            Some(reason) => GateNetwork::Open { reason },
            None => {
                ctx.problem(&t.at("reason"), "a gate with open network must say why");
                GateNetwork::None
            }
        },
        Some(_) => {
            ctx.problem(&t.at("network"), "must be none or open");
            GateNetwork::None
        }
    }
}

fn read_verify(table: Option<Tbl<'_>>, ctx: &mut Ctx) -> VerifySettings {
    let mut out = default_verify();
    let Some(mut t) = table else { return out };
    if let Some(b) = t.boolean(ctx, "new_tests_must_fail_on_base") {
        out.new_tests_must_fail_on_base = b;
    }
    if let Some(b) = t.boolean(ctx, "quarantine_flaky") {
        out.quarantine_flaky = b;
    }
    if let Some(mut c) = t.table(ctx, "changed_line_coverage") {
        out.coverage.enabled = c.boolean(ctx, "enabled").unwrap_or(false);
        if let Some(min) = c.uint(ctx, "min_percent") {
            if min > 100 {
                ctx.problem(&c.at("min_percent"), "must be 0 to 100");
            }
            out.coverage.min_percent = u32::try_from(min.min(100)).unwrap_or(100);
        }
        if let Some(lcov) = c.string(ctx, "lcov") {
            out.coverage.lcov = lcov;
        }
        c.finish(ctx);
    }
    t.finish(ctx);
    out
}

fn read_tasks(root: &mut Tbl<'_>, ctx: &mut Ctx) -> Vec<NamedTask> {
    let mut tasks: Vec<NamedTask> = Vec::new();
    for mut t in root.tables(ctx, "task") {
        let id = t
            .required(ctx, "id")
            .and_then(|id| ctx.id(&t.at("id"), GateId::parse(&id)));
        let run = t.required(ctx, "run");
        let mut params = BTreeMap::new();
        if let Some(p) = t.table(ctx, "params") {
            for (name, kind) in p.table {
                match kind.as_str() {
                    Some(kind) => {
                        params.insert(name.clone(), kind.to_string());
                    }
                    None => ctx.problem(&format!("{}.{name}", p.path), "must be text"),
                }
            }
            // Every key was read above.
        }
        t.finish(ctx);
        if let (Some(id), Some(run)) = (id, run) {
            if tasks.iter().any(|x| x.id == id) {
                ctx.problem(&format!("task.{id}"), "two tasks with this id");
            } else {
                tasks.push(NamedTask { id, run, params });
            }
        }
    }
    tasks
}

fn read_health(t: &mut Tbl<'_>, ctx: &mut Ctx) -> Option<HealthCheck> {
    let mut h = t.table(ctx, "health")?;
    let http = h.string(ctx, "http");
    let command = h.string(ctx, "command");
    let tcp = h.boolean(ctx, "tcp").unwrap_or(false);
    let interval_s = h.uint_up_to(ctx, "interval_s", MAX_SECONDS).unwrap_or(10);
    let timeout_s = h.uint_up_to(ctx, "timeout_s", MAX_SECONDS).unwrap_or(5);
    let kind = match (http, command, tcp) {
        (Some(path), None, false) => Some(HealthKind::Http { path }),
        (None, Some(run), false) => Some(HealthKind::Command { run }),
        (None, None, true) => Some(HealthKind::Tcp),
        _ => {
            ctx.problem(&h.path, "give exactly one of http, tcp or command");
            None
        }
    };
    if interval_s == 0 || timeout_s == 0 {
        ctx.problem(&h.path, "interval_s and timeout_s must be at least 1");
    }
    h.finish(ctx);
    let secs = |n: u64| Span::from_secs(i64::try_from(n.max(1)).unwrap_or(i64::MAX));
    kind.map(|kind| HealthCheck {
        kind,
        interval: secs(interval_s),
        timeout: secs(timeout_s),
    })
}

fn read_services(root: &mut Tbl<'_>, ctx: &mut Ctx) -> Vec<ServiceDef> {
    let mut services: Vec<ServiceDef> = Vec::new();
    for mut t in root.tables(ctx, "service") {
        let id = t
            .required(ctx, "id")
            .and_then(|id| ctx.id(&t.at("id"), ServiceId::parse(&id)));
        let run = t.required(ctx, "run");
        let port = t.uint(ctx, "port").and_then(|p| match u16::try_from(p) {
            Ok(port) if port > 0 => Some(port),
            Ok(_) | Err(_) => {
                ctx.problem(&t.at("port"), "must be 1 to 65535");
                None
            }
        });
        let health = read_health(&mut t, ctx);
        let restart_max_per_hour = match t.table(ctx, "restart") {
            Some(mut r) => {
                let max = r.uint(ctx, "max_per_hour").unwrap_or(3);
                r.finish(ctx);
                u32::try_from(max).unwrap_or(u32::MAX)
            }
            None => 3,
        };
        let route = t.string(ctx, "route");
        if route.as_deref().is_some_and(|r| !r.starts_with('/')) {
            ctx.problem(&t.at("route"), "must start with /");
        }
        let auto_deploy = t.boolean(ctx, "auto_deploy").unwrap_or(false);
        let runner_labels = t.strings(ctx, "runner_labels");
        t.finish(ctx);
        if let (Some(id), Some(run)) = (id, run) {
            if services.iter().any(|s| s.id == id) {
                ctx.problem(&format!("service.{id}"), "two services with this id");
            } else {
                services.push(ServiceDef {
                    id,
                    run,
                    port,
                    health,
                    restart_max_per_hour,
                    route,
                    auto_deploy,
                    runner_labels,
                });
            }
        }
    }
    services
}

fn read_step(t: &mut Tbl<'_>, ctx: &mut Ctx) -> Option<PipelineStep> {
    let id = t
        .required(ctx, "id")
        .and_then(|id| ctx.id(&t.at("id"), StepName::parse(&id)));
    let executor = t.required(ctx, "executor");
    let needs: Vec<StepName> = t
        .strings(ctx, "needs")
        .iter()
        .filter_map(|n| ctx.id(&t.at("needs"), StepName::parse(n)))
        .collect();
    let inputs = t.strings(ctx, "inputs");
    let outputs = t.strings(ctx, "outputs");
    let runner_labels = t.strings(ctx, "runner_labels");
    let timeout = t
        .uint_up_to(ctx, "timeout_minutes", MAX_MINUTES)
        .map(|m| Span::from_minutes(i64::try_from(m).unwrap_or(i64::MAX)));
    let run = t.string(ctx, "run");
    let brief = t.string(ctx, "brief");
    let stage = t.string(ctx, "stage");
    let default_approved = t.boolean(ctx, "default_approved").unwrap_or(false);
    let deadline_hours = t
        .uint_up_to(ctx, "deadline_hours", MAX_MINUTES / 60)
        .unwrap_or(24);
    let need = |value: Option<String>, ctx: &mut Ctx, key: &str| {
        if value.is_none() {
            ctx.problem(
                &t.at(key),
                format!("a {} step needs it", executor.clone().unwrap_or_default()),
            );
        }
        value
    };
    let kind = match executor.as_deref()? {
        "agent" => need(brief, ctx, "brief").map(|brief| StepKind::Agent { brief }),
        "command" => need(run, ctx, "run").map(|run| StepKind::Command {
            run,
            outputs: outputs.clone(),
        }),
        "gates" => match need(stage, ctx, "stage").as_deref() {
            Some("fast") => Some(StepKind::Gates {
                stage: GateStage::Fast,
            }),
            Some("full") => Some(StepKind::Gates {
                stage: GateStage::Full,
            }),
            Some("merge") => Some(StepKind::Gates {
                stage: GateStage::Merge,
            }),
            Some(_) => {
                ctx.problem(&t.at("stage"), "must be fast, full or merge");
                None
            }
            None => None,
        },
        "approval" => Some(StepKind::Approval {
            default_approved,
            deadline: Span::from_hours(i64::try_from(deadline_hours.max(1)).unwrap_or(i64::MAX)),
        }),
        "publish" => Some(StepKind::Publish {
            outputs: outputs.clone(),
        }),
        "review" | "merge" => {
            ctx.problem(
                &t.at("executor"),
                "review and merge belong to the built-in change pipeline",
            );
            None
        }
        _ => {
            ctx.problem(
                &t.at("executor"),
                "must be agent, command, gates, approval or publish",
            );
            None
        }
    };
    Some(PipelineStep {
        id: id?,
        kind: kind?,
        needs,
        inputs,
        runner_labels,
        timeout,
    })
}

fn read_pipelines(root: &mut Tbl<'_>, ctx: &mut Ctx) -> Vec<PipelineDef> {
    let mut pipelines: Vec<PipelineDef> = Vec::new();
    for mut t in root.tables(ctx, "pipeline") {
        let id = t.required(ctx, "id").and_then(|id| {
            if PipelineRef::is_reserved(&id) {
                ctx.problem(&t.at("id"), "change, task and probe are built in");
                return None;
            }
            ctx.id(&t.at("id"), PipelineId::parse(&id))
        });
        let mut steps = Vec::new();
        for mut s in t.tables(ctx, "step") {
            if let Some(step) = read_step(&mut s, ctx) {
                steps.push(step);
            }
            s.finish(ctx);
        }
        let path = t.path.clone();
        t.finish(ctx);
        if let Some(id) = id {
            check_pipeline(&path, &steps, ctx);
            if pipelines.iter().any(|p| p.id == id) {
                ctx.problem(&path, "two pipelines with this id");
            } else {
                pipelines.push(PipelineDef { id, steps });
            }
        }
    }
    pipelines
}

/// Unique step names, needs that exist, no cycle, inputs produced upstream.
fn check_pipeline(path: &str, steps: &[PipelineStep], ctx: &mut Ctx) {
    if steps.is_empty() {
        ctx.problem(path, "a pipeline needs at least one step");
    }
    let names: BTreeSet<&StepName> = steps.iter().map(|s| &s.id).collect();
    if names.len() != steps.len() {
        ctx.problem(path, "two steps with the same id");
    }
    for step in steps {
        for need in &step.needs {
            if !names.contains(need) {
                ctx.problem(
                    &format!("{path}.step.{}", step.id),
                    format!("needs {need}, which is not a step of this pipeline"),
                );
            }
        }
    }
    let upstream = |from: &StepName| -> Option<BTreeSet<StepName>> {
        let mut seen = BTreeSet::new();
        let mut stack: Vec<&StepName> =
            steps.iter().find(|s| &s.id == from)?.needs.iter().collect();
        while let Some(next) = stack.pop() {
            if next == from {
                return None;
            }
            if seen.insert(next.clone())
                && let Some(step) = steps.iter().find(|s| &s.id == next)
            {
                stack.extend(step.needs.iter());
            }
        }
        Some(seen)
    };
    for step in steps {
        let Some(before) = upstream(&step.id) else {
            ctx.problem(
                &format!("{path}.step.{}", step.id),
                "waits on itself through a cycle",
            );
            continue;
        };
        for input in &step.inputs {
            let produced = steps
                .iter()
                .any(|s| before.contains(&s.id) && s.outputs().contains(input));
            if !produced {
                ctx.problem(
                    &format!("{path}.step.{}.inputs", step.id),
                    format!("{input} is not an output of any step this one needs"),
                );
            }
        }
    }
}

fn read_start(t: &mut Tbl<'_>, ctx: &mut Ctx, pipelines: &[PipelineDef]) -> Option<StartSpec> {
    let mut s = t.table(ctx, "start")?;
    let pipeline = s.string(ctx, "pipeline");
    let command = s.string(ctx, "command");
    let ticket = s.table(ctx, "ticket");
    let start = match (pipeline, command, ticket) {
        (Some(name), None, None) => match PipelineRef::parse(&name) {
            Ok(PipelineRef::Custom(id)) if !pipelines.iter().any(|p| p.id == id) => {
                ctx.problem(
                    &s.at("pipeline"),
                    format!("no pipeline {id} in this manifest"),
                );
                None
            }
            Ok(pipeline) => Some(StartSpec::Pipeline(pipeline)),
            Err(error) => {
                ctx.problem(&s.at("pipeline"), error.why);
                None
            }
        },
        (None, Some(run), None) => Some(StartSpec::Command(run)),
        (None, None, Some(mut tt)) => {
            let title = tt.required(ctx, "title");
            let body = tt.string(ctx, "body").unwrap_or_default();
            let commands = tt.strings(ctx, "commands");
            if commands.is_empty() {
                ctx.problem(
                    &tt.at("commands"),
                    "a ticket template needs a command criterion",
                );
            }
            tt.finish(ctx);
            title.map(|title| {
                StartSpec::Ticket(TicketTemplate {
                    title,
                    body,
                    commands,
                })
            })
        }
        _ => {
            ctx.problem(&s.path, "give exactly one of pipeline, command or ticket");
            None
        }
    };
    s.finish(ctx);
    start
}

fn read_schedules(
    root: &mut Tbl<'_>,
    ctx: &mut Ctx,
    pipelines: &[PipelineDef],
) -> Vec<ScheduleDef> {
    let mut out: Vec<ScheduleDef> = Vec::new();
    for mut t in root.tables(ctx, "schedule") {
        let id = t
            .required(ctx, "id")
            .and_then(|id| ctx.id(&t.at("id"), ScheduleId::parse(&id)));
        let cron = t.required(ctx, "cron").and_then(|c| match Cron::parse(&c) {
            Ok(cron) => Some(cron),
            Err(error) => {
                ctx.problem(&t.at("cron"), error.0);
                None
            }
        });
        let zone = match t.string(ctx, "timezone") {
            None => Zone::Utc,
            Some(z) => Zone::parse(&z).unwrap_or_else(|error| {
                ctx.problem(&t.at("timezone"), error.0);
                Zone::Utc
            }),
        };
        let start = read_start(&mut t, ctx, pipelines);
        let overlap = match t.string(ctx, "overlap").as_deref() {
            None | Some("skip") => Overlap::Skip,
            Some("queue") => Overlap::Queue,
            Some(_) => {
                ctx.problem(&t.at("overlap"), "must be skip or queue");
                Overlap::Skip
            }
        };
        let catch_up = match t.string(ctx, "catch_up").as_deref() {
            None | Some("none") => CatchUp::None,
            Some("one") => CatchUp::One,
            Some(_) => {
                ctx.problem(&t.at("catch_up"), "must be none or one");
                CatchUp::None
            }
        };
        let enabled = t.boolean(ctx, "enabled").unwrap_or(true);
        t.finish(ctx);
        if let (Some(id), Some(cron), Some(start)) = (id, cron, start) {
            if out.iter().any(|s| s.id == id) {
                ctx.problem(&format!("schedule.{id}"), "two schedules with this id");
            } else {
                out.push(ScheduleDef {
                    id,
                    cron,
                    zone,
                    start,
                    overlap,
                    catch_up,
                    enabled,
                });
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The example of spec 06 section 3, with the product's folder name written as `ci`.
    pub(crate) const EXAMPLE: &str = r#"
schema = 1
key = "APP"
default_branch = "main"

[env]
image = "node:26-bookworm"
caches = [{ name = "pnpm-store", path = "/root/.local/share/pnpm" }]
setup = ["corepack enable", "pnpm install --frozen-lockfile"]

[[gate]]
id = "types"
stage = "fast"
run = "pnpm tsc --noEmit"

[[gate]]
id = "lint"
stage = "fast"
run = "pnpm biome check ."

[[gate]]
id = "rules"
stage = "fast"
run = "ast-grep scan"

[[gate]]
id = "tests"
stage = "full"
run = "pnpm vitest run"
timeout_minutes = 15
junit = "reports/junit.xml"

[[gate]]
id = "merge-check"
stage = "merge"
run = "pnpm vitest run"

[verify]
new_tests_must_fail_on_base = true
changed_line_coverage = { enabled = false, min_percent = 80, lcov = "coverage/lcov.info" }
quarantine_flaky = false

[[task]]
id = "screenshot"
run = "pnpm exec playwright screenshot {url} {out}"
params = { url = "string", out = "path" }

[[service]]
id = "app"
run = "pnpm start"
port = 3000
health = { http = "/healthz", interval_s = 10 }
restart = { max_per_hour = 3 }
route = "/apps/app/"
auto_deploy = false
runner_labels = ["docker"]

[[schedule]]
id = "nightly-scan"
cron = "0 3 * * *"
start = { pipeline = "scan" }
overlap = "skip"
catch_up = "one"

[[pipeline]]
id = "scan"

  [[pipeline.step]]
  id = "run"
  executor = "command"
  run = "pnpm knip --reporter json > /out/unused.json"
  outputs = ["unused.json"]

  [[pipeline.step]]
  id = "file"
  executor = "agent"
  needs = ["run"]
  inputs = ["unused.json"]
  brief = "File one ticket per finding in unused.json that has no open ticket."

[brief]
notes = "ci/notes.md"
"#;

    fn paths(problems: &[Problem]) -> Vec<String> {
        problems.iter().map(|p| p.path.clone()).collect()
    }

    #[test]
    fn the_spec_example_parses() {
        let parsed = Manifest::parse_with_warnings(EXAMPLE).unwrap();
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        let m = parsed.manifest;
        assert_eq!(m.key.as_str(), "APP");
        assert_eq!(m.gates.len(), 5);
        assert_eq!(m.stage_gates(GateStage::Fast).len(), 3);
        assert_eq!(
            m.gate(&GateId::parse("tests").unwrap()).unwrap().timeout,
            Span::from_minutes(15)
        );
        assert_eq!(m.env.caches.len(), 1);
        assert_eq!(
            m.services[0].health.as_ref().unwrap().kind,
            HealthKind::Http {
                path: "/healthz".into()
            }
        );
        assert_eq!(m.schedules[0].catch_up, CatchUp::One);
        assert_eq!(m.pipelines[0].steps.len(), 2);
        assert_eq!(m.brief_notes.as_deref(), Some("ci/notes.md"));
        assert_eq!(
            m.tasks[0].params.get("out").map(String::as_str),
            Some("path")
        );
    }

    #[test]
    fn the_manifest_round_trips_through_json_and_toml_text() {
        let m = Manifest::parse(EXAMPLE).unwrap();
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Manifest>(&json).unwrap(), m);
        assert_eq!(Manifest::default_for(&m.key).schema, SCHEMA);
    }

    #[test]
    fn a_default_manifest_has_no_gates() {
        let m = Manifest::default_for(&ProjectKey::parse("APP").unwrap());
        assert!(m.gates.is_empty());
        assert_eq!(m.env.source, ImageSource::Unspecified);
        assert!(m.stage_gates(GateStage::Merge).is_empty());
    }

    #[test]
    fn merge_stage_falls_back_to_full_gates() {
        let text = "key = \"AB\"\n[[gate]]\nid = \"t\"\nstage = \"full\"\nrun = \"x\"\n";
        let m = Manifest::parse(text).unwrap();
        assert_eq!(m.stage_gates(GateStage::Merge).len(), 1);
    }

    #[test]
    fn problems_name_their_key_paths() {
        let text = r#"
key = "app"
[[gate]]
id = "a"
stage = "later"
run = "x"
[[gate]]
id = "b"
stage = "fast"
[[schedule]]
id = "s"
cron = "61 * * * *"
start = { pipeline = "nope" }
[[service]]
id = "web"
run = "x"
port = 70000
"#;
        let problems = Manifest::parse(text).unwrap_err();
        let at = paths(&problems);
        for want in [
            "key",
            "gate[0].stage",
            "gate[1].run",
            "schedule[0].cron",
            "service[0].port",
        ] {
            assert!(at.contains(&want.to_string()), "{want} in {at:?}");
        }
    }

    #[test]
    fn unknown_keys_warn_and_do_not_fail() {
        let text = "key = \"AB\"\nfuture = 1\n[env]\nimage = \"x:1\"\nnew_thing = true\n";
        let parsed = Manifest::parse_with_warnings(text).unwrap();
        let at = paths(&parsed.warnings);
        let mut at = at;
        at.sort();
        assert_eq!(at, vec!["env.new_thing".to_string(), "future".to_string()]);
    }

    #[test]
    fn open_network_needs_a_reason_and_duplicates_are_refused() {
        let text = "key = \"AB\"\n[[gate]]\nid = \"a\"\nstage = \"fast\"\nrun = \"x\"\nnetwork = \"open\"\n[[gate]]\nid = \"a\"\nstage = \"fast\"\nrun = \"y\"\n";
        let at = paths(&Manifest::parse(text).unwrap_err());
        assert!(at.contains(&"gate[0].reason".to_string()));
        assert!(at.contains(&"gate.a".to_string()));
    }

    #[test]
    fn pipeline_inputs_must_come_from_upstream_and_cycles_are_refused() {
        let base = "key = \"AB\"\n[[pipeline]]\nid = \"p\"\n";
        let orphan = format!(
            "{base}[[pipeline.step]]\nid = \"a\"\nexecutor = \"command\"\nrun = \"x\"\n[[pipeline.step]]\nid = \"b\"\nexecutor = \"agent\"\nbrief = \"y\"\ninputs = [\"f.json\"]\n"
        );
        assert!(
            paths(&Manifest::parse(&orphan).unwrap_err())
                .contains(&"pipeline[0].step.b.inputs".to_string())
        );
        let cycle = format!(
            "{base}[[pipeline.step]]\nid = \"a\"\nexecutor = \"command\"\nrun = \"x\"\nneeds = [\"b\"]\n[[pipeline.step]]\nid = \"b\"\nexecutor = \"command\"\nrun = \"x\"\nneeds = [\"a\"]\n"
        );
        assert!(!Manifest::parse(&cycle).unwrap_err().is_empty());
        let reserved = "key = \"AB\"\n[[pipeline]]\nid = \"change\"\n";
        assert!(!Manifest::parse(reserved).unwrap_err().is_empty());
        let review = format!("{base}[[pipeline.step]]\nid = \"a\"\nexecutor = \"review\"\n");
        assert!(!Manifest::parse(&review).unwrap_err().is_empty());
    }

    #[test]
    fn bad_toml_is_one_problem() {
        let problems = Manifest::parse("key = ").unwrap_err();
        assert_eq!(problems.len(), 1);
        assert!(Manifest::parse("schema = 2\nkey = \"AB\"").is_err());
    }

    #[test]
    fn config_hash_follows_what_decides_the_result() {
        let m = Manifest::parse(EXAMPLE).unwrap();
        let id = GateId::parse("tests").unwrap();
        let base = m.config_hash(&id).unwrap();
        let mut moved = m.clone();
        moved.gates.iter_mut().find(|g| g.id == id).unwrap().stage = GateStage::Fast;
        assert_eq!(moved.config_hash(&id).unwrap(), base);
        let mut changed_run = m.clone();
        changed_run
            .gates
            .iter_mut()
            .find(|g| g.id == id)
            .unwrap()
            .run = "other".into();
        assert_ne!(changed_run.config_hash(&id).unwrap(), base);
        let mut changed_image = m.clone();
        changed_image.env.source = ImageSource::Image("node:27".into());
        assert_ne!(changed_image.config_hash(&id).unwrap(), base);
        assert_eq!(m.config_hash(&GateId::parse("missing").unwrap()), None);
    }
}
