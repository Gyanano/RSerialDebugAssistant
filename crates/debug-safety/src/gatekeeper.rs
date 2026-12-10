//! Core deterministic `SafetyGatekeeper` engine implementing:
//! - Strict AND evaluation across `L0 ∧ L1 ∧ L2`
//! - L0 Propose-then-Sign with atomic quiescent commit + version/epoch bump
//! - L1 Monotonic Ratchet (add or tighten-only)
//! - L2 Ephemeral Sandbox (symbol-table check, dry-run shadow mode, quota, TTL GC)
//! - TX Firewall + WriteLease (human-preemptible) + `state_epoch` CAS freshness check

use crate::policy::{
    EmergencyAction, GuardPredicate, GuardedTxRequest, PolicyLayer, SafetyReject, SafetyRule,
    WriteLease,
};
use crate::proposal::{HumanApproval, L0ChangeProposal, RiskDirection};
use crate::ratchet::{classify_risk_direction, is_monotonic_tightening_of};
use debug_core::{ChannelId, SignalSample};
use debug_pipeline::SymbolTable;
use std::collections::HashMap;

pub const DEFAULT_L2_QUOTA_PER_EXPERIMENT: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct EStopEvent {
    pub rule_id: String,
    pub layer: PolicyLayer,
    pub signal: String,
    pub observed_value: f64,
    pub action: EmergencyAction,
}

pub struct SafetyGatekeeper {
    l0_rules: HashMap<String, SafetyRule>,
    l1_rules: HashMap<String, SafetyRule>,
    l2_rules: HashMap<String, SafetyRule>,
    pending_l0_proposals: HashMap<String, L0ChangeProposal>,
    active_leases: HashMap<ChannelId, WriteLease>,
    symbol_table: SymbolTable,
    policy_version: u64,
    state_epoch: u64,
    in_flight_tx: usize,
    l2_quota_per_experiment: usize,
    shadow_hit_counts: HashMap<String, u64>,
}

impl SafetyGatekeeper {
    pub fn new(initial_l0: Vec<SafetyRule>, symbol_table: SymbolTable) -> Self {
        let mut l0_rules = HashMap::new();
        for mut rule in initial_l0 {
            rule.layer = PolicyLayer::L0Constitution;
            l0_rules.insert(rule.id.clone(), rule);
        }
        Self {
            l0_rules,
            l1_rules: HashMap::new(),
            l2_rules: HashMap::new(),
            pending_l0_proposals: HashMap::new(),
            active_leases: HashMap::new(),
            symbol_table,
            policy_version: 1,
            state_epoch: 1,
            in_flight_tx: 0,
            l2_quota_per_experiment: DEFAULT_L2_QUOTA_PER_EXPERIMENT,
            shadow_hit_counts: HashMap::new(),
        }
    }

    pub fn policy_version(&self) -> u64 {
        self.policy_version
    }

    pub fn state_epoch(&self) -> u64 {
        self.state_epoch
    }

    pub fn bump_state_epoch(&mut self) -> u64 {
        self.state_epoch += 1;
        self.state_epoch
    }

    pub fn set_in_flight_tx(&mut self, count: usize) {
        self.in_flight_tx = count;
    }

    pub fn shadow_hits(&self, rule_id: &str) -> u64 {
        self.shadow_hit_counts.get(rule_id).copied().unwrap_or(0)
    }

    fn validate_signal_exists(&self, predicate: &GuardPredicate) -> Result<(), SafetyReject> {
        if let Some(sig) = predicate.referenced_signal() {
            if !self.symbol_table.contains(sig) {
                return Err(SafetyReject::UnknownSignal(sig.to_string()));
            }
        }
        Ok(())
    }

    // ── Lease Management (Dead-Man's Switch + Human Preemption) ──────────

    pub fn grant_lease(&mut self, lease: WriteLease) {
        self.active_leases.insert(lease.channel_id.clone(), lease);
    }

    /// Human operator always wins immediately: revokes Agent lease and bumps `state_epoch`.
    pub fn human_preempt_channel(&mut self, channel_id: &str) {
        self.active_leases.remove(channel_id);
        self.state_epoch += 1;
    }

