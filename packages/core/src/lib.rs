//! TaskRx unified domain rules and UniFFI bindings (Android + Desktop).
//!
//! Pure domain rules held to the golden fixtures (`tests/fixtures/*.json`), with UniFFI 0.29
//! exports exposed in `crate::ffi`. No clock, no I/O.

uniffi::setup_scaffolding!();

pub mod adherence;
pub mod asneeded;
pub mod backlog;
pub mod barcode;
pub mod batch;
pub mod catchup;
pub mod domain;
pub mod events;
pub mod ffi;
pub mod notices;
pub mod notifications;
pub mod parser;
pub mod plan;
pub mod refill;
pub mod schedule;
pub mod snooze;
pub mod spacing;
pub mod sweep;
pub mod sync;
pub mod tasks;
pub mod template;
pub mod time;
pub mod timeline;
pub mod undo;
