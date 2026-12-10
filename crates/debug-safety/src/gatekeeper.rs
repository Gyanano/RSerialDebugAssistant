//! Core deterministic `SafetyGatekeeper` engine implementing:
//! - Strict AND evaluation across `L0 ∧ L1 ∧ L2` in deterministic `BTreeMap` order
//! - L0 Propose-then-Sign with content-digest binding, atomic quiescent commit & version/epoch bump
//! - L1 Monotonic Ratchet (add or tighten-only on predicate + action strength; no shadow mode)
//! - L2 Ephemeral Sandbox (experiment-scoped isolation, symbol-table check, shadow dry-run, quota, TTL GC)
//! - TX Firewall (`ForbiddenTxPrefix` + `TxRateLimit`), `HeartbeatTimeout`, WriteLease & `state_epoch` CAS

use crate::policy::{
    EmergencyAction, GuardPredicate, GuardedTxRequest, PolicyLayer, SafetyReject, SafetyRule,
    WriteLease,
};
use crate::proposal::{compute_proposal_digest, HumanApproval, L0ChangeProposal, RiskDirection};
use crate::ratchet::{classify_risk_direction, is_rule_monotonic_tightening};
use debug_core::{ChannelId, SignalSample};
use debug_pipeline::SymbolTable;
use std::collections::{BTreeMap, HashMap, VecDeque};

pub const DEFAULT_L2_QUOTA_PER_EXPERIMENT: usize = 20;

