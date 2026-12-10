//! Thin Tauri IPC adapter bridging the desktop shell to the headless OmniDebug v2 kernel
//! (`debug-mcp::OmniSessionManager`, multi-transport registry, L0/L1/L2 safety governance,
//! and Blackbox flight-recorder snapshots).

use debug_mcp::{OmniSessionManager, SafetyStateSummary, TransportKindInfo};
use debug_pipeline::BlackboxSnapshot;
use debug_safety::{HumanApproval, L0ChangeProposal, SafetyRule};
use debug_transport::{EndpointDescriptor, TransportRegistry};
use serde_json::Value;
use std::sync::Arc;
use tauri::State;

use crate::AppState;

pub fn build_default_omni_session() -> Arc<OmniSessionManager> {
    let registry = TransportRegistry::with_builtins();
    Arc::new(
        OmniSessionManager::new(registry, Vec::new(), Vec::new())
            .expect("empty initial L0 rules and symbol table cannot fail"),
    )
}

#[tauri::command]
pub async fn omni_list_transports(
    state: State<'_, AppState>,
) -> Result<Vec<TransportKindInfo>, String> {
    Ok(state.omni.list_transports())
}

#[tauri::command]
pub async fn omni_discover_endpoints(
    state: State<'_, AppState>,
    kind: String,
) -> Result<Vec<EndpointDescriptor>, String> {
    state
        .omni
        .discover_endpoints(&kind)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn omni_open_channel(
    state: State<'_, AppState>,
    kind: String,
    channel_id: String,
    config: Value,
) -> Result<(), String> {
    state
        .omni
        .open_channel(&kind, channel_id, config)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn omni_close_channel(
    state: State<'_, AppState>,
    channel_id: String,
) -> Result<bool, String> {
    Ok(state.omni.close_channel(&channel_id))
}

#[tauri::command]
pub async fn omni_list_open_channels(
    state: State<'_, AppState>,
) -> Result<Vec<String>, String> {
    Ok(state.omni.list_open_channels())
}

#[tauri::command]
pub async fn omni_get_safety_state(
    state: State<'_, AppState>,
) -> Result<SafetyStateSummary, String> {
    Ok(state.omni.get_safety_state())
}

#[tauri::command]
pub async fn omni_propose_l0_change(
    state: State<'_, AppState>,
    proposal_id: String,
    target_rule_id: String,
    proposed_rule: Option<SafetyRule>,
    rationale: String,
    evidence_refs: Vec<String>,
) -> Result<L0ChangeProposal, String> {
    state
        .omni
        .propose_l0_change(
            proposal_id,
            target_rule_id,
            proposed_rule,
            rationale,
            evidence_refs,
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn omni_commit_l0_proposal(
    state: State<'_, AppState>,
    approval: HumanApproval,
) -> Result<u64, String> {
    state
        .omni
        .commit_l0_proposal(&approval)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn omni_human_preempt_channel(
    state: State<'_, AppState>,
    channel_id: String,
) -> Result<u64, String> {
    Ok(state.omni.human_preempt_channel(&channel_id))
}

#[tauri::command]
pub async fn omni_freeze_blackbox_snapshot(
    state: State<'_, AppState>,
    reason: String,
) -> Result<BlackboxSnapshot, String> {
    Ok(state.omni.freeze_blackbox_snapshot(reason))
}
