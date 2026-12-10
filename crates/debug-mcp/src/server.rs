//! MCP JSON-RPC 2.0 server dispatcher and stdio transport loop.

use crate::protocol::{tool_definitions, JsonRpcRequest, JsonRpcResponse};
use crate::session::OmniSessionManager;
use anyhow::Result;
use debug_safety::{GuardedTxRequest, HumanApproval, SafetyRule};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub struct McpServer {
    session: Arc<OmniSessionManager>,
}

impl McpServer {
    pub fn new(session: Arc<OmniSessionManager>) -> Self {
        Self { session }
    }

    pub async fn handle_json_line(&self, line: &str) -> Option<String> {
        let req: JsonRpcRequest = match serde_json::from_str(line) {
            Ok(r) => r,
            Err(e) => {
                let resp = JsonRpcResponse::err(Value::Null, -32700, format!("Parse error: {e}"));
                return serde_json::to_string(&resp).ok();
            }
        };

        // JSON-RPC notifications (no id) require no response
        let id = req.id.clone()?;
        if req.jsonrpc != "2.0" {
            let resp = JsonRpcResponse::err(id, -32600, "Unsupported jsonrpc version");
            return serde_json::to_string(&resp).ok();
        }

        let resp = match req.method.as_str() {
            "initialize" => JsonRpcResponse::ok(
                id,
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "omnidebug-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            ),
            "tools/list" => JsonRpcResponse::ok(id, json!({ "tools": tool_definitions() })),
            "tools/call" => self.handle_tool_call(id, req.params).await,
            other => JsonRpcResponse::err(id, -32601, format!("Method not found: {other}")),
        };

        serde_json::to_string(&resp).ok()
    }

    async fn handle_tool_call(&self, id: Value, params: Value) -> JsonRpcResponse {
        let Some(name) = params.get("name").and_then(|v| v.as_str()) else {
            return JsonRpcResponse::err(id, -32602, "Missing tool name");
        };
        let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

        let outcome: Result<Value, String> = match name {
            "list_transports" => Ok(json!({
                "transports": self.session.list_transports(),
                "open_channels": self.session.list_open_channels()
            })),
            "discover_endpoints" => {
                let kind = args.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                self.session
                    .discover_endpoints(kind)
                    .await
                    .map(|eps| json!({ "endpoints": eps }))
                    .map_err(|e| e.to_string())
            }
            "open_channel" => {
                let kind = args.get("kind").and_then(|v| v.as_str()).unwrap_or("").trim();
                let channel_id = args
                    .get("channel_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if kind.is_empty() || channel_id.is_empty() {
                    return Self::tool_error(id, "kind and channel_id must be non-empty");
                }
                let config = args.get("config").cloned().unwrap_or_else(|| json!({}));
                self.session
                    .open_channel(kind, channel_id.clone(), config)
                    .await
                    .map(|_| json!({ "opened": channel_id }))
                    .map_err(|e| e.to_string())
            }
            "close_channel" => {
                let channel_id = args.get("channel_id").and_then(|v| v.as_str()).unwrap_or("");
                Ok(json!({ "closed": self.session.close_channel(channel_id) }))
            }
            "send_guarded" => {
                let payload = if let Some(arr) = args.get("payload_bytes").and_then(|v| v.as_array())
                {
                    let mut out = Vec::with_capacity(arr.len());
                    for item in arr {
                        let Some(b) = item.as_u64().and_then(|n| u8::try_from(n).ok()) else {
                            return Self::tool_error(id, "payload_bytes elements must be 0..=255");
                        };
                        out.push(b);
                    }
                    out
                } else if let Some(s) = args.get("payload_utf8").and_then(|v| v.as_str()) {
                    s.as_bytes().to_vec()
                } else {
                    return Self::tool_error(id, "Provide payload_bytes or payload_utf8");
                };

                let req = GuardedTxRequest {
                    channel_id: args
                        .get("channel_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    lease_token: args
                        .get("lease_token")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    expected_state_epoch: args
                        .get("expected_state_epoch")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    expected_policy_version: args
                        .get("expected_policy_version")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    payload,
                };
                self.session
                    .send_guarded(&req)
                    .await
                    .map(|bytes_written| json!({ "bytes_written": bytes_written }))
            }
            "get_safety_state" => serde_json::to_value(self.session.get_safety_state())
                .map_err(|e| e.to_string()),
            "propose_l0_change" => {
                let proposal_id = args
                    .get("proposal_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let target_rule_id = args
                    .get("target_rule_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let rationale = args
                    .get("rationale")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let evidence_refs: Vec<String> = args
                    .get("evidence_refs")
                    .and_then(|v| serde_json::from_value(v.clone()).ok())
                    .unwrap_or_default();
                let proposed_rule: Option<SafetyRule> = match args.get("proposed_rule") {
                    Some(Value::Null) | None => None,
                    Some(v) => match serde_json::from_value(v.clone()) {
                        Ok(r) => Some(r),
                        Err(e) => {
                            return Self::tool_error(id, format!("Invalid proposed_rule: {e}"))
                        }
                    },
                };
                self.session
                    .propose_l0_change(
                        proposal_id,
                        target_rule_id,
                        proposed_rule,
                        rationale,
                        evidence_refs,
                    )
                    .map_err(|e| e.to_string())
                    .and_then(|p| serde_json::to_value(p).map_err(|e| e.to_string()))
            }
            "commit_l0_proposal" => match serde_json::from_value::<HumanApproval>(args) {
                Ok(approval) => self
                    .session
                    .commit_l0_proposal(&approval)
                    .map(|new_policy_version| json!({ "policy_version": new_policy_version }))
                    .map_err(|e| e.to_string()),
                Err(e) => Err(format!("Invalid approval payload: {e}")),
            },
            "upsert_l1_guard" => {
                match args
                    .get("rule")
                    .cloned()
                    .ok_or_else(|| "Missing rule".to_string())
                    .and_then(|v| serde_json::from_value::<SafetyRule>(v).map_err(|e| e.to_string()))
                {
                    Ok(rule) => self
                        .session
                        .upsert_l1_guard(rule)
                        .map(|ver| json!({ "policy_version": ver }))
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                }
            }
            "upsert_l2_sandbox_guard" => {
                match args
                    .get("rule")
                    .cloned()
                    .ok_or_else(|| "Missing rule".to_string())
                    .and_then(|v| serde_json::from_value::<SafetyRule>(v).map_err(|e| e.to_string()))
                {
                    Ok(rule) => self
                        .session
                        .upsert_l2_sandbox_guard(rule)
                        .map(|ver| json!({ "policy_version": ver }))
                        .map_err(|e| e.to_string()),
                    Err(e) => Err(e),
                }
            }
            "delete_l2_sandbox_guard" => {
                let experiment_id = args
                    .get("experiment_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let rule_id = args.get("rule_id").and_then(|v| v.as_str()).unwrap_or("");
                Ok(json!({
                    "deleted": self.session.delete_l2_sandbox_guard(experiment_id, rule_id)
                }))
            }
            "freeze_blackbox_snapshot" => {
                let reason = args
                    .get("reason")
                    .and_then(|v| v.as_str())
                    .unwrap_or("mcp_request")
                    .to_string();
                serde_json::to_value(self.session.freeze_blackbox_snapshot(reason))
                    .map_err(|e| e.to_string())
            }
            other => Err(format!("Unknown tool: {other}")),
        };

        match outcome {
            Ok(data) => JsonRpcResponse::ok(
                id,
                json!({
                    "content": [{ "type": "text", "text": serde_json::to_string(&data).unwrap_or_default() }],
                    "structuredContent": data,
                    "isError": false
                }),
            ),
            Err(msg) => Self::tool_error(id, msg),
        }
    }

    fn tool_error(id: Value, msg: impl Into<String>) -> JsonRpcResponse {
        let text = msg.into();
        JsonRpcResponse::ok(
            id,
            json!({
                "content": [{ "type": "text", "text": text }],
                "isError": true
            }),
        )
    }

    /// Runs the JSON-RPC 2.0 server over stdin/stdout (standard MCP stdio transport).
    pub async fn run_stdio(&self) -> Result<()> {
        let stdin = tokio::io::stdin();
        let mut stdout = tokio::io::stdout();
        let mut lines = BufReader::new(stdin).lines();

        while let Some(line) = lines.next_line().await? {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(reply) = self.handle_json_line(trimmed).await {
                stdout.write_all(reply.as_bytes()).await?;
                stdout.write_all(b"\n").await?;
                stdout.flush().await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use debug_core::{mono_now_ns, SignalDescriptor};
    use debug_safety::{EmergencyAction, GuardPredicate, PolicyLayer};
    use debug_transport::TransportRegistry;

    fn test_server() -> McpServer {
        let reg = TransportRegistry::with_builtins();
        let signals = vec![SignalDescriptor {
            name: "motor.temp".into(),
            unit: Some("C".into()),
            description: Some("Motor temperature".into()),
        }];
        let session = Arc::new(OmniSessionManager::new(reg, vec![], signals).unwrap());
        McpServer::new(session)
    }

    #[tokio::test]
    async fn mcp_initialize_list_and_l0_l1_l2_tool_calls_work_end_to_end() {
        let srv = test_server();

        // 1. initialize
        let init_reply: Value = serde_json::from_str(
            &srv.handle_json_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(init_reply["result"]["serverInfo"]["name"], "omnidebug-mcp");

        // 2. tools/list
        let list_reply: Value = serde_json::from_str(
            &srv.handle_json_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#)
                .await
                .unwrap(),
        )
        .unwrap();
        assert!(list_reply["result"]["tools"].as_array().unwrap().len() >= 10);

        // 3. upsert_l1_guard (add 85C -> ok, relax to 95C -> isError=true)
        let l1_rule = SafetyRule {
            id: "l1_temp".into(),
            layer: PolicyLayer::L1MonotonicBaseline,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 85.0,
                debounce_ms: 50,
            },
            on_trigger: EmergencyAction::FreezeLeaseOnly {
                reason: "Overtemp".into(),
            },
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };
        let add_req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "upsert_l1_guard", "arguments": { "rule": l1_rule } }
        });
        let add_resp: Value =
            serde_json::from_str(&srv.handle_json_line(&add_req.to_string()).await.unwrap())
                .unwrap();
        assert_eq!(add_resp["result"]["isError"], false);

        let mut relaxed = l1_rule;
        relaxed.predicate = GuardPredicate::MaxThreshold {
            signal: "motor.temp".into(),
            limit: 95.0,
            debounce_ms: 50,
        };
        let relax_req = json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": { "name": "upsert_l1_guard", "arguments": { "rule": relaxed } }
        });
        let relax_resp: Value =
            serde_json::from_str(&srv.handle_json_line(&relax_req.to_string()).await.unwrap())
                .unwrap();
        assert_eq!(relax_resp["result"]["isError"], true);

        // 4. propose_l0_change + commit_l0_proposal
        let l0_rule = SafetyRule {
            id: "l0_hard_temp".into(),
            layer: PolicyLayer::L0Constitution,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 100.0,
                debounce_ms: 0,
            },
            on_trigger: EmergencyAction::FreezeLeaseOnly {
                reason: "Hard redline".into(),
            },
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };
        let prop_req = json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "tools/call",
            "params": {
                "name": "propose_l0_change",
                "arguments": {
                    "proposal_id": "p-1",
                    "target_rule_id": "l0_hard_temp",
                    "proposed_rule": l0_rule,
                    "rationale": "Establish thermal ceiling",
                    "evidence_refs": ["datasheet://motor-v2"]
                }
            }
        });
        let prop_resp: Value =
            serde_json::from_str(&srv.handle_json_line(&prop_req.to_string()).await.unwrap())
                .unwrap();
        assert_eq!(prop_resp["result"]["isError"], false);
        let digest = prop_resp["result"]["structuredContent"]["content_digest"]
            .as_str()
            .unwrap()
            .to_string();
        let base_ver = prop_resp["result"]["structuredContent"]["base_policy_version"]
            .as_u64()
            .unwrap();

        let commit_req = json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "tools/call",
            "params": {
                "name": "commit_l0_proposal",
                "arguments": {
                    "proposal_id": "p-1",
                    "expected_policy_version": base_ver,
                    "expected_content_digest": digest,
                    "approver": "gyanano",
                    "confirmed_high_risk": false,
                    "signature": "human-sig-001"
                }
            }
        });
        let commit_resp: Value =
            serde_json::from_str(&srv.handle_json_line(&commit_req.to_string()).await.unwrap())
                .unwrap();
        assert_eq!(commit_resp["result"]["isError"], false);

        // 5. L2 sandbox guard upsert + delete + blackbox snapshot
        let l2_rule = SafetyRule {
            id: "exp_temp".into(),
            layer: PolicyLayer::L2ExperimentSandbox,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 70.0,
                debounce_ms: 0,
            },
            on_trigger: EmergencyAction::FreezeLeaseOnly {
                reason: "Exp watch".into(),
            },
            experiment_id: Some("exp-99".into()),
            shadow_until_mono_ns: Some(mono_now_ns() + 60_000_000_000),
            expires_at_mono_ns: Some(mono_now_ns() + 120_000_000_000),
        };
        let l2_req = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "tools/call",
            "params": { "name": "upsert_l2_sandbox_guard", "arguments": { "rule": l2_rule } }
        });
        let l2_resp: Value =
            serde_json::from_str(&srv.handle_json_line(&l2_req.to_string()).await.unwrap())
                .unwrap();
        assert_eq!(l2_resp["result"]["isError"], false);

        let snap_req = json!({
            "jsonrpc": "2.0",
            "id": 8,
            "method": "tools/call",
            "params": { "name": "freeze_blackbox_snapshot", "arguments": { "reason": "audit" } }
        });
        let snap_resp: Value =
            serde_json::from_str(&srv.handle_json_line(&snap_req.to_string()).await.unwrap())
                .unwrap();
        assert_eq!(snap_resp["result"]["structuredContent"]["reason"], "audit");
    }
}
