//! Monotonic Ratchet AST verifier: proves whether a proposed guard update strictly tightens
//! (never relaxes) an existing protection, and classifies semantic risk for human L0 review.

use crate::policy::GuardPredicate;
use crate::proposal::RiskDirection;

/// Returns `true` iff `candidate` is mathematically at least as strict as `existing`
/// (i.e. feasible safe operating set of `candidate` is a subset of `existing`).
pub fn is_monotonic_tightening_of(candidate: &GuardPredicate, existing: &GuardPredicate) -> bool {
    match (candidate, existing) {
        (
            GuardPredicate::MaxThreshold {
                signal: s_new,
                limit: l_new,
                debounce_ms: d_new,
            },
            GuardPredicate::MaxThreshold {
                signal: s_old,
                limit: l_old,
                debounce_ms: d_old,
            },
        ) => s_new == s_old && l_new <= l_old && d_new <= d_old,
        (
            GuardPredicate::MinThreshold {
                signal: s_new,
                limit: l_new,
                debounce_ms: d_new,
            },
            GuardPredicate::MinThreshold {
                signal: s_old,
                limit: l_old,
                debounce_ms: d_old,
            },
        ) => s_new == s_old && l_new >= l_old && d_new <= d_old,
        (
            GuardPredicate::HeartbeatTimeout {
                channel_id: c_new,
                timeout_ms: t_new,
            },
            GuardPredicate::HeartbeatTimeout {
                channel_id: c_old,
                timeout_ms: t_old,
            },
        ) => c_new == c_old && t_new <= t_old,
        (
            GuardPredicate::TxRateLimit {
                channel_id: c_new,
                max_cmds_per_sec: r_new,
            },
            GuardPredicate::TxRateLimit {
                channel_id: c_old,
                max_cmds_per_sec: r_old,
            },
        ) => c_new == c_old && r_new <= r_old,
        (
            GuardPredicate::ForbiddenTxPrefix {
                channel_id: c_new,
                hex_prefix: p_new,
            },
            GuardPredicate::ForbiddenTxPrefix {
                channel_id: c_old,
                hex_prefix: p_old,
            },
        ) => {
            // A shorter prefix blocks a strict superset of frames (e.g. [0xFF] blocks [0xFF, 0x01]).
            c_new == c_old && p_old.starts_with(p_new)
        }
        _ => false,
    }
}

/// Automatically computes the semantic risk direction of a rule change for human L0 approval cards.
pub fn classify_risk_direction(
    existing: Option<&GuardPredicate>,
    proposed: Option<&GuardPredicate>,
) -> RiskDirection {
    match (existing, proposed) {
        (None, Some(_)) => RiskDirection::Add,
        (Some(_), None) => RiskDirection::Remove,
        (Some(old), Some(new)) => {
            if is_monotonic_tightening_of(new, old) {
                RiskDirection::Tighten
            } else {
                RiskDirection::Relax
            }
        }
        (None, None) => RiskDirection::Remove,
    }
}