    // ── L0: Propose-then-Sign ────────────────────────────────────────────

    pub fn propose_l0_change(
        &mut self,
        proposal_id: String,
        target_rule_id: String,
        mut proposed_rule: Option<SafetyRule>,
        rationale: String,
        evidence_refs: Vec<String>,
    ) -> Result<L0ChangeProposal, SafetyReject> {
        if let Some(ref mut rule) = proposed_rule {
            self.validate_signal_exists(&rule.predicate)?;
            rule.layer = PolicyLayer::L0Constitution;
            rule.id = target_rule_id.clone();
        }

        let existing_pred = self.l0_rules.get(&target_rule_id).map(|r| &r.predicate);
        let proposed_pred = proposed_rule.as_ref().map(|r| &r.predicate);
        let semantic_direction = classify_risk_direction(existing_pred, proposed_pred);

        let proposal = L0ChangeProposal {
            proposal_id: proposal_id.clone(),
            base_policy_version: self.policy_version,
            target_rule_id,
            proposed_rule,
            semantic_direction,
            rationale,
            evidence_refs,
        };
        self.pending_l0_proposals
            .insert(proposal_id, proposal.clone());
        Ok(proposal)
    }

    /// Atomically commits a human-signed L0 proposal at a quiescent point (no in-flight TX),
    /// incrementing `policy_version` and `state_epoch` to invalidate stale Agent plans.
    pub fn approve_and_commit_l0(&mut self, approval: HumanApproval) -> Result<u64, SafetyReject> {
        if self.in_flight_tx > 0 {
            return Err(SafetyReject::NotQuiescent);
        }
        let proposal = self
            .pending_l0_proposals
            .get(&approval.proposal_id)
            .ok_or_else(|| SafetyReject::ProposalNotFound(approval.proposal_id.clone()))?
            .clone();

        if proposal.base_policy_version != self.policy_version {
            return Err(SafetyReject::PolicyVersionMismatch {
                expected: proposal.base_policy_version,
                actual: self.policy_version,
            });
        }
        if matches!(
            proposal.semantic_direction,
            RiskDirection::Relax | RiskDirection::Remove
        ) && !approval.confirmed_high_risk
        {
            return Err(SafetyReject::FirewallBlocked(
                "High-risk L0 Relax/Remove requires confirmed_high_risk=true".into(),
            ));
        }

        match proposal.proposed_rule {
            Some(rule) => {
                self.l0_rules.insert(proposal.target_rule_id, rule);
            }
            None => {
                self.l0_rules.remove(&proposal.target_rule_id);
            }
        }
        self.pending_l0_proposals.remove(&approval.proposal_id);
        self.policy_version += 1;
        self.state_epoch += 1;
        Ok(self.policy_version)
    }

    // ── L1: Monotonic Ratchet (Add or Tighten-Only) ──────────────────────

    pub fn upsert_l1_tighten_only(&mut self, mut rule: SafetyRule) -> Result<(), SafetyReject> {
        self.validate_signal_exists(&rule.predicate)?;
        rule.layer = PolicyLayer::L1MonotonicBaseline;

        if let Some(existing) = self.l1_rules.get(&rule.id) {
            if !is_monotonic_tightening_of(&rule.predicate, &existing.predicate) {
                return Err(SafetyReject::PolicyRelaxationDenied(rule.id));
            }
        }
        self.l1_rules.insert(rule.id.clone(), rule);
        self.policy_version += 1;
        Ok(())
    }

    pub fn delete_l1_rule(&mut self, _rule_id: &str) -> Result<(), SafetyReject> {
        Err(SafetyReject::L1DeleteForbidden)
    }

    // ── L2: Ephemeral Experiment Sandbox (CRUD + Shadow + Auto-GC) ───────

