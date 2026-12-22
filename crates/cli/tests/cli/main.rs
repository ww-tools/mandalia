//! The command line against a real kernel: the built program, run as a child process on a
//! data folder of its own.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod attack;
mod commands;
mod relay;
mod replay;
mod serve;
mod support;
