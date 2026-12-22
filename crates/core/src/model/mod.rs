//! The entities of the work engine (spec 04). Every one is `Serialize + Deserialize +
//! Clone + PartialEq`, and the ones with a lifecycle make an invalid step unrepresentable.

pub mod account;
pub mod attempt;
pub mod credential;
pub mod draft;
pub mod effect;
pub mod event;
pub mod gate;
pub mod infra;
pub mod registry;
pub mod run;
pub mod service;
pub mod ticket;
pub mod wait;
