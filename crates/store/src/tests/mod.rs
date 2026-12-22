//! The store's tests. They run on a temporary folder, with no network and no clock.

mod backups;
mod blob_tests;
mod closing;
mod crash;
mod history_tests;
mod outbox_tests;

mod review;
mod roundtrip;
mod scale;
mod schema;
mod world;
