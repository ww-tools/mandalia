//! The handlers, one file per group of routes.

pub mod accounts;
pub(crate) mod care;
pub mod config;
pub(crate) mod drafts;
pub mod git;
pub(crate) mod insight;
pub mod needs;
pub(crate) mod ops;
pub mod projects;
pub mod secrets;
pub mod setup;
pub(crate) mod system;
pub mod tickets;
pub mod work;
pub mod worker;

use crate::dispatch::{Answer, Call};
use crate::error::ApiError;
use crate::types::Page;
use serde::Serialize;

// web/CONTRACT.md note 9; the interface asks for up to the most.
const DEFAULT_LIMIT: usize = 100;
const MAX_LIMIT: usize = 500;

/// The page's size from `limit`.
pub fn limit(call: &Call) -> Result<usize, ApiError> {
    match call.query.get("limit") {
        None => Ok(DEFAULT_LIMIT),
        Some(text) => text
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=MAX_LIMIT).contains(n))
            .ok_or_else(|| ApiError::bad_request("The number of items asked for is not allowed.")),
    }
}

/// One page of `items`. Each has a sort key, and the cursor is the key of the last item
/// given, so a list that changed between two pages repeats nothing.
pub fn page<T: Serialize>(call: &Call, mut items: Vec<(String, T)>) -> Result<Answer, ApiError> {
    let limit = limit(call)?;
    items.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(after) = call.query.get("after") {
        items.retain(|(key, _)| key > after);
    }
    let more = items.len() > limit;
    items.truncate(limit);
    let next = items.last().filter(|_| more).map(|(key, _)| key.clone());
    Answer::json(&Page {
        items: items.into_iter().map(|(_, item)| item).collect(),
        next,
    })
}

/// A sort key that puts the larger number first.
pub(crate) fn newest_first(number: u64) -> String {
    format!("{:020}", u64::MAX - number)
}
