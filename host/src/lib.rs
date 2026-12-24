//! The tool host: one process serving every session's MCP tools, each session known by its bearer
//! token (docs/mcp-host.md).

pub mod account;
pub mod async_calls;
pub mod builtin;
pub mod caller;
pub mod catalogue;
pub mod chain;
pub mod command;
pub mod console;
pub mod drain;
pub mod error;
pub mod events;
pub mod extension;
pub mod external;
pub mod files;
pub mod handler;
pub mod held_sessions;
pub mod install;
pub mod launcher;
mod outbound;
pub mod owed;
pub mod placed;
pub mod places;
pub mod platform_mode;
pub mod records;
pub mod registry;
pub mod relay;
pub mod removal;
pub mod running;
pub mod schedule;
pub mod screens;
pub mod server;
pub mod standing;
pub mod toolbook;