#[derive(Debug, Clone, PartialEq)]
pub struct EStopEvent {
    pub rule_id: String,
    pub layer: PolicyLayer,
    pub signal: String,
    pub observed_value: f64,
    pub action: EmergencyAction,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum RuleKey {
    L0(String),
    L1(String),
    L2 { experiment_id: String, rule_id: String },
}

pub struct SafetyGatekeeper {
    l0_rules: BTreeMap<String, SafetyRule>,
    l1_rules: BTreeMap<String, SafetyRule>,
    /// Keyed by `(experiment_id, rule_id)` for strict cross-experiment isolation and deterministic order.
    l2_rules: BTreeMap<(String, String), SafetyRule>,
    pending_l0_proposals: HashMap<String, L0ChangeProposal>,
    active_leases: HashMap<ChannelId, WriteLease>,
    symbol_table: SymbolTable,
    policy_version: u64,
    state_epoch: u64,
    in_flight_tx: usize,
    l2_quota_per_experiment: usize,
    /// Scoped shadow hit counts keyed by `(experiment_id, rule_id)`.
    shadow_hit_counts: HashMap<(String, String), u64>,
    /// Continuous threshold violation start timestamp per rule for `debounce_ms` enforcement.
    violation_since: HashMap<RuleKey, u64>,
    /// Sliding 1-second TX timestamps per channel for `TxRateLimit` enforcement.
    tx_history: HashMap<ChannelId, VecDeque<u64>>,
    /// Last observed RX activity timestamp per channel for `HeartbeatTimeout` enforcement.
    last_rx_mono_ns: HashMap<ChannelId, u64>,
}

impl SafetyGatekeeper {
    /// Fallible constructor validating every initial L0 rule against `symbol_table`, finiteness,
    /// and L0 immutability constraints (no shadow window).
    pub fn try_new(
        initial_l0: Vec<SafetyRule>,
        symbol_table: SymbolTable,
    ) -> Result<Self, SafetyReject> {
        let mut gk = Self {
            l0_rules: BTreeMap::new(),
            l1_rules: BTreeMap::new(),
            l2_rules: BTreeMap::new(),
            pending_l0_proposals: HashMap::new(),
            active_leases: HashMap::new(),
            symbol_table,
            policy_version: 1,
            state_epoch: 1,
            in_flight_tx: 0,
            l2_quota_per_experiment: DEFAULT_L2_QUOTA_PER_EXPERIMENT,
            shadow_hit_counts: HashMap::new(),
            violation_since: HashMap::new(),
            tx_history: HashMap::new(),
            last_rx_mono_ns: HashMap::new(),
        };

        for mut rule in initial_l0 {
            if rule.shadow_until_mono_ns.is_some() {
                return Err(SafetyReject::ShadowModeForbiddenForLayer(
                    PolicyLayer::L0Constitution,
                ));
            }
            gk.validate_predicate(&rule.predicate)?;
            rule.layer = PolicyLayer::L0Constitution;
            gk.l0_rules.insert(rule.id.clone(), rule);
        }
        Ok(gk)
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

    pub fn shadow_hits(&self, experiment_id: &str, rule_id: &str) -> u64 {
        self.shadow_hit_counts
            .get(&(experiment_id.to_string(), rule_id.to_string()))
            .copied()
            .unwrap_or(0)
    }

    pub fn list_l0_rules(&self) -> Vec<SafetyRule> {
        self.l0_rules.values().cloned().collect()
    }

    pub fn list_l1_rules(&self) -> Vec<SafetyRule> {
        self.l1_rules.values().cloned().collect()
    }

    pub fn list_l2_rules(&self, now_mono_ns: u64) -> Vec<SafetyRule> {
        self.l2_rules
            .values()
            .filter(|r| r.expires_at_mono_ns.map(|exp| exp > now_mono_ns).unwrap_or(false))
            .cloned()
            .collect()
    }

    pub fn list_pending_l0_proposals(&self) -> Vec<L0ChangeProposal> {
        self.pending_l0_proposals.values().cloned().collect()
    }

    fn validate_predicate(&self, predicate: &GuardPredicate) -> Result<(), SafetyReject> {
        predicate.validate()?;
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
        if self.pending_l0_proposals.contains_key(&proposal_id) {
            return Err(SafetyReject::ProposalAlreadyExists(proposal_id));
        }
        if let Some(ref mut rule) = proposed_rule {
            if rule.shadow_until_mono_ns.is_some() {
                return Err(SafetyReject::ShadowModeForbiddenForLayer(
                    PolicyLayer::L0Constitution,
                ));
            }
            self.validate_predicate(&rule.predicate)?;
            rule.layer = PolicyLayer::L0Constitution;
            rule.id = target_rule_id.clone();
        }

        let existing = self.l0_rules.get(&target_rule_id);
        let semantic_direction = classify_risk_direction(existing, proposed_rule.as_ref());
        let content_digest = compute_proposal_digest(
            &proposal_id,
            self.policy_version,
            &target_rule_id,
            &proposed_rule,
            semantic_direction,
        );

        let proposal = L0ChangeProposal {
            proposal_id: proposal_id.clone(),
            base_policy_version: self.policy_version,
            target_rule_id,
            proposed_rule,
            semantic_direction,
            content_digest,
            rationale,
            evidence_refs,
        };
        self.pending_l0_proposals.insert(proposal_id, proposal.clone());
        Ok(proposal)
    }

    /// Commits a human-signed L0 proposal atomically at a quiescent point (`in_flight_tx == 0`).
    /// Binds approval to the exact reviewed `content_digest` and `base_policy_version`.
    pub fn commit_l0_proposal(&mut self, approval: &HumanApproval) -> Result<u64, SafetyReject> {
        if approval.approver.trim().is_empty() || approval.signature.trim().is_empty() {
            return Err(SafetyReject::ApprovalMismatch(
                "approver and signature must be non-empty".into(),
            ));
        }

        let proposal = self
            .pending_l0_proposals
            .get(&approval.proposal_id)
            .ok_or_else(|| SafetyReject::ProposalNotFound(approval.proposal_id.clone()))?
            .clone();

        if approval.expected_content_digest != proposal.content_digest {
            return Err(SafetyReject::ApprovalMismatch(
                "approval content_digest does not match pending proposal".into(),
            ));
        }
        if approval.expected_policy_version != proposal.base_policy_version
            || proposal.base_policy_version != self.policy_version
        {
            return Err(SafetyReject::PolicyVersionMismatch {
                expected: approval.expected_policy_version,
                actual: self.policy_version,
            });
        }

        if matches!(
            proposal.semantic_direction,
            RiskDirection::Relax | RiskDirection::Remove
        ) && !approval.confirmed_high_risk
        {
            return Err(SafetyReject::HighRiskConfirmationRequired);
        }

        if self.in_flight_tx > 0 {
            return Err(SafetyReject::NotQuiescent {
                in_flight_tx: self.in_flight_tx,
            });
        }

        self.pending_l0_proposals.remove(&approval.proposal_id);
        self.violation_since
            .remove(&RuleKey::L0(proposal.target_rule_id.clone()));

        match proposal.proposed_rule {
            Some(rule) => {
                self.l0_rules.insert(proposal.target_rule_id, rule);
            }
            None => {
                self.l0_rules.remove(&proposal.target_rule_id);
            }
        }

        self.policy_version += 1;
        self.state_epoch += 1;
        Ok(self.policy_version)
    }

    // ── L1: Monotonic Ratchet (Add or Tighten-Only) ──────────────────────

    pub fn upsert_l1_tighten_only(&mut self, mut rule: SafetyRule) -> Result<u64, SafetyReject> {
        if rule.layer == PolicyLayer::L0Constitution {
            return Err(SafetyReject::L0ImmutableAtRuntime);
        }
        if rule.shadow_until_mono_ns.is_some() {
            return Err(SafetyReject::ShadowModeForbiddenForLayer(
                PolicyLayer::L1MonotonicBaseline,
            ));
        }
        self.validate_predicate(&rule.predicate)?;
        rule.layer = PolicyLayer::L1MonotonicBaseline;

        if let Some(existing) = self.l1_rules.get(&rule.id) {
            if !is_rule_monotonic_tightening(&rule, existing) {
                return Err(SafetyReject::PolicyRelaxationDenied(rule.id));
            }
        }

        self.violation_since.remove(&RuleKey::L1(rule.id.clone()));
        self.l1_rules.insert(rule.id.clone(), rule);
        self.policy_version += 1;
        Ok(self.policy_version)
    }

    pub fn attempt_delete_l1(&self, _rule_id: &str) -> Result<(), SafetyReject> {
        Err(SafetyReject::L1DeleteForbidden)
    }

    // ── L2: Experiment-Scoped Ephemeral Sandbox (CRUD + Quota + TTL GC) ──

    pub fn upsert_l2_sandbox(
        &mut self,
        mut rule: SafetyRule,
        now_mono_ns: u64,
    ) -> Result<u64, SafetyReject> {
        self.gc_expired_l2(now_mono_ns);

        let Some(ref exp_id) = rule.experiment_id else {
            return Err(SafetyReject::L2InvalidScope);
        };
        if exp_id.trim().is_empty() {
            return Err(SafetyReject::L2InvalidScope);
        }
        let Some(expires_at) = rule.expires_at_mono_ns else {
            return Err(SafetyReject::L2InvalidScope);
        };
        if expires_at <= now_mono_ns {
            return Err(SafetyReject::L2AlreadyExpired(rule.id));
        }

        self.validate_predicate(&rule.predicate)?;
        rule.layer = PolicyLayer::L2ExperimentSandbox;

        let key = (exp_id.clone(), rule.id.clone());
        let is_same_exp_update = self.l2_rules.contains_key(&key);
        if !is_same_exp_update {
            let exp_count = self
                .l2_rules
                .keys()
                .filter(|(e, _)| e == exp_id)
                .count();
            if exp_count >= self.l2_quota_per_experiment {
                return Err(SafetyReject::L2QuotaExceeded(exp_id.clone()));
            }
        }

        self.violation_since.remove(&RuleKey::L2 {
            experiment_id: exp_id.clone(),
            rule_id: rule.id.clone(),
        });
        self.l2_rules.insert(key, rule);
        self.policy_version += 1;
        Ok(self.policy_version)
    }

    pub fn delete_l2_sandbox(&mut self, experiment_id: &str, rule_id: &str) -> bool {
        let key = (experiment_id.to_string(), rule_id.to_string());
        let removed = self.l2_rules.remove(&key).is_some();
        if removed {
            self.shadow_hit_counts.remove(&key);
            self.violation_since.remove(&RuleKey::L2 {
                experiment_id: experiment_id.to_string(),
                rule_id: rule_id.to_string(),
            });
            self.policy_version += 1;
        }
        removed
    }

    /// Garbage-collects all expired L2 rules along with their shadow counters and debounce state.
    pub fn gc_expired_l2(&mut self, now_mono_ns: u64) -> usize {
        let expired_keys: Vec<(String, String)> = self
            .l2_rules
            .iter()
            .filter(|(_, r)| {
                !r.expires_at_mono_ns
                    .map(|exp| exp > now_mono_ns)
                    .unwrap_or(false)
            })
            .map(|(k, _)| k.clone())
            .collect();

        for key in &expired_keys {
            self.l2_rules.remove(key);
            self.shadow_hit_counts.remove(key);
            self.violation_since.remove(&RuleKey::L2 {
                experiment_id: key.0.clone(),
                rule_id: key.1.clone(),
            });
        }
        expired_keys.len()
    }

    // ── TX Firewall + Rate Limiter + Epoch CAS + Lease Validation ────────

    pub fn validate_tx(
        &mut self,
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

        // Prune sliding 1-second TX window for this channel
        let window_start = now_mono_ns.saturating_sub(1_000_000_000);
        let history = self.tx_history.entry(req.channel_id.clone()).or_default();
        while history.front().is_some_and(|&ts| ts < window_start) {
            history.pop_front();
        }
        let recent_tx_count = history.len() as u32;

        // Collect deterministic rule list (L0 -> L1 -> active L2)
        let active_rules: Vec<(RuleKey, SafetyRule)> = self.ordered_active_rules(now_mono_ns);

        for (rkey, rule) in active_rules {
            let is_l2_shadowed = rule.layer == PolicyLayer::L2ExperimentSandbox
                && rule
                    .shadow_until_mono_ns
                    .is_some_and(|until| now_mono_ns < until);

            match &rule.predicate {
                GuardPredicate::ForbiddenTxPrefix {
                    channel_id,
                    hex_prefix,
                } if channel_id == &req.channel_id && req.payload.starts_with(hex_prefix) => {
                    if is_l2_shadowed {
                        if let RuleKey::L2 {
                            experiment_id,
                            rule_id,
                        } = rkey
                        {
                            *self
                                .shadow_hit_counts
                                .entry((experiment_id, rule_id))
                                .or_insert(0) += 1;
                        }
                        continue;
                    }
                    return Err(SafetyReject::FirewallBlocked(format!(
                        "Rule '{}' ({:?}) blocks forbidden TX prefix {:02X?}",
                        rule.id, rule.layer, hex_prefix
                    )));
                }
                GuardPredicate::TxRateLimit {
                    channel_id,
                    max_cmds_per_sec,
                } if channel_id == &req.channel_id && recent_tx_count >= *max_cmds_per_sec => {
                    if is_l2_shadowed {
                        if let RuleKey::L2 {
                            experiment_id,
                            rule_id,
                        } = rkey
                        {
                            *self
                                .shadow_hit_counts
                                .entry((experiment_id, rule_id))
                                .or_insert(0) += 1;
                        }
                        continue;
                    }
                    return Err(SafetyReject::RateLimitExceeded {
                        rule_id: rule.id,
                        max_cmds_per_sec: *max_cmds_per_sec,
                    });
                }
                _ => {}
            }
        }

        // Reserve rate-limit slot upon admission
        self.tx_history
            .entry(req.channel_id.clone())
            .or_default()
            .push_back(now_mono_ns);
        Ok(())
    }

    // ── RX Deterministic Reflex: Strict AND (L0 ∧ L1 ∧ L2) ───────────────

    pub fn record_rx_activity(&mut self, channel_id: &str, now_mono_ns: u64) {
        self.last_rx_mono_ns
            .insert(channel_id.to_string(), now_mono_ns);
    }

    pub fn evaluate_rx_signal(
        &mut self,
        sample: &SignalSample,
        now_mono_ns: u64,
    ) -> Option<EStopEvent> {
        self.record_rx_activity(&sample.channel_id, now_mono_ns);
        let val = sample.value.as_f64()?;

        let ordered_rules = self.ordered_active_rules(now_mono_ns);
        for (rkey, rule) in ordered_rules {
            let (matches_signal, violated, debounce_ms) = match &rule.predicate {
                GuardPredicate::MaxThreshold {
                    signal,
                    limit,
                    debounce_ms,
                } if signal == &sample.signal => (true, val > *limit, *debounce_ms),
                GuardPredicate::MinThreshold {
                    signal,
                    limit,
                    debounce_ms,
                } if signal == &sample.signal => (true, val < *limit, *debounce_ms),
                _ => (false, false, 0),
            };

            if !matches_signal {
                continue;
            }

            if !violated {
                self.violation_since.remove(&rkey);
                continue;
            }

            // Enforce threshold debounce
            if debounce_ms > 0 {
                let first_ts = *self.violation_since.entry(rkey.clone()).or_insert(now_mono_ns);
                let elapsed_ns = now_mono_ns.saturating_sub(first_ts);
                if elapsed_ns < debounce_ms.saturating_mul(1_000_000) {
                    continue;
                }
            }

            // Shadow dry-run window applies strictly to L2ExperimentSandbox
            if rule.layer == PolicyLayer::L2ExperimentSandbox {
                if let Some(shadow_until) = rule.shadow_until_mono_ns {
                    if now_mono_ns < shadow_until {
                        if let RuleKey::L2 {
                            experiment_id,
                            rule_id,
                        } = rkey
                        {
                            *self
                                .shadow_hit_counts
                                .entry((experiment_id, rule_id))
                                .or_insert(0) += 1;
                        }
                        continue;
                    }
                }
            }

            // Freeze source channel lease AND target action channel lease immediately on E-Stop
            self.active_leases.remove(&sample.channel_id);
            if let EmergencyAction::FreezeAndInjectFrame { ref channel_id, .. } = rule.on_trigger {
                self.active_leases.remove(channel_id);
            }
            self.state_epoch += 1;
            self.violation_since.remove(&rkey);

            return Some(EStopEvent {
                rule_id: rule.id,
                layer: rule.layer,
                signal: sample.signal.clone(),
                observed_value: val,
                action: rule.on_trigger,
            });
        }
        None
    }

    /// Timer-driven evaluator for `HeartbeatTimeout` rules, independent of RX arrivals.
    pub fn evaluate_heartbeats(&mut self, now_mono_ns: u64) -> Vec<EStopEvent> {
        let ordered_rules = self.ordered_active_rules(now_mono_ns);
        let mut events = Vec::new();

        for (rkey, rule) in ordered_rules {
            let GuardPredicate::HeartbeatTimeout {
                ref channel_id,
                timeout_ms,
            } = rule.predicate
            else {
                continue;
            };

            let Some(&last_rx) = self.last_rx_mono_ns.get(channel_id) else {
                continue;
            };
            let elapsed_ns = now_mono_ns.saturating_sub(last_rx);
            if elapsed_ns < timeout_ms.saturating_mul(1_000_000) {
                continue;
            }

            if rule.layer == PolicyLayer::L2ExperimentSandbox {
                if let Some(shadow_until) = rule.shadow_until_mono_ns {
                    if now_mono_ns < shadow_until {
                        if let RuleKey::L2 {
                            experiment_id,
                            rule_id,
                        } = rkey
                        {
                            *self
                                .shadow_hit_counts
                                .entry((experiment_id, rule_id))
                                .or_insert(0) += 1;
                        }
                        continue;
                    }
                }
            }

            self.active_leases.remove(channel_id);
            if let EmergencyAction::FreezeAndInjectFrame {
                channel_id: ref target_ch,
                ..
            } = rule.on_trigger
            {
                self.active_leases.remove(target_ch);
            }
            self.state_epoch += 1;

            events.push(EStopEvent {
                rule_id: rule.id,
                layer: rule.layer,
                signal: format!("heartbeat:{}", channel_id),
                observed_value: (elapsed_ns / 1_000_000) as f64,
                action: rule.on_trigger,
            });
        }
        events
    }

    fn ordered_active_rules(&self, now_mono_ns: u64) -> Vec<(RuleKey, SafetyRule)> {
        let mut out = Vec::with_capacity(
            self.l0_rules.len() + self.l1_rules.len() + self.l2_rules.len(),
        );
        for (id, r) in &self.l0_rules {
            out.push((RuleKey::L0(id.clone()), r.clone()));
        }
        for (id, r) in &self.l1_rules {
            out.push((RuleKey::L1(id.clone()), r.clone()));
        }
        for ((exp, id), r) in &self.l2_rules {
            if r.expires_at_mono_ns
                .map(|exp_ts| exp_ts > now_mono_ns)
                .unwrap_or(false)
            {
                out.push((
                    RuleKey::L2 {
                        experiment_id: exp.clone(),
                        rule_id: id.clone(),
                    },
                    r.clone(),
                ));
            }
        }
        out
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
    fn l1_monotonic_ratchet_allows_tighten_and_blocks_relax_action_downgrade_or_shadow() {
        let mut gk = SafetyGatekeeper::try_new(vec![], test_symbols()).unwrap();

        let base = SafetyRule {
            id: "temp_cap".into(),
            layer: PolicyLayer::L1MonotonicBaseline,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 85.0,
                debounce_ms: 100,
            },
            on_trigger: estop_action(),
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };
        gk.upsert_l1_tighten_only(base.clone()).unwrap();

        // Strictly tighter (80C, 50ms) -> allowed
        let mut tighter = base.clone();
        tighter.predicate = GuardPredicate::MaxThreshold {
            signal: "motor.temp".into(),
            limit: 80.0,
            debounce_ms: 50,
        };
        gk.upsert_l1_tighten_only(tighter.clone()).unwrap();

        // Downgrading action to FreezeLeaseOnly -> DENIED
        let mut weaker_action = tighter.clone();
        weaker_action.on_trigger = EmergencyAction::FreezeLeaseOnly {
            reason: "downgraded".into(),
        };
        assert!(matches!(
            gk.upsert_l1_tighten_only(weaker_action),
            Err(SafetyReject::PolicyRelaxationDenied(_))
        ));

        // Attaching shadow_until_mono_ns on L1 -> DENIED
        let mut shadowed_l1 = tighter;
        shadowed_l1.shadow_until_mono_ns = Some(999_999);
        assert!(matches!(
            gk.upsert_l1_tighten_only(shadowed_l1),
            Err(SafetyReject::ShadowModeForbiddenForLayer(
                PolicyLayer::L1MonotonicBaseline
            ))
        ));

        // Relaxing threshold -> DENIED
        let mut relaxed = base;
        relaxed.predicate = GuardPredicate::MaxThreshold {
            signal: "motor.temp".into(),
            limit: 95.0,
            debounce_ms: 50,
        };
        assert_eq!(
            gk.upsert_l1_tighten_only(relaxed),
            Err(SafetyReject::PolicyRelaxationDenied("temp_cap".into()))
        );

        // Deleting L1 -> FORBIDDEN
        assert_eq!(
            gk.attempt_delete_l1("temp_cap"),
            Err(SafetyReject::L1DeleteForbidden)
        );
    }

    #[test]
    fn l0_propose_then_sign_binds_digest_enforces_quiescence_and_high_risk() {
        let l0_initial = SafetyRule {
            id: "l0_temp".into(),
            layer: PolicyLayer::L0Constitution,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 90.0,
                debounce_ms: 0,
            },
            on_trigger: estop_action(),
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };
        let mut gk = SafetyGatekeeper::try_new(vec![l0_initial.clone()], test_symbols()).unwrap();

        let mut relaxed = l0_initial;
        relaxed.predicate = GuardPredicate::MaxThreshold {
            signal: "motor.temp".into(),
            limit: 95.0,
            debounce_ms: 0,
        };
        let prop = gk
            .propose_l0_change(
                "prop-1".into(),
                "l0_temp".into(),
                Some(relaxed.clone()),
                "Higher-grade windings installed".into(),
                vec!["blackbox://snap-42".into()],
            )
            .unwrap();
        assert_eq!(prop.semantic_direction, RiskDirection::Relax);

        // Duplicate proposal ID cannot overwrite pending proposal
        assert!(matches!(
            gk.propose_l0_change("prop-1".into(), "l0_temp".into(), Some(relaxed), "dup".into(), vec![]),
            Err(SafetyReject::ProposalAlreadyExists(_))
        ));

        // Digest mismatch rejected
        let bad_digest = HumanApproval {
            proposal_id: "prop-1".into(),
            expected_policy_version: prop.base_policy_version,
            expected_content_digest: "deadbeef".into(),
            approver: "gyanano".into(),
            confirmed_high_risk: true,
            signature: "sig-ok".into(),
        };
        assert!(matches!(
            gk.commit_l0_proposal(&bad_digest),
            Err(SafetyReject::ApprovalMismatch(_))
        ));

        // Missing high-risk confirmation rejected
        let weak_approval = HumanApproval {
            proposal_id: "prop-1".into(),
            expected_policy_version: prop.base_policy_version,
            expected_content_digest: prop.content_digest.clone(),
            approver: "gyanano".into(),
            confirmed_high_risk: false,
            signature: "sig-ok".into(),
        };
        assert_eq!(
            gk.commit_l0_proposal(&weak_approval),
            Err(SafetyReject::HighRiskConfirmationRequired)
        );

        // In-flight TX blocks commit
        gk.set_in_flight_tx(1);
        let strong_approval = HumanApproval {
            confirmed_high_risk: true,
            ..weak_approval
        };
        assert_eq!(
            gk.commit_l0_proposal(&strong_approval),
            Err(SafetyReject::NotQuiescent { in_flight_tx: 1 })
        );

        // Quiescent -> atomic commit succeeds
        gk.set_in_flight_tx(0);
        let new_ver = gk.commit_l0_proposal(&strong_approval).unwrap();
        assert_eq!(new_ver, 2);
        assert_eq!(gk.state_epoch(), 2);
    }

