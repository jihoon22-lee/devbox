//! Talks to agent tools over pipes and turns what they write into one common model.
//!
//! This layer knows nothing about tasks, projects or storage.

pub mod ask_wire;
pub mod wire;
#[cfg(test)]
mod wire_tests;

pub mod client;
#[cfg(test)]
mod client_tests;

pub mod host;

pub mod model;

pub mod adapter;
pub mod delegate;

pub mod launcher;
/// Profile words shared by the daemon and adapters.
pub mod profile;
pub mod rights;
pub mod settings_hash;
