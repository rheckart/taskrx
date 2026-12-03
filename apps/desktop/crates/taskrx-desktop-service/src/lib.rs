//! The desktop Companion's toolkit-free side: Relay auth, keyring, encrypted local
//! `EventStore` (`taskrx_core::events`), Relay HTTP/SSE sync, and screen projections.

pub mod auth;
pub mod config;
pub mod connection;
pub mod data;
pub mod screens;
pub mod writes;
