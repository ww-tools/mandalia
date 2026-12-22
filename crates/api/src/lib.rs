//! The local HTTP and event-stream interface the app, the command line and the web view use,
//! and the runner protocol on a listener of its own.
//!
//! Everything a caller can reach is one row of [`routes::ROUTES`]: the dispatcher, the OpenAPI
//! document and the parity table are all made from it. The crate decides nothing about the
//! work: it turns a request into a `domain` command, gives it to the `engine`, and shows what
//! the engine holds.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod auth;
mod dispatch;
mod doctor;
mod error;
mod files;
mod handlers;
mod logs;
mod openapi;
pub mod routes;
mod schema;
mod server;
mod settings;
mod shape;
mod start;
mod stream;
mod types;
mod vault;
mod views;

pub use auth::TokenRole;
pub use doctor::{Entry as CheckEntry, Facts, REGISTRY, repair as repair_check, run as run_checks};
pub use error::ApiError;
pub use handlers::system::parity_rows;
pub use openapi::document as openapi_document;
pub use server::{ApiConfig, CodeFrom, CopyCode, LogSink, Running, StartError, start};
pub use start::{Decision, StartPlan, StartProblem, decide, prepare_start};
pub use vault::Vault;