    #[test]
    fn debounce_rate_limit_heartbeat_and_l2_isolation_all_enforced() {
        let mut gk = SafetyGatekeeper::try_new(vec![], test_symbols()).unwrap();

        // Unknown signal rejected
        let bad_sig = SafetyRule {
            id: "hallucinated".into(),
            layer: PolicyLayer::L2ExperimentSandbox,
            predicate: GuardPredicate::MaxThreshold {
                signal: "flux.capacitor".into(),
                limit: 1.21,
                debounce_ms: 0,
            },
            on_trigger: estop_action(),
            experiment_id: Some("exp-1".into()),
            shadow_until_mono_ns: None,
            expires_at_mono_ns: Some(10_000_000_000),
        };
        assert_eq!(
            gk.upsert_l2_sandbox(bad_sig, 1_000),
            Err(SafetyReject::UnknownSignal("flux.capacitor".into()))
        );

        // L1 threshold with 100ms debounce
        gk.upsert_l1_tighten_only(SafetyRule {
            id: "debounced_temp".into(),
            layer: PolicyLayer::L1MonotonicBaseline,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 70.0,
                debounce_ms: 100,
            },
            on_trigger: estop_action(),
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        })
        .unwrap();

        let hot = SignalSample {
            channel_id: "uart:COM3".into(),
            signal: "motor.temp".into(),
            value: SignalValue::Float(75.0),
            unit: Some("C".into()),
            t_mono_ns: 1_000_000_000,
            seq: 1,
        };
        // First hit at t=1000ms: debounced
        assert!(gk.evaluate_rx_signal(&hot, 1_000_000_000).is_none());
        // Still within 100ms (t=1050ms): debounced
        assert!(gk.evaluate_rx_signal(&hot, 1_050_000_000).is_none());
        // At t=1100ms: triggers E-Stop and revokes BOTH uart:COM3 and can:can0 leases!
        gk.grant_lease(WriteLease {
            token: "t1".into(),
            holder: "agent".into(),
            channel_id: "can:can0".into(),
            expires_at_mono_ns: 9_000_000_000,
        });
        let ev = gk.evaluate_rx_signal(&hot, 1_100_000_000).unwrap();
        assert_eq!(ev.rule_id, "debounced_temp");
        assert!(!gk.active_leases.contains_key("can:can0"));

