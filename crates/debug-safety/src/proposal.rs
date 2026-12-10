//! L0 Propose-then-Sign workflow: AI drafts constitution changes with evidence;
//! humans review semantic risk direction and sign off for atomic quiescent commit.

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
    pub rationale: String,
    pub evidence_refs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HumanApproval {
    pub proposal_id: String,
    pub approver: String,
    /// Explicit confirmation flag required when `semantic_direction` is `Relax` or `Remove`.
    pub confirmed_high_risk: bool,
    pub signature: String,
}
