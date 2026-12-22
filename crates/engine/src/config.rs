//! How the engine runs: how many executor threads, how long a call may take, how often the
//! tick runs. Every field is read by code and set by a test.

use domain::time::Span;
use std::time::Duration;

/// The jobs that keep the records small and safe (spec 04 section 13, R12).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Housekeeping {
    /// How often old rows are pruned (`Command::Prune`).
    pub prune_every: Span,
    /// How often a backup is made; a backup that fails is an incident.
    pub backup_every: Span,
    /// How many backups are kept.
    pub backups_kept: usize,
    /// How long the answers to old request keys are kept.
    pub keys_kept: Span,
}

impl Default for Housekeeping {
    fn default() -> Self {
        Housekeeping {
            prune_every: Span::from_hours(1),
            backup_every: Span::from_hours(24),
            backups_kept: 7,
            keys_kept: Span::from_days(7),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineConfig {
    /// Threads that execute effects. 0 means none: the caller drives `run_outbox_once`.
    pub executors: usize,
    /// How long one call to an adapter may take before it is given up and tried again later.
    pub call_timeout: Duration,
    /// How long an idle executor sleeps before it looks for work again.
    pub idle_wait: Duration,
    /// Calls that may be running at once, hung ones included; at the limit no new effect
    /// is started until one of them returns.
    pub max_in_flight: usize,
    /// How often the tick runs on its own thread; `None` means the caller calls `tick`.
    pub tick_every: Option<Duration>,
    /// How often usage and credentials are read, on a thread of their own.
    pub meter_every: Option<Duration>,
    /// How often the tick asks the forge of each project where `main` is. `Span::ZERO` asks at
    /// every tick; `None` never asks (the caller tells the state itself).
    pub main_every: Option<Span>,
    pub housekeeping: Option<Housekeeping>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            executors: 2,
            call_timeout: Duration::from_secs(30),
            idle_wait: Duration::from_millis(250),
            max_in_flight: 16,
            tick_every: Some(Duration::from_secs(5)),
            meter_every: Some(Duration::from_secs(60)),
            main_every: Some(Span::from_secs(30)),
            housekeeping: Some(Housekeeping::default()),
        }
    }
}

impl EngineConfig {
    /// No threads and no housekeeping: the caller drives everything, as a simulation does.
    pub fn manual() -> EngineConfig {
        EngineConfig {
            executors: 0,
            call_timeout: Duration::from_secs(5),
            idle_wait: Duration::from_millis(10),
            max_in_flight: 16,
            tick_every: None,
            meter_every: None,
            main_every: None,
            housekeeping: None,
        }
    }
}