        // TxRateLimit enforcement (1 cmd/sec)
        gk.upsert_l1_tighten_only(SafetyRule {
            id: "rate_1hz".into(),
            layer: PolicyLayer::L1MonotonicBaseline,
            predicate: GuardPredicate::TxRateLimit {
                channel_id: "can:can0".into(),
                max_cmds_per_sec: 1,
            },
            on_trigger: estop_action(),
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        })
        .unwrap();
        gk.grant_lease(WriteLease {
            token: "t2".into(),
            holder: "agent".into(),
            channel_id: "can:can0".into(),
            expires_at_mono_ns: 9_000_000_000,
        });
        let req = GuardedTxRequest {
            channel_id: "can:can0".into(),
            lease_token: "t2".into(),
            expected_state_epoch: gk.state_epoch(),
            expected_policy_version: gk.policy_version(),
            payload: vec![0x01],
        };
        gk.validate_tx(&req, 2_000_000_000).unwrap();
        assert!(matches!(
            gk.validate_tx(&req, 2_100_000_000),
            Err(SafetyReject::RateLimitExceeded { .. })
        ));

        // HeartbeatTimeout enforcement
        gk.upsert_l1_tighten_only(SafetyRule {
            id: "hb_500ms".into(),
            layer: PolicyLayer::L1MonotonicBaseline,
            predicate: GuardPredicate::HeartbeatTimeout {
                channel_id: "uart:COM3".into(),
                timeout_ms: 500,
            },
            on_trigger: EmergencyAction::FreezeLeaseOnly {
                reason: "RX silent".into(),
            },
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        })
        .unwrap();
        gk.record_rx_activity("uart:COM3", 3_000_000_000);
        assert!(gk.evaluate_heartbeats(3_200_000_000).is_empty());
        let hb_events = gk.evaluate_heartbeats(3_600_000_000);
        assert_eq!(hb_events.len(), 1);
        assert_eq!(hb_events[0].rule_id, "hb_500ms");

