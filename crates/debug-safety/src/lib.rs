//! Deterministic local safety & interlock kernel (`debug-safety`).
//!
//! Runs sub-millisecond in-process independently of LLM latency:
//! - Stratified 3-layer policy model (`L0 ∧ L1 ∧ L2` Strict AND evaluation)
//! - L0 Constitution: runtime-immutable, AI-proposable (`Propose-then-Sign`) with atomic quiescent commit
//! - L1 Baseline: monotonic ratchet (`Tighten-Only` AST verification)
//! - L2 Sandbox: experiment-scoped, symbol-table validated, dry-run shadowable, TTL auto-GC
//! - TX Firewall + `WriteLease` (human-preemptible) + `state_epoch` CAS freshness check

pub mod gatekeeper;
pub mod policy;
pub mod proposal;
pub mod ratchet;

pub use gatekeeper::{EStopEvent, SafetyGatekeeper};
pub use policy::{
    EmergencyAction, GuardPredicate, GuardedTxRequest, PolicyLayer, SafetyReject, SafetyRule,
    WriteLease,
};
pub use proposal::{HumanApproval, L0ChangeProposal, RiskDirection};
pub use ratchet::{classify_risk_direction, is_monotonic_tightening_of};