    pub fn upsert_l2_sandbox_rule(
        &mut self,
        mut rule: SafetyRule,
        now_mono_ns: u64,
    ) -> Result<(), SafetyReject> {
        self.gc_expired_l2(now_mono_ns);
        self.validate_signal_exists(&rule.predicate)?;

        let Some(exp_id) = rule.experiment_id.clone() else {
            return Err(SafetyReject::L2InvalidScope);
        };
        if rule.expires_at_mono_ns.is_none() {
            return Err(SafetyReject::L2InvalidScope);
        }

        let is_update = self.l2_rules.contains_key(&rule.id);
        if !is_update {
            let current_count = self
                .l2_rules
                .values()
                .filter(|r| r.experiment_id.as_deref() == Some(exp_id.as_str()))
                .count();
            if current_count >= self.l2_quota_per_experiment {
                return Err(SafetyReject::L2QuotaExceeded(exp_id));
            }
        }

        rule.layer = PolicyLayer::L2ExperimentSandbox;
        self.l2_rules.insert(rule.id.clone(), rule);
        Ok(())
    }

    pub fn delete_l2_sandbox_rule(&mut self, rule_id: &str) -> bool {
        self.shadow_hit_counts.remove(rule_id);
        self.l2_rules.remove(rule_id).is_some()
    }

    /// Garbage-collects all expired L2 rules (zero impact on L0/L1).
    pub fn gc_expired_l2(&mut self, now_mono_ns: u64) -> usize {
        let before = self.l2_rules.len();
        self.l2_rules
            .retain(|_, r| r.expires_at_mono_ns.map(|exp| exp > now_mono_ns).unwrap_or(false));
        before - self.l2_rules.len()
    }

    // ── TX Firewall + Epoch CAS + Lease Validation ───────────────────────

    pub fn validate_tx(
        &self,
        req: &GuardedTxRequest,
        now_mono_ns: u64,
    ) -> Result<(), SafetyReject> {
        if req.expected_policy_version != self.policy_version {
            return Err(SafetyReject::PolicyVersionMismatch {
                expected: req.expected_policy_version,
                actual: self.policy_version,
            });
        }
        if req.expected_state_epoch != self.state_epoch {
            return Err(SafetyReject::StaleStateEpoch {
                expected: req.expected_state_epoch,
                actual: self.state_epoch,
            });
        }

        let Some(lease) = self.active_leases.get(&req.channel_id) else {
            return Err(SafetyReject::LeaseRevoked);
        };
        if lease.token != req.lease_token || lease.expires_at_mono_ns <= now_mono_ns {
            return Err(SafetyReject::LeaseRevoked);
        }

        // Strict AND TX firewall across L0 ∧ L1 ∧ L2
        for rule in self.all_active_rules(now_mono_ns) {
            if let GuardPredicate::ForbiddenTxPrefix {
                channel_id,
                hex_prefix,
            } = &rule.predicate
            {
                if channel_id == &req.channel_id && req.payload.starts_with(hex_prefix) {
                    return Err(SafetyReject::FirewallBlocked(format!(
                        "Rule '{}' ({:?}) blocks forbidden TX prefix {:02X?}",
                        rule.id, rule.layer, hex_prefix
                    )));
                }
            }
        }
        Ok(())
    }

    // ── RX Deterministic Reflex: Strict AND (L0 ∧ L1 ∧ L2) -> <1ms E-Stop ─

    pub fn evaluate_rx_signal(
        &mut self,
        sample: &SignalSample,
        now_mono_ns: u64,
    ) -> Option<EStopEvent> {
        let Some(val) = sample.value.as_f64() else {
            return None;
        };

        // Evaluate L0 first (highest authority), then L1, then active non-expired L2.
        let ordered_rules: Vec<SafetyRule> = self.all_active_rules(now_mono_ns).cloned().collect();
        for rule in ordered_rules {
            let violated = match &rule.predicate {
                GuardPredicate::MaxThreshold { signal, limit, .. } => {
                    signal == &sample.signal && val > *limit
                }
                GuardPredicate::MinThreshold { signal, limit, .. } => {
                    signal == &sample.signal && val < *limit
                }
                _ => false,
            };

            if violated {
                // Respect L2 shadow dry-run window: count hits without triggering E-Stop.
                if let Some(shadow_until) = rule.shadow_until_mono_ns {
                    if now_mono_ns < shadow_until {
                        *self.shadow_hit_counts.entry(rule.id.clone()).or_insert(0) += 1;
                        continue;
                    }
                }

                // Freeze channel lease immediately on E-Stop!
                self.active_leases.remove(&sample.channel_id);
                self.state_epoch += 1;

                return Some(EStopEvent {
                    rule_id: rule.id,
                    layer: rule.layer,
                    signal: sample.signal.clone(),
                    observed_value: val,
                    action: rule.on_trigger,
                });
            }
        }
        None
    }

