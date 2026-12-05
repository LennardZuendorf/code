//! The review engine behind `vibe-flow review`: findings, the derived verdict
//! and, in later units, the run store, hosts and stages.
//!
//! The verdict is a pure function of what the run observed. Nothing in this
//! module accepts a verdict from a caller.

pub mod brief;
pub mod finding;
pub mod gate;
pub mod host;
pub mod report;
pub mod run;
pub mod scratch;
pub mod settings;
pub mod skill;
pub mod spawn;
pub mod stage;
pub mod store;
pub mod verify;

/// Exit status: the review is current, complete and clean.
pub const EXIT_CLEAN: u8 = 0;
/// Exit status: a confirmed blocking finding.
pub const EXIT_BLOCKING: u8 = 1;
/// Exit status: a usage error. `cli.rs` answers 1 for clap errors, so review parses its own arguments.
pub const EXIT_USAGE: u8 = 2;
/// Exit status: the run is incomplete, stale, or needs a human check.
pub const EXIT_INCOMPLETE: u8 = 3;
