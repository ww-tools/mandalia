use api::{ApiConfig, Running, TokenRole};
use domain::command::{Command, Reply};
use domain::model::account::Reading;
use domain::model::effect::{MergeRequest, StatusState};
use domain::names;
use domain::time::{Span, Time};
use domain::types::{AccountId, CommitSha, ForgeId, ProjectId, ServiceId, TicketId, TreeHash};
use engine::{
    AdapterError, Adapters, AgentRuntime, Clock, Engine, EngineConfig, Forge, Host, MainSeen,
    MergeAnswer, RepoFile,
};
use providers::Catalogue;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use store::{Durability, Options, Store};
use wire::{Bound, Client, ClientLimits, Headers, Listen, Method, Outgoing, Target};

pub const SHELL: &str = "shell-canary-secret-0001";
const START: i64 = 1_800_000_000_000;

pub struct FakeClock(AtomicI64);

impl Clock for FakeClock {
    fn now(&self) -> Time {
        Time::from_millis(self.0.load(Ordering::SeqCst))
    }
}

struct Fake;

fn sha(c: char) -> String {
    c.to_string().repeat(40)
}

impl Forge for Fake {
    fn probe(&self) -> Result<bool, AdapterError> {
        Ok(true)
    }
    fn read_main(&self, _: &ProjectId) -> Result<MainSeen, AdapterError> {
        Ok(MainSeen {
            commit: CommitSha::parse(&sha('a')).unwrap(),
            tree: TreeHash::parse(&sha('b')).unwrap(),
        })
    }
    fn read_file(&self, _: &ProjectId, _: &CommitSha, _: &str) -> Result<RepoFile, AdapterError> {
        Ok(RepoFile::Missing)
    }
    fn merge(&self, _: &MergeRequest) -> Result<MergeAnswer, AdapterError> {
        Ok(MergeAnswer::Merged)
    }
    fn open_change(
        &self,
        _: &ProjectId,
        _: &TicketId,
        _: &str,
        _: &CommitSha,
        _: &str,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
    fn keep_commit(&self, _: &ProjectId, _: &CommitSha) -> Result<(), AdapterError> {
        Ok(())
    }
    fn close_change(&self, _: &ProjectId, _: &TicketId, _: &str) -> Result<(), AdapterError> {
        Ok(())
    }
    fn post_status(
        &self,
        _: &ProjectId,
        _: &CommitSha,
        _: &str,
        _: StatusState,
        _: &str,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
}

impl Host for Fake {
    fn remove_workspace(&self, _: &ProjectId, _: &TicketId, _: bool) -> Result<(), AdapterError> {
        Ok(())
    }
    fn start_service(
        &self,
        _: &ServiceId,
        _: Option<&ProjectId>,
        _: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        Ok(())
    }
    fn stop_service(&self, _: &ServiceId, _: Option<&CommitSha>) -> Result<(), AdapterError> {
        Ok(())
    }
    fn module_event(&self, _: &str, _: &str, _: &Value) -> Result<(), AdapterError> {
        Ok(())
    }
}

impl AgentRuntime for Fake {
    fn usage(&self, _: &AccountId) -> Result<Reading, AdapterError> {
        Ok(Reading::Unknown)
    }
    fn probe(&self, _: &AccountId) -> Result<bool, AdapterError> {
        Ok(true)
    }
}

/// Who a request says it is.
#[derive(Clone, Debug)]
pub enum As {
    Nobody,
    Admin,
    Bearer(String),
    /// The window: its cookie, with the headers its page sends.
    Window(String),
}

#[derive(Debug)]
pub struct Got {
    pub status: u16,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Got {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&self.body)))
    }
    pub fn code(&self) -> String {
        self.json()["code"].as_str().unwrap_or("").to_string()
    }
    /// The body, after checking that the request succeeded.
    pub fn ok(&self) -> Value {
        assert_eq!(self.status, 200, "{}", String::from_utf8_lossy(&self.body));
        self.json()
    }
}

