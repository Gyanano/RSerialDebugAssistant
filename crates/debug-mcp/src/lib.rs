//! Headless MCP server crate exposing OmniDebug to AI Agents over JSON-RPC 2.0.

pub mod protocol;
pub mod server;
pub mod session;

pub use server::McpServer;
pub use session::{OmniSessionManager, SafetyStateSummary, TransportKindInfo};
