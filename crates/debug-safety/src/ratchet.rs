//! Monotonic Ratchet AST verifier: proves whether a proposed guard update strictly tightens
//! (never relaxes) an existing protection, and classifies semantic risk for human L0 review.

use crate::policy::{GuardPredicate, SafetyRule};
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
        ) => l_new.is_finite() && l_old.is_finite() && s_new == s_old && l_new <= l_old && d_new <= d_old,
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
        ) => l_new.is_finite() && l_old.is_finite() && s_new == s_old && l_new >= l_old && d_new <= d_old,
        (
            GuardPredicate::HeartbeatTimeout {
                channel_id: c_new,
                timeout_ms: t_new,
            },
            GuardPredicate::HeartbeatTimeout {
                channel_id: c_old,
                timeout_ms: t_old,
            },
        ) => c_new == c_old && *t_new > 0 && t_new <= t_old,
        (
            GuardPredicate::TxRateLimit {
                channel_id: c_new,
                max_cmds_per_sec: r_new,
            },
            GuardPredicate::TxRateLimit {
                channel_id: c_old,
                max_cmds_per_sec: r_old,
            },
        ) => c_new == c_old && *r_new > 0 && r_new <= r_old,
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
            // A shorter non-empty prefix blocks a strict superset of frames (e.g. [0xFF] blocks [0xFF, 0x01]).
            c_new == c_old && !p_new.is_empty() && p_old.starts_with(p_new)
        }
        _ => false,
    }
}

/// Full-rule monotonic tightening check: verifies predicate strictness, emergency action strength,
/// and guarantees no new suppression (`shadow_until_mono_ns`) is introduced.
pub fn is_rule_monotonic_tightening(candidate: &SafetyRule, existing: &SafetyRule) -> bool {
    if !is_monotonic_tightening_of(&candidate.predicate, &existing.predicate) {
        return false;
    }
    if candidate.on_trigger.strength_rank() < existing.on_trigger.strength_rank() {
        return false;
    }
    match (existing.shadow_until_mono_ns, candidate.shadow_until_mono_ns) {
        (None, Some(_)) => false,
        (Some(old_ts), Some(new_ts)) if new_ts > old_ts => false,
        _ => true,
    }
}

/// Automatically computes the semantic risk direction of a rule change for human L0 approval cards,
/// comparing effective protection (predicate, emergency action strength, and shadow suppression).
pub fn classify_risk_direction(
    existing: Option<&SafetyRule>,
    proposed: Option<&SafetyRule>,
) -> RiskDirection {
    match (existing, proposed) {
        (None, Some(_)) => RiskDirection::Add,
        (Some(_), None) => RiskDirection::Remove,
        (Some(old), Some(new)) => {
            if is_rule_monotonic_tightening(new, old) {
                RiskDirection::Tighten
            } else {
                RiskDirection::Relax
            }
        }
        (None, None) => RiskDirection::Remove,
    }
}
