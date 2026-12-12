//! The hub drivers inside apps dial, and a [`Driver`] standing for each.
//!
//! - It listens on loopback only, on a port chosen for the run.
//! - A connection is taken only with the run's token (256 random bits,
//!   compared in constant time) and a name not already connected.
//! - A browser's connection must come from a page on this machine.
//! - Messages have a size limit.
//! - The runner keeps time; this crate never times a call out itself.

mod connection;
mod hub;

pub use connection::RemoteDriver;
pub use hub::RemoteHub;
