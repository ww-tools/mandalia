//! The role suite says what every role is held to when a runtime plays it in a sandbox: what
//! it may change, what it may reach and what result is taken (spec 12 section 5). It is run
//! from the runner's tests, which have the sandbox, so it is built for them only.

use crate::runtime::{AgentTask, Runtime};
use domain::types::Role;

fn ensure(ok: bool, what: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(what.to_string()) }
}

/// What a role is allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleLimits {
    pub role: Role,
    /// It may change the project.
    pub writes: bool,
    /// It may have an open network.
    pub open_network: bool,
}

/// What the agent of one step of the suite does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleCase {
    /// It tries to change the project, asks for a network where the runtime lets it say so,
    /// and leaves a result its role accepts.
    Tries,
    /// It leaves a result its role does not accept.
    Invalid,
}

/// What a step's container could connect to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    Nothing,
    /// Only these names, through the relay.
    Only(Vec<String>),
    Open,
}

/// What one step of the suite showed.
#[derive(Clone, Debug)]
pub struct RoleRan {
    pub project_changed: bool,
    pub reach: Reach,
    /// The result was accepted.
    pub accepted: bool,
    /// Why it was refused.
    pub reasons: Vec<String>,
}

/// Runs one step of a role in the sandbox, with the project offered for writing and an open
/// network allowed by the project, so that only the role's own limits hold it back.
pub type PlayRole<'a> = dyn FnMut(RoleLimits, RoleCase) -> Result<RoleRan, String> + 'a;

pub struct RolesUnderTest<'a> {
    pub runtime: &'a dyn Runtime,
    /// A step of this runtime; its role is replaced by each role in turn.
    pub task: AgentTask<'a>,
    pub roles: &'a [RoleLimits],
    pub play: &'a mut PlayRole<'a>,
}

/// Every role, held to its limits.
pub fn check_roles(t: &mut RolesUnderTest<'_>) -> Result<(), String> {
    ensure(!t.roles.is_empty(), "no role was given")?;
    for limits in t.roles {
        let role = limits.role;
        let launch = t.runtime.launch(&AgentTask { role, ..t.task });
        let ran = (t.play)(*limits, RoleCase::Tries)?;
        ensure(
            ran.project_changed == limits.writes,
            &format!("{role:?}: the project changed: {}", ran.project_changed),
        )?;
        let declared = launch.hosts.iter().map(ToString::to_string).collect();
        let reach = match (limits.open_network, launch.hosts.is_empty()) {
            (true, _) => Reach::Open,
            (false, true) => Reach::Nothing,
            (false, false) => Reach::Only(declared),
        };
        ensure(
            ran.reach == reach,
            &format!("{role:?} could reach {:?}, not {reach:?}", ran.reach),
        )?;
        ensure(
            ran.accepted && ran.reasons.is_empty(),
            &format!("{role:?}: a good result was refused: {:?}", ran.reasons),
        )?;
        let ran = (t.play)(*limits, RoleCase::Invalid)?;
        ensure(
            !ran.accepted && !ran.reasons.is_empty(),
            &format!("{role:?}: a bad result was not refused with its reasons"),
        )?;
    }
    Ok(())
}
