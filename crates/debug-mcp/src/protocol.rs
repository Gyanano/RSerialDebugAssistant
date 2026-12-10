//! MCP JSON-RPC 2.0 wire types and declarative tool catalog.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    #[serde(default)]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
}

impl JsonRpcResponse {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
            }),
        }
    }
}

/// Returns the full MCP `tools/list` catalog with JSON Schemas for AI Agent discovery.
pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_transports",
            "description": "List available media-agnostic transport plugins (uart, tcp, udp, etc.) and their configuration JSON schemas.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "discover_endpoints",
            "description": "Discover available hardware or network endpoints for a given transport kind.",
            "inputSchema": {
                "type": "object",
                "properties": { "kind": { "type": "string" } },
                "required": ["kind"]
            }
        },
        {
            "name": "open_channel",
            "description": "Open a logical debug channel using any registered transport kind.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string" },
                    "channel_id": { "type": "string" },
                    "config": { "type": "object" }
                },
                "required": ["kind", "channel_id", "config"]
            }
        },
        {
            "name": "close_channel",
            "description": "Close an open debug channel and stop its RX loop.",
            "inputSchema": {
                "type": "object",
                "properties": { "channel_id": { "type": "string" } },
                "required": ["channel_id"]
            }
        },
        {
            "name": "send_guarded",
            "description": "Transmit bytes on an open channel under WriteLease, state_epoch CAS, and L0/L1/L2 TX firewall checks.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "channel_id": { "type": "string" },
                    "lease_token": { "type": "string" },
                    "expected_state_epoch": { "type": "integer" },
                    "expected_policy_version": { "type": "integer" },
                    "payload_utf8": { "type": "string" },
                    "payload_bytes": { "type": "array", "items": { "type": "integer" } }
                },
                "required": ["channel_id", "lease_token", "expected_state_epoch", "expected_policy_version"]
            }
        },
        {
            "name": "get_safety_state",
            "description": "Inspect current policy_version, state_epoch, active L0/L1/L2 rules, and pending L0 proposals.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "propose_l0_change",
            "description": "Draft an L0 constitution change proposal with rationale and evidence for human review and signing.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "proposal_id": { "type": "string" },
                    "target_rule_id": { "type": "string" },
                    "proposed_rule": { "type": ["object", "null"] },
                    "rationale": { "type": "string" },
                    "evidence_refs": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["proposal_id", "target_rule_id", "rationale"]
            }
        },
        {
            "name": "commit_l0_proposal",
            "description": "Atomically commit a human-signed L0 proposal at a quiescent point, verifying content_digest and policy_version.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "proposal_id": { "type": "string" },
                    "expected_policy_version": { "type": "integer" },
                    "expected_content_digest": { "type": "string" },
                    "approver": { "type": "string" },
                    "confirmed_high_risk": { "type": "boolean" },
                    "signature": { "type": "string" }
                },
                "required": ["proposal_id", "expected_policy_version", "expected_content_digest", "approver", "confirmed_high_risk", "signature"]
            }
        },
        {
            "name": "upsert_l1_guard",
            "description": "Add or monotonically tighten an L1 baseline safety rule (relaxation and deletion are rejected).",
            "inputSchema": {
                "type": "object",
                "properties": { "rule": { "type": "object" } },
                "required": ["rule"]
            }
        },
        {
            "name": "upsert_l2_sandbox_guard",
            "description": "Create or update an experiment-scoped ephemeral L2 sandbox guard with optional shadow dry-run window and mandatory TTL.",
            "inputSchema": {
                "type": "object",
                "properties": { "rule": { "type": "object" } },
                "required": ["rule"]
            }
        },
        {
            "name": "delete_l2_sandbox_guard",
            "description": "Delete an experiment-scoped L2 sandbox guard owned by experiment_id.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "experiment_id": { "type": "string" },
                    "rule_id": { "type": "string" }
                },
                "required": ["experiment_id", "rule_id"]
            }
        },
        {
            "name": "freeze_blackbox_snapshot",
            "description": "Freeze and return the current flight-recorder ring buffer snapshot for post-mortem diagnosis.",
            "inputSchema": {
                "type": "object",
                "properties": { "reason": { "type": "string" } },
                "required": ["reason"]
            }
        }
    ])
}
