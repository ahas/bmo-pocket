//! The tool host's own parts, each read through its public names: one module for each module of the crate, and the
//! stand-in tool those that call one share.

mod account;
mod console;
mod error;
mod external;
mod fixture;
mod handler;
mod held_sessions;
mod placed;
mod platform_mode;
mod records;
mod residency;
mod running;
mod schedule;
mod server;
mod toolbook;
