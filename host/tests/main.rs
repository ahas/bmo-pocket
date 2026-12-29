//! The crate's one test harness (bmo-chat's docs/conventions.md, 「Rust builds」): each file of tests a
//! module of it, sharing the process.

mod builtins;
mod catalogue;
mod commands;
mod external;
mod host;
mod index;
mod personal;
mod plugin;
mod public;
mod registry;
mod removal;
mod repository;
mod screens;
mod support;
mod units;
