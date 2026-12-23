//! Everything Sapu does that is not drawing: running the cleanup engine of the current operating
//! system, reading its output, and moving files to the trash.
//!
//! Each operating system has its own upstream engine. The differences between them live in
//! [`Os`] as plain data, not behind `cfg`, so all three can be tested on any machine.

mod engine;
mod files;
mod models;
mod os;
mod report;

pub use engine::{Engine, Error, Event, Fetch, Run, Stopper};
pub use files::move_to_trash;
pub use models::*;
pub use os::{CommandSpec, Os, Request};
pub use report::{CleanReport, Kind, Line, Section};
