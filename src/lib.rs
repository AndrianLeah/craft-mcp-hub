//! craft-mcp-hub: one shared, windowless MCP server per ArtCraft app.
//!
//! Each app that is turned on gets a server on its own local port (`crafthub serve <app>`): the app's
//! command-line engine runs once inside it, and every AI client session connects to that one engine
//! through `crafthub connect <app>`, which is what the client launches as a stdio MCP server.

#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod access;
pub mod agent_link;
pub mod catalog;
pub mod clients;
pub mod config;
pub mod connection;
pub mod control;
pub mod discover;
pub mod doctor;
pub mod download;
pub mod earlier;
pub mod fetch;
pub mod files;
pub mod greeting;
pub mod guide;
pub mod hub;
pub mod linuxapp;
pub mod lock;
pub mod logger;
pub mod macapp;
pub mod orphans;
pub mod paths;
pub mod proc;
pub mod profiles;
pub mod protocol;
pub mod route;
pub mod rpc;
pub mod server;
pub mod shim;
pub mod status;
pub mod sync;
#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod testing;
pub mod timefmt;
pub mod token;
pub mod uninstall;
pub mod update_check;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The hub's name, as people see it.
pub const APP_NAME: &str = "Craft MCP Hub";