pub struct Kit {
    pub dir: PathBuf,
    pub engine: Arc<Engine>,
    pub clock: Arc<FakeClock>,
    pub api: Option<Running>,
    pub admin: String,
    pub log: Arc<Mutex<Vec<String>>>,
    pub client: Client,
}

pub const MANIFEST: &str = r#"
schema = 1
key = "APP"
default_branch = "main"

[env]
image = "node:26-bookworm"

[[gate]]
id = "types"
stage = "fast"
run = "true"

[[service]]
id = "app"
run = "true"
port = 3000
health = { http = "/healthz", interval_s = 10 }
restart = { max_per_hour = 3 }
route = "/apps/app/"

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
  run = "true"
"#;

/// The part of a start of the program that reads the data root.
pub fn restart_start(kit: &Kit) -> api::StartPlan {
    api::prepare_start(&kit.dir.join("data"), &[], kit.clock.now()).unwrap()
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Two options that store a key of the scripted account and of a connection; `url` is where
/// a test of them asks, and empty means it cannot be tried.
pub fn catalogue(url: &str) -> Catalogue {
    let probe = if url.is_empty() {
        "kind = \"program\"\nargv = [\"stand-in\"]".to_string()
    } else {
        format!(
            "kind = \"http\"\nurl = \"{url}\"\nauth_header = \"x-test-key\"\nidentity_pointer = \"/login\""
        )
    };
    let file = |adapter: &str, kind: &str, part: &str| {
        format!(
            "adapter = \"{adapter}\"\nkind = \"{kind}\"\nchecked = \"test\"\n[[option]]\nid = \"{adapter}.{part}\"\nprovider = \"test\"\nmode = \"api_key\"\nlabel = \"Test\"\nsummary = \"Test\"\nexpiry = \"none\"\n[option.login]\nkind = \"secret\"\nfields = [{{ name = \"{part}\", label = \"Key\" }}]\n[option.revoke_hint]\npage = \"https://example.com/keys\"\nmenu_path = \"The test page\"\n[option.probe]\nsays = \"Asks the stand-in.\"\n{probe}\n"
        )
    };
    let runtime = file("scripted", "runtime", "api_key");
    let forge = file("local", "forge", "token");
    Catalogue::from_files(&[("runtime", &runtime), ("forge", &forge)]).unwrap()
}

fn config(dir: &std::path::Path, clock: Arc<FakeClock>, log: Arc<Mutex<Vec<String>>>) -> ApiConfig {
    let loopback = || Listen::Tcp("127.0.0.1:0".parse().unwrap());
    let mut flags = BTreeMap::new();
    flags.insert("native".to_string(), json!(true));
    ApiConfig {
        listen: loopback(),
        runner_listen: loopback(),
        root: dir.join("data"),
        web_dir: dir.join("web"),
        env: Vec::new(),
        catalogue: catalogue(""),
        engine_digest: "sha256:canary-digest".to_string(),
        session_secret: Some(SHELL.to_string()),
        folder_roots: vec![dir.join("folders")],
        forge: ForgeId::parse("local").unwrap(),
        copy_code: Arc::new(|_, _| Ok(())),
        sign_ins: None,
        flags,
        clock,
        log: Arc::new(move |line| log.lock().unwrap().push(line.to_string())),
        stream_stall: Duration::from_secs(5),
    }
}

impl Kit {
    pub fn new() -> Kit {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("api-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for sub in [
            "data",
            "web/assets",
            "folders/demo",
            "folders/plain",
            "outside",
        ] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        std::fs::write(
            dir.join("data/config.toml"),
            "[instance]\nname = \"test\"\n",
        )
        .unwrap();
        std::fs::write(dir.join("web/index.html"), "<!DOCTYPE html>the page").unwrap();
        std::fs::write(dir.join("web/assets/app.js"), "export {}").unwrap();
        std::fs::write(dir.join("outside/secret.txt"), "outside-canary").unwrap();
        let manifest_dir = dir.join("folders/demo").join(names::MANIFEST_DIR);
        std::fs::create_dir_all(&manifest_dir).unwrap();
        std::fs::write(manifest_dir.join(names::PROJECT_MANIFEST), MANIFEST).unwrap();

        let clock = Arc::new(FakeClock(AtomicI64::new(START)));
        let options = Options {
            durability: Durability::Off,
            ..Options::default()
        };
        let store = Store::open(&dir.join("data"), options).unwrap();
        let fake = Arc::new(Fake);
        let mut forges: BTreeMap<ForgeId, Arc<dyn Forge>> = BTreeMap::new();
        forges.insert(ForgeId::parse("local").unwrap(), fake.clone());
        let adapters = Adapters {
            forges,
            host: fake.clone(),
            runtime: fake,
        };
        let engine = Arc::new(
            Engine::start(store, clock.clone(), adapters, EngineConfig::manual()).unwrap(),
        );
        let log = Arc::new(Mutex::new(Vec::new()));
        let running = api::start(engine.clone(), config(&dir, clock.clone(), log.clone())).unwrap();
        let admin = running.issue_token(TokenRole::Admin, None).unwrap();
        let client = Client::new(ClientLimits {
            total: Duration::from_secs(40),
            ..ClientLimits::default()
        })
        .unwrap();
        Kit {
            dir,
            engine,
            clock,
            api: Some(running),
            admin,
            log,
            client,
        }
    }

    /// Stops the interface and starts it again on the same engine and folder.
    pub fn restart_api(&mut self) {
        self.api.take().unwrap().stop();
        let config = config(&self.dir, self.clock.clone(), self.log.clone());
        self.api = Some(api::start(self.engine.clone(), config).unwrap());
    }

    /// Starts the interface again with these variables of the environment.
    pub fn restart_api_with(&mut self, env: Vec<(String, String)>) {
        self.api.take().unwrap().stop();
        let mut config = config(&self.dir, self.clock.clone(), self.log.clone());
        config.env = env;
        self.api = Some(api::start(self.engine.clone(), config).unwrap());
    }

    /// Starts the interface again with these folders to add projects from.
    pub fn restart_api_under(&mut self, roots: Vec<PathBuf>) {
        self.api.take().unwrap().stop();
        let mut config = config(&self.dir, self.clock.clone(), self.log.clone());
        config.folder_roots = roots;
        self.api = Some(api::start(self.engine.clone(), config).unwrap());
    }

    pub fn restart_api_using(&mut self, catalogue: Catalogue) {
        self.api.take().unwrap().stop();
        let mut config = config(&self.dir, self.clock.clone(), self.log.clone());
        config.catalogue = catalogue;
        self.api = Some(api::start(self.engine.clone(), config).unwrap());
    }

    pub fn restart_api_signing_in(&mut self, catalogue: Catalogue, desk: Arc<dyn api::SignInDesk>) {
        self.api.take().unwrap().stop();
        let mut config = config(&self.dir, self.clock.clone(), self.log.clone());
        config.catalogue = catalogue;
        config.sign_ins = Some(desk);
        self.api = Some(api::start(self.engine.clone(), config).unwrap());
    }

    pub fn api(&self) -> &Running {
        self.api.as_ref().unwrap()
    }

    fn target(bound: Bound) -> Target {
        match bound {
            Bound::Tcp(a) => Target::http("127.0.0.1", a.port()),
            #[allow(unreachable_patterns)]
            _ => panic!("the tests listen on loopback"),
        }
    }

    pub fn port(&self) -> u16 {
        match self.api().address() {
            Bound::Tcp(a) => a.port(),
            #[allow(unreachable_patterns)]
            _ => panic!("the tests listen on loopback"),
        }
    }

    pub fn request(
        &self,
        method: &str,
        path: &str,
        who: &As,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Got {
        let workers = path.starts_with("/runner/");
        self.request_on(workers, method, path, who, headers, body)
    }

    fn outgoing(
        &self,
        method: &str,
        path: &str,
        who: &As,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Outgoing {
        let method = match method {
            "GET" => Method::Get,
            "POST" => Method::Post,
            "PUT" => Method::Put,
            "PATCH" => Method::Patch,
            "DELETE" => Method::Delete,
            other => panic!("no such method {other}"),
        };
        let mut all = Headers::new();
        match who {
            As::Nobody => {}
            As::Admin => all.add("authorization", format!("Bearer {}", self.admin)),
            As::Bearer(token) => all.add("authorization", format!("Bearer {token}")),
            As::Window(session) => {
                all.add("cookie", format!("session={session}"));
                all.add("x-window", "1");
                all.add("origin", format!("http://127.0.0.1:{}", self.port()));
            }
        }
        for (name, value) in headers {
            all.set(name, (*value).to_string());
        }
        Outgoing {
            method,
            path: path.to_string(),
            headers: all,
            body: body.to_vec(),
        }
    }

    pub fn request_on(
        &self,
        workers: bool,
        method: &str,
        path: &str,
        who: &As,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Got {
        let bound = if workers {
            self.api().runner_address()
        } else {
            self.api().address()
        };
        let request = self.outgoing(method, path, who, headers, body);
        let reply = self.client.send(&Kit::target(bound), request).unwrap();
        Got {
            status: reply.status,
            headers: reply.headers,
            body: reply.body,
        }
    }

    pub fn open(&self, path: &str, who: &As, headers: &[(&str, &str)]) -> wire::StreamReply {
        let request = self.outgoing("GET", path, who, headers, b"");
        self.client
            .open(&Kit::target(self.api().address()), request)
            .unwrap()
    }

    pub fn get(&self, path: &str) -> Got {
        self.request("GET", path, &As::Admin, &[], b"")
    }

    pub fn post(&self, path: &str, body: &Value) -> Got {
        self.request("POST", path, &As::Admin, &[], body.to_string().as_bytes())
    }

    pub fn advance(&self, span: Span) {
        self.clock.0.fetch_add(span.millis(), Ordering::SeqCst);
    }

    pub fn submit(&self, command: Command) -> Reply {
        self.engine.submit(command).unwrap()
    }

    /// A tick, with the effects it asked for carried out.
    pub fn tick(&self) {
        self.advance(Span::from_secs(30));
        self.engine.tick();
        for _ in 0..8 {
            self.engine.run_outbox_once();
        }
    }

    pub fn folder(&self, name: &str) -> String {
        self.dir
            .join("folders")
            .join(name)
            .canonicalize()
            .unwrap()
            .display()
            .to_string()
    }

    /// The project of `folders/demo`, with its main branch seen.
    pub fn project(&self) -> String {
        let made = self
            .post(
                "/api/v1/projects",
                &json!({ "source": { "kind": "folder", "path": self.folder("demo") } }),
            )
            .ok();
        let id = made["id"].as_str().unwrap().to_string();
        self.submit(Command::MainMoved {
            project: ProjectId::parse(&id).unwrap(),
            sha: CommitSha::parse(&sha('a')).unwrap(),
            tree: TreeHash::parse(&sha('b')).unwrap(),
        });
        id
    }

    pub fn ticket(&self, project: &str, title: &str) -> Value {
        self.post(
            "/api/v1/tickets",
            &json!({
                "project": project, "title": title, "body": format!("Please {title}."), "effort": "standard",
                "criteria": [{ "kind": "command", "run": format!("test -f {}", title.replace(' ', "-")), "says": title }]
            }),
        )
        .ok()
    }

    /// The window's session cookie, through the grant and the single-use address.
    pub fn sign_in(&self) -> String {
        let grant = self.post("/api/v1/session/grant", &json!({})).ok();
        let got = self.request("GET", grant["url"].as_str().unwrap(), &As::Nobody, &[], b"");
        assert_eq!(got.status, 303);
        let cookie = got.headers.get("set-cookie").unwrap().to_string();
        assert!(
            cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"),
            "{cookie}"
        );
        cookie
            .split(';')
            .next()
            .unwrap()
            .strip_prefix("session=")
            .unwrap()
            .to_string()
    }
}

impl Drop for Kit {
    fn drop(&mut self) {
        if let Some(api) = self.api.take() {
            api.stop();
        }
        self.engine.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
