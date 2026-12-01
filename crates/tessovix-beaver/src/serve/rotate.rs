//! Rotation of the keys of one provider: a request with the Beaver key moves to the next saved
//! key after a key error or a rate limit. `classify` and `pauses` are pure.
//!
//! No log line holds a key or a body.

mod classify;
mod file;
mod keeper;
mod pauses;
mod run;

pub(crate) use file::{Pause, read as read_pauses};
pub(super) use keeper::Keeper;
pub(super) use run::tries;
