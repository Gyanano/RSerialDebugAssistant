//! L0 Propose-then-Sign workflow: AI drafts constitution changes with evidence;
//! humans review semantic risk direction and sign off on the exact proposal digest
//! for atomic quiescent commit.

use crate::policy::SafetyRule;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskDirection {
    /// Brand-new safety invariant (green/low risk).
    Add,
    /// Strictly tightens an existing invariant (green/low risk).
    Tighten,
    /// Relaxes an existing invariant (red/high risk: requires explicit secondary confirmation).
    Relax,
    /// Removes an existing invariant (red/high risk: requires explicit secondary confirmation).
    Remove,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct L0ChangeProposal {
    pub proposal_id: String,
    pub base_policy_version: u64,
    pub target_rule_id: String,
    /// `Some(rule)` to add/replace, `None` to remove `target_rule_id`.
    pub proposed_rule: Option<SafetyRule>,
    /// Automatically computed by `debug-safety::ratchet::classify_risk_direction`.
    pub semantic_direction: RiskDirection,
    /// Canonical deterministic digest binding human approval to the exact reviewed contents.
    pub content_digest: String,
    pub rationale: String,
    pub evidence_refs: Vec<String>,
}

/// Deterministic 64-bit FNV-1a hex digest over canonical proposal fields.
pub fn compute_proposal_digest(
    proposal_id: &str,
    base_policy_version: u64,
    target_rule_id: &str,
    proposed_rule: &Option<SafetyRule>,
    semantic_direction: RiskDirection,
) -> String {
    let serialized = serde_json::to_vec(&(
        proposal_id,
        base_policy_version,
        target_rule_id,
        proposed_rule,
        semantic_direction,
    ))
    .unwrap_or_default();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in serialized {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HumanApproval {
    pub proposal_id: String,
    pub expected_policy_version: u64,
    pub expected_content_digest: String,
    pub approver: String,
    /// Explicit confirmation flag required when `semantic_direction` is `Relax` or `Remove`.
    pub confirmed_high_risk: bool,
    pub signature: String,
}
