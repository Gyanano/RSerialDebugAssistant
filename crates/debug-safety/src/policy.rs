use debug_core::ChannelId;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyLayer {
    /// Immutable at runtime; updated only via human-approved L0 proposal commit.
    L0Constitution,
    /// Project baseline; MCP may add or monotonically tighten only (never relax or delete).
    L1MonotonicBaseline,
    /// Experiment-scoped ephemeral guard; MCP may freely add/update/delete its own rules, auto-GC on TTL.
    L2ExperimentSandbox,
}

/// Typed guard predicate AST so monotonic tightening can be mathematically verified.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GuardPredicate {
    MaxThreshold {
        signal: String,
        limit: f64,
        debounce_ms: u64,
    },
    MinThreshold {
        signal: String,
        limit: f64,
        debounce_ms: u64,
    },
    HeartbeatTimeout {
        channel_id: ChannelId,
        timeout_ms: u64,
    },
    TxRateLimit {
        channel_id: ChannelId,
        max_cmds_per_sec: u32,
    },
    ForbiddenTxPrefix {
        channel_id: ChannelId,
        hex_prefix: Vec<u8>,
    },
}

impl GuardPredicate {
    /// Returns the telemetry signal name referenced by this predicate, if any.
    pub fn referenced_signal(&self) -> Option<&str> {
        match self {
            Self::MaxThreshold { signal, .. } | Self::MinThreshold { signal, .. } => Some(signal),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EmergencyAction {
    /// Freeze Agent write lease and inject a deterministic safe-state / E-Stop frame directly to transport.
    FreezeAndInjectFrame {
        channel_id: ChannelId,
        payload: Vec<u8>,
        reason: String,
    },
    /// Freeze Agent write lease without transmitting bytes.
    FreezeLeaseOnly { reason: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SafetyRule {
    pub id: String,
    pub layer: PolicyLayer,
    pub predicate: GuardPredicate,
    pub on_trigger: EmergencyAction,
    /// Required for `L2ExperimentSandbox` rules; identifies owning debug loop.
    pub experiment_id: Option<String>,
    /// Optional dry-run shadow window: before this monotonic timestamp, hits are counted without firing E-Stop.
    pub shadow_until_mono_ns: Option<u64>,
    /// Optional TTL expiration for automatic garbage collection (mandatory for L2).
    pub expires_at_mono_ns: Option<u64>,
}

/// Time-bounded write lease held by an AI Agent or script; human actions preempt immediately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteLease {
    pub token: String,
    pub holder: String,
    pub channel_id: ChannelId,
    pub expires_at_mono_ns: u64,
}

/// Outbound command submitted by an Agent; must prove freshness (`expected_state_epoch`) and lease ownership.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardedTxRequest {
    pub channel_id: ChannelId,
    pub lease_token: String,
    pub expected_state_epoch: u64,
    pub expected_policy_version: u64,
    pub payload: Vec<u8>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SafetyReject {
    #[error("STALE_STATE_ABORT: expected state_epoch {expected}, current {actual}")]
    StaleStateEpoch { expected: u64, actual: u64 },
    #[error("POLICY_VERSION_MISMATCH: expected policy_version {expected}, current {actual}")]
    PolicyVersionMismatch { expected: u64, actual: u64 },
    #[error("LEASE_REVOKED: write lease missing, expired, or preempted by human operator")]
    LeaseRevoked,
    #[error("L0_IMMUTABLE_AT_RUNTIME: use propose_l0_change + human approval to modify L0")]
    L0ImmutableAtRuntime,
    #[error("POLICY_RELAXATION_DENIED: L1 update violates monotonic tightening for rule '{0}'")]
    PolicyRelaxationDenied(String),
    #[error("L1_DELETE_FORBIDDEN: L1 baseline rules cannot be deleted via MCP")]
    L1DeleteForbidden,
    #[error("UNKNOWN_SIGNAL: '{0}' is not registered in the active Codec symbol table")]
    UnknownSignal(String),
    #[error("L2_QUOTA_EXCEEDED: experiment '{0}' reached max sandbox rule quota")]
    L2QuotaExceeded(String),
    #[error("L2_INVALID_SCOPE: L2 rules require experiment_id and expires_at_mono_ns")]
    L2InvalidScope,
    #[error("PROPOSAL_NOT_FOUND: '{0}'")]
    ProposalNotFound(String),
    #[error("IN_FLIGHT_TX_ACTIVE: cannot commit L0 change until bus reaches quiescent point")]
    NotQuiescent,
    #[error("FIREWALL_BLOCKED: {0}")]
    FirewallBlocked(String),
}