        // L2 cross-experiment isolation & GC shadow cleanup
        let l2_a = SafetyRule {
            id: "shared_id".into(),
            layer: PolicyLayer::L2ExperimentSandbox,
            predicate: GuardPredicate::MaxThreshold {
                signal: "bus.voltage".into(),
                limit: 26.0,
                debounce_ms: 0,
            },
            on_trigger: estop_action(),
            experiment_id: Some("exp-A".into()),
            shadow_until_mono_ns: Some(4_500_000_000),
            expires_at_mono_ns: Some(5_000_000_000),
        };
        let mut l2_b = l2_a.clone();
        l2_b.experiment_id = Some("exp-B".into());
        gk.upsert_l2_sandbox(l2_a, 4_000_000_000).unwrap();
        gk.upsert_l2_sandbox(l2_b, 4_000_000_000).unwrap();

        let v_hi = SignalSample {
            channel_id: "can:can0".into(),
            signal: "bus.voltage".into(),
            value: SignalValue::Float(28.0),
            unit: Some("V".into()),
            t_mono_ns: 4_100_000_000,
            seq: 2,
        };
        assert!(gk.evaluate_rx_signal(&v_hi, 4_100_000_000).is_none());
        assert_eq!(gk.shadow_hits("exp-A", "shared_id"), 1);
        assert_eq!(gk.shadow_hits("exp-B", "shared_id"), 1);

        // Deleting exp-A does NOT touch exp-B
        assert!(gk.delete_l2_sandbox("exp-A", "shared_id"));
        assert_eq!(gk.shadow_hits("exp-A", "shared_id"), 0);
        assert_eq!(gk.shadow_hits("exp-B", "shared_id"), 1);

        // GC at t=6s cleans up exp-B AND its shadow counter
        assert_eq!(gk.gc_expired_l2(6_000_000_000), 1);
        assert_eq!(gk.shadow_hits("exp-B", "shared_id"), 0);
    }
}