    fn all_active_rules(&self, now_mono_ns: u64) -> impl Iterator<Item = &SafetyRule> {
        self.l0_rules
            .values()
            .chain(self.l1_rules.values())
            .chain(self.l2_rules.values().filter(move |r| {
                r.expires_at_mono_ns
                    .map(|exp| exp > now_mono_ns)
                    .unwrap_or(false)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use debug_core::{SignalDescriptor, SignalValue};

    fn test_symbols() -> SymbolTable {
        let mut st = SymbolTable::new();
        st.register(SignalDescriptor {
            name: "motor.temp".into(),
            unit: Some("C".into()),
            description: None,
        });
        st.register(SignalDescriptor {
            name: "bus.voltage".into(),
            unit: Some("V".into()),
            description: None,
        });
        st
    }

    fn estop_action() -> EmergencyAction {
        EmergencyAction::FreezeAndInjectFrame {
            channel_id: "can:can0".into(),
            payload: vec![0x00, 0x00],
            reason: "Thermal/Voltage redline".into(),
        }
    }

    #[test]
    fn l1_monotonic_ratchet_allows_tighten_and_blocks_relax_or_delete() {
        let mut gk = SafetyGatekeeper::new(vec![], test_symbols());

        let base = SafetyRule {
            id: "temp_cap".into(),
            layer: PolicyLayer::L1MonotonicBaseline,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 80.0,
                debounce_ms: 500,
            },
            on_trigger: estop_action(),
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };
        gk.upsert_l1_tighten_only(base).unwrap();

        // Tightening (80 -> 70, 500ms -> 200ms) succeeds
        let tighter = SafetyRule {
            id: "temp_cap".into(),
            layer: PolicyLayer::L1MonotonicBaseline,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 70.0,
                debounce_ms: 200,
            },
            on_trigger: estop_action(),
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };
        gk.upsert_l1_tighten_only(tighter).unwrap();

        // Relaxing (70 -> 95) MUST be rejected
        let looser = SafetyRule {
            id: "temp_cap".into(),
            layer: PolicyLayer::L1MonotonicBaseline,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 95.0,
                debounce_ms: 200,
            },
            on_trigger: estop_action(),
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };
        assert_eq!(
            gk.upsert_l1_tighten_only(looser),
            Err(SafetyReject::PolicyRelaxationDenied("temp_cap".into()))
        );

        // Deleting L1 rule MUST be forbidden
        assert_eq!(gk.delete_l1_rule("temp_cap"), Err(SafetyReject::L1DeleteForbidden));
    }

    #[test]
    fn l2_sandbox_validates_symbols_supports_shadow_and_auto_gc() {
        let mut gk = SafetyGatekeeper::new(vec![], test_symbols());

        // Hallucinated signal name is rejected immediately
        let bad_sig = SafetyRule {
            id: "bad".into(),
            layer: PolicyLayer::L2ExperimentSandbox,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor_temp_typo".into(),
                limit: 50.0,
                debounce_ms: 0,
            },
            on_trigger: estop_action(),
            experiment_id: Some("exp-1".into()),
            shadow_until_mono_ns: None,
            expires_at_mono_ns: Some(10_000),
        };
        assert_eq!(
            gk.upsert_l2_sandbox_rule(bad_sig, 1_000),
            Err(SafetyReject::UnknownSignal("motor_temp_typo".into()))
        );

        // Valid L2 rule with shadow window [0..5000) and TTL 10000
        let rule = SafetyRule {
            id: "exp_temp".into(),
            layer: PolicyLayer::L2ExperimentSandbox,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 60.0,
                debounce_ms: 0,
            },
            on_trigger: estop_action(),
            experiment_id: Some("exp-1".into()),
            shadow_until_mono_ns: Some(5_000),
            expires_at_mono_ns: Some(10_000),
        };
        gk.upsert_l2_sandbox_rule(rule, 1_000).unwrap();

