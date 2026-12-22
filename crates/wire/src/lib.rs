//! The only crate that knows about the network stack (ADR 0006 section 3).
//!
//! It offers plain blocking functions and types of its own to serve, send and forward HTTP.
//! No tokio, hyper, http or rustls type appears in a public signature.
//!
//! - [`serve`] runs a [`Handler`] on loopback TCP, a unix socket or a Windows named pipe, with
//!   every size and time limit taken from one [`Limits`] value.
//! - [`Client`] sends a request to a [`Target`] (plain HTTP, HTTPS, a unix socket or a Windows
//!   named pipe) and returns the whole answer or a stream of pieces.
//! - [`Client::upgrade`] takes a connection over and speaks both ways on it.
//! - [`Client::fetch_file`] fetches one file of a known size and hash.
//! - A handler may answer with [`Body::Stream`] (server-sent events) or [`Body::Forward`]
//!   (relay to another place, protocol upgrades included).
//! - [`Handler::admit`] sees the head of a request before any of its body is read.
//! - [`stop_on_signal`] notices the system's request to stop the program.
//! - [`relay`] passes `CONNECT` tunnels to a fixed list of names (ADR 0012).
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod client;
mod dial;
mod duplex;
mod error;
mod fetch;
mod io;
mod relay;
mod relay_rules;
mod server;
mod signal;
mod types;

pub use client::{Client, StreamReply};
pub use duplex::{Duplex, DuplexSender, Piece, Upgrade};
pub use error::WireError;
pub use fetch::{FetchError, FileWanted};
pub use relay::{Relay, RelayConfig, RelayCounts, RelayLimits, relay};
pub use relay_rules::Subnet;
pub use server::{Server, serve};
pub use signal::stop_on_signal;
pub use types::{
    Admission, Answering, Body, Bound, ClientLimits, Handler, Headers, Limits, Listen, Method,
    Outgoing, Peer, Reply, Request, Response, Target, Upstream,
};

#[cfg(test)]
mod t_attack;
#[cfg(test)]
mod t_forward;
#[cfg(test)]
mod t_fuzz;
#[cfg(test)]
mod t_relay;
#[cfg(test)]
mod t_server;
#[cfg(test)]
mod t_tls;
#[cfg(test)]
mod testutil;
