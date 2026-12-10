//! Standalone headless MCP stdio server binary (`omnidebug-mcp`).

use anyhow::Result;
use debug_mcp::{McpServer, OmniSessionManager};
use debug_transport::TransportRegistry;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<()> {
    let registry = TransportRegistry::with_builtins();
    let session = Arc::new(OmniSessionManager::new(registry, Vec::new(), Vec::new())?);
    let server = McpServer::new(session);
    server.run_stdio().await
}