        let hot = SignalSample {
            channel_id: "can:can0".into(),
            signal: "motor.temp".into(),
            value: SignalValue::Float(65.0),
            unit: Some("C".into()),
            t_mono_ns: 2_000,
            seq: 1,
        };

        // During shadow window (t=2000 < 5000): counted, no E-Stop
        assert!(gk.evaluate_rx_signal(&hot, 2_000).is_none());
        assert_eq!(gk.shadow_hits("exp_temp"), 1);

        // After shadow window (t=6000): fires E-Stop!
        let ev = gk.evaluate_rx_signal(&hot, 6_000).unwrap();
        assert_eq!(ev.rule_id, "exp_temp");

        // After TTL (t=12000): auto-GC cleans it up
        assert_eq!(gk.gc_expired_l2(12_000), 1);
        assert!(gk.evaluate_rx_signal(&hot, 12_000).is_none());
    }

    #[test]
    fn l0_propose_then_sign_commits_atomically_and_invalidates_stale_agent_tx() {
        let l0 = SafetyRule {
            id: "l0_temp".into(),
            layer: PolicyLayer::L0Constitution,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 90.0,
                debounce_ms: 100,
            },
            on_trigger: estop_action(),
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };
        let mut gk = SafetyGatekeeper::new(vec![l0], test_symbols());

        gk.grant_lease(WriteLease {
            token: "lease-abc".into(),
            holder: "agent-1".into(),
            channel_id: "can:can0".into(),
            expires_at_mono_ns: 99_999,
        });

        let stale_tx = GuardedTxRequest {
            channel_id: "can:can0".into(),
            lease_token: "lease-abc".into(),
            expected_state_epoch: gk.state_epoch(),
            expected_policy_version: gk.policy_version(),
            payload: vec![0x01, 0x02],
        };
        assert!(gk.validate_tx(&stale_tx, 1_000).is_ok());

        // AI proposes relaxing L0 90C -> 95C
        let prop = gk
            .propose_l0_change(
                "prop-1".into(),
                "l0_temp".into(),
                Some(SafetyRule {
                    id: "l0_temp".into(),
                    layer: PolicyLayer::L0Constitution,
                    predicate: GuardPredicate::MaxThreshold {
                        signal: "motor.temp".into(),
                        limit: 95.0,
                        debounce_ms: 100,
                    },
                    on_trigger: estop_action(),
                    experiment_id: None,
                    shadow_until_mono_ns: None,
                    expires_at_mono_ns: None,
                }),
                "Motor datasheet allows 95C peak".into(),
                vec!["blackbox:run-42".into()],
            )
            .unwrap();
        assert_eq!(prop.semantic_direction, RiskDirection::Relax);

        // High-risk relaxation without confirmed_high_risk=true is blocked
        assert!(gk
            .approve_and_commit_l0(HumanApproval {
                proposal_id: "prop-1".into(),
                approver: "Gyanano".into(),
                confirmed_high_risk: false,
                signature: "sig-1".into(),
            })
            .is_err());

        // Cannot commit while TX is in flight (must wait for quiescent point)
        gk.set_in_flight_tx(1);
        assert_eq!(
            gk.approve_and_commit_l0(HumanApproval {
                proposal_id: "prop-1".into(),
                approver: "Gyanano".into(),
                confirmed_high_risk: true,
                signature: "sig-1".into(),
            }),
            Err(SafetyReject::NotQuiescent)
        );

        // Once quiescent, commit succeeds and bumps policy_version + state_epoch
        gk.set_in_flight_tx(0);
        let new_ver = gk
            .approve_and_commit_l0(HumanApproval {
                proposal_id: "prop-1".into(),
                approver: "Gyanano".into(),
                confirmed_high_risk: true,
                signature: "sig-1".into(),
            })
            .unwrap();
        assert_eq!(new_ver, 2);

        // Old Agent TX reasoned under policy_version=1 is now rejected as stale!
        assert_eq!(
            gk.validate_tx(&stale_tx, 2_000),
            Err(SafetyReject::PolicyVersionMismatch {
                expected: 1,
                actual: 2
            })
        );
    }
}
