//! Small fakes: a clock that moves when told, and one adapter that plays forge, host and
//! runtime, counts its calls and can be told to fail, refuse or hang.

use crate::adapters::{
    AdapterError, Adapters, AgentRuntime, Forge, Host, MainSeen, MergeAnswer, RepoFile, SignInState,
};
use crate::clock::Clock;
use crate::config::EngineConfig;
use crate::engine::Engine;
use domain::model::account::Reading;
use domain::model::effect::{Effect, EffectKind, MergeRequest, StatusState};
use domain::state::{Changes, Entity, EntityRef, MetaBody};
use domain::time::{Span, Time};
use domain::types::{
    AccountId, CommitSha, EffectId, ForgeId, ProjectId, ServiceId, TicketId, TreeHash,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use store::{Durability, Options, Store};

pub(crate) struct ManualClock(AtomicI64);

impl ManualClock {
    pub fn new(at: i64) -> Arc<ManualClock> {
        Arc::new(ManualClock(AtomicI64::new(at)))
    }
    pub fn set(&self, millis: i64) {
        self.0.store(millis, Ordering::SeqCst);
    }
    pub fn advance(&self, span: Span) {
        self.0.fetch_add(span.millis(), Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Time {
        Time::from_millis(self.0.load(Ordering::SeqCst))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Works,
    /// `AdapterError::Unavailable`.
    Down,
    /// `AdapterError::Refused`.
    SaysNo,
    /// The forge's calls answer `AdapterError::CredentialRefused`; the rest works.
    ForgeRefusesKey,
    /// Does not return until `release` is called.
    Hangs,
    /// Only the meters (usage and credential probes) hang; everything else works.
    MetersHang,
    /// Only the credential probes hang.
    ProbeHangs,
    /// Only the question where `main` is hangs; everything else works.
    MainHangs,
    /// The forge's actions answer `Unavailable`; the question where `main` is, and the rest,
    /// work.
    ActionsDown,
}

/// Forge, host and runtime in one: it counts what it was asked and answers by its mode.
pub(crate) struct Fake {
    pub calls: Mutex<Vec<String>>,
    mode: Mutex<Mode>,
    freed: (Mutex<u64>, Condvar),
    pub reading: Mutex<Reading>,
    pub credential_ok: Mutex<bool>,
    /// Accounts whose probe says no, whatever `credential_ok` says.
    pub refused_accounts: Mutex<Vec<AccountId>>,
    /// The accounts that sign in with a program.
    pub signed: Mutex<Vec<SignInState>>,
    pub forge_refuses: Mutex<bool>,
    /// Where the forge says `main` is.
    pub main: Mutex<MainSeen>,
    /// What the fake says when it refuses.
    pub refusal: Mutex<String>,
    /// The forge refuses to give a file, and only that.
    pub file_refused: Mutex<bool>,
    /// How often a file was asked for; kept apart from `calls`, which counts actions.
    pub files_asked: Mutex<usize>,
}

impl Fake {
    pub fn new() -> Arc<Fake> {
        Arc::new(Fake {
            calls: Mutex::new(Vec::new()),
            mode: Mutex::new(Mode::Works),
            freed: (Mutex::new(0), Condvar::new()),
            reading: Mutex::new(Reading::Unknown),
            credential_ok: Mutex::new(true),
            refused_accounts: Mutex::new(Vec::new()),
            signed: Mutex::default(),
            forge_refuses: Mutex::new(false),
            refusal: Mutex::new("no".to_string()),
            file_refused: Mutex::new(false),
            files_asked: Mutex::new(0),
            main: Mutex::new(MainSeen {
                commit: CommitSha::parse(&"a".repeat(40)).unwrap(),
                tree: TreeHash::parse(&"b".repeat(40)).unwrap(),
            }),
        })
    }

    pub fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = mode;
        if !matches!(
            mode,
            Mode::Hangs | Mode::MetersHang | Mode::ProbeHangs | Mode::MainHangs
        ) {
            self.release();
        }
    }

    /// Answers new calls again and leaves the hung ones hanging.
    pub fn stop_hanging(&self) {
        *self.mode.lock().unwrap_or_else(PoisonError::into_inner) = Mode::Works;
    }

    /// Lets every hung call return.
    pub fn release(&self) {
        *self.freed.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.freed.1.notify_all();
    }

    pub fn count(&self) -> usize {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    fn answer(&self, what: String) -> Result<(), AdapterError> {
        let what_is_meter = what.starts_with("usage ") || what.starts_with("probe ");
        let what_is_main = what.starts_with("main ");
        let what_is_probe = what.starts_with("probe ");
        let what_is_forge = ["main ", "merge ", "open ", "close ", "status "]
            .iter()
            .any(|kind| what.starts_with(kind));
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(what);
        let mut mode = *self.mode.lock().unwrap_or_else(PoisonError::into_inner);
        if mode == Mode::MainHangs {
            mode = if what_is_main {
                Mode::Hangs
            } else {
                Mode::Works
            };
        }
        if mode == Mode::MetersHang {
            let meter = what_is_meter;
            mode = if meter { Mode::Hangs } else { Mode::Works };
        }
        if mode == Mode::ProbeHangs {
            mode = if what_is_probe {
                Mode::Hangs
            } else {
                Mode::Works
            };
        }
        if mode == Mode::ActionsDown {
            if what_is_forge && !what_is_main {
                return Err(AdapterError::Unavailable("down".to_string()));
            }
            mode = Mode::Works;
        }
        if mode == Mode::ForgeRefusesKey {
            if what_is_forge {
                return Err(AdapterError::CredentialRefused("not this key".to_string()));
            }
            mode = Mode::Works;
        }
        match mode {
            Mode::ForgeRefusesKey | Mode::ActionsDown => Ok(()),
            Mode::Works | Mode::MetersHang | Mode::ProbeHangs | Mode::MainHangs => Ok(()),
            Mode::Down => Err(AdapterError::Unavailable("down".to_string())),
            Mode::SaysNo => Err(AdapterError::Refused(
                self.refusal
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone(),
            )),
            Mode::Hangs => {
                let seen = *self.freed.0.lock().unwrap_or_else(PoisonError::into_inner);
                let guard = self.freed.0.lock().unwrap_or_else(PoisonError::into_inner);
                let _ = self
                    .freed
                    .1
                    .wait_timeout_while(guard, std::time::Duration::from_secs(20), |n| *n == seen)
                    .unwrap_or_else(PoisonError::into_inner);
                Ok(())
            }
        }
    }
}

impl Forge for Fake {
    fn probe(&self) -> Result<bool, AdapterError> {
        self.answer("probe forge".to_string())?;
        let refuses = *self
            .forge_refuses
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(!refuses
            && *self
                .credential_ok
                .lock()
                .unwrap_or_else(PoisonError::into_inner))
    }
    fn read_main(&self, project: &ProjectId) -> Result<MainSeen, AdapterError> {
        self.answer(format!("main {project}"))?;
        Ok(self
            .main
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }
    fn read_file(&self, _: &ProjectId, _: &CommitSha, _: &str) -> Result<RepoFile, AdapterError> {
        *self
            .files_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner) += 1;
        let refused = *self
            .file_refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if refused {
            return Err(AdapterError::Refused("no".to_string()));
        }
        Ok(RepoFile::Missing)
    }
    fn merge(&self, request: &MergeRequest) -> Result<MergeAnswer, AdapterError> {
        self.answer(format!("merge {}", request.ticket()))
            .map(|()| MergeAnswer::Merged)
    }
    fn open_change(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        _branch: &str,
        _head: &CommitSha,
        _title: &str,
    ) -> Result<(), AdapterError> {
        self.answer(format!("open {project} {ticket}"))
    }
    fn keep_commit(&self, _: &ProjectId, _: &CommitSha) -> Result<(), AdapterError> {
        Ok(())
    }
    fn close_change(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        _why: &str,
    ) -> Result<(), AdapterError> {
        self.answer(format!("close {project} {ticket}"))
    }
    fn post_status(
        &self,
        project: &ProjectId,
        _commit: &CommitSha,
        name: &str,
        _state: StatusState,
        _text: &str,
    ) -> Result<(), AdapterError> {
        self.answer(format!("status {project} {name}"))
    }
}

impl Host for Fake {
    fn remove_workspace(
        &self,
        project: &ProjectId,
        ticket: &TicketId,
        _salvage: bool,
    ) -> Result<(), AdapterError> {
        self.answer(format!("remove {project} {ticket}"))
    }
    fn start_service(
        &self,
        service: &ServiceId,
        _project: Option<&ProjectId>,
        _commit: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        self.answer(format!("start {service}"))
    }
    fn stop_service(
        &self,
        service: &ServiceId,
        _commit: Option<&CommitSha>,
    ) -> Result<(), AdapterError> {
        self.answer(format!("stop {service}"))
    }
    fn module_event(
        &self,
        module: &str,
        name: &str,
        _payload: &serde_json::Value,
    ) -> Result<(), AdapterError> {
        self.answer(format!("module {module} {name}"))
    }
    /// Says that seven bytes have arrived; while it "hangs" it waits to be cancelled.
    fn install_program(
        &self,
        name: &str,
        version: &str,
        progress: &mut dyn FnMut(u64),
        cancel: &AtomicBool,
    ) -> Result<(), AdapterError> {
        progress(7);
        let hangs = *self.mode.lock().unwrap_or_else(PoisonError::into_inner) == Mode::Hangs;
        if !hangs {
            return self.answer(format!("install {name} {version}"));
        }
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("install {name} {version}"));
        while !cancel.load(Ordering::SeqCst)
            && *self.mode.lock().unwrap_or_else(PoisonError::into_inner) == Mode::Hangs
        {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        match cancel.load(Ordering::SeqCst) {
            true => Err(AdapterError::Refused("stopped".to_string())),
            false => Ok(()),
        }
    }
}

impl AgentRuntime for Fake {
    fn usage(&self, account: &AccountId) -> Result<Reading, AdapterError> {
        self.answer(format!("usage {account}"))?;
        Ok(self
            .reading
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }
    fn sign_ins(&self) -> Vec<SignInState> {
        self.signed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
    fn probe(&self, account: &AccountId) -> Result<bool, AdapterError> {
        self.answer(format!("probe {account}"))?;
        let refused = self
            .refused_accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(account);
        Ok(!refused
            && *self
                .credential_ok
                .lock()
                .unwrap_or_else(PoisonError::into_inner))
    }
}

pub(crate) fn adapters(fake: &Arc<Fake>) -> Adapters {
    let mut forges: BTreeMap<ForgeId, Arc<dyn Forge>> = BTreeMap::new();
    forges.insert(ForgeId::parse("local").unwrap(), fake.clone());
    Adapters {
        forges,
        host: fake.clone(),
        runtime: fake.clone(),
    }
}

pub(crate) fn temp_root(name: &str) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let mut dir = std::env::temp_dir();
    dir.push(format!(
        "{}-engine-{name}-{}-{n}",
        domain::names::PRODUCT,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn open_store(root: &std::path::Path) -> Store {
    Store::open(
        root,
        Options {
            durability: Durability::Off,
            migrate_at: None,
        },
    )
    .unwrap()
}

/// A folder, a clock, a fake and a way to start and restart an engine on them.
pub(crate) struct Rig {
    pub root: PathBuf,
    pub clock: Arc<ManualClock>,
    pub fake: Arc<Fake>,
}

impl Rig {
    pub fn new(name: &str) -> Rig {
        Rig {
            root: temp_root(name),
            clock: ManualClock::new(1_800_000_000_000),
            fake: Fake::new(),
        }
    }

    pub fn start(&self, config: EngineConfig) -> Engine {
        Engine::start(
            open_store(&self.root),
            self.clock.clone(),
            adapters(&self.fake),
            config,
        )
        .unwrap()
    }

    pub fn manual(&self) -> Engine {
        self.start(EngineConfig::manual())
    }

    /// Writes an effect into the records, as the engine would have queued it. The engine must
    /// not be running.
    pub fn seed_effect(&self, kind: EffectKind) -> EffectId {
        let mut store = open_store(&self.root);
        let mut state = store.load().unwrap();
        let mut body = MetaBody {
            policy: state.policy().clone(),
            meta: state.meta().clone(),
        };
        let id = body.meta.counters.take_effect();
        state.restore(Entity::Meta(Box::new(body)));
        state.restore(Entity::Effect(Box::new(Effect::pending(
            id,
            kind,
            self.clock.now_time(),
        ))));
        let changes = Changes {
            touched: vec![EntityRef::Meta, EntityRef::Effect(id)],
            ..Changes::default()
        };
        store.persist(&changes, &state, None, None).unwrap();
        id
    }
}

impl ManualClock {
    pub fn now_time(&self) -> Time {
        Time::from_millis(self.0.load(Ordering::SeqCst))
    }
}

pub(crate) fn stop_service(name: &str) -> EffectKind {
    EffectKind::ServiceStop {
        service: ServiceId::parse(name).unwrap(),
        commit: None,
    }
}
