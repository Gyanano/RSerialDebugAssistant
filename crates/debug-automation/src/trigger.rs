//! L1 Edge Trigger & State Compressor (10–500ms layer).
//!
//! Converts high-frequency hardware telemetry into low-frequency, structured `WakeupDigest`
//! events for L2 AI Agents, guarded by debounce counters, per-rule cooldowns, and a session-wide
//! wakeup budget circuit-breaker to prevent LLM token storms.

use debug_core::{ChannelId, SignalSample, SignalValue};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TriggerCondition {
    GreaterThan(f64),
    LessThan(f64),
    EqualsBool(bool),
    ContainsText(String),
}

impl TriggerCondition {
    pub fn matches(&self, value: &SignalValue) -> bool {
        match (self, value) {
            (Self::GreaterThan(limit), v) => v.as_f64().map(|x| x > *limit).unwrap_or(false),
            (Self::LessThan(limit), v) => v.as_f64().map(|x| x < *limit).unwrap_or(false),
            (Self::EqualsBool(expected), SignalValue::Bool(b)) => b == expected,
            (Self::ContainsText(needle), SignalValue::Text(haystack)) => haystack.contains(needle),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerSeverity {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerRule {
    pub id: String,
    pub signal: String,
    pub condition: TriggerCondition,
    /// Consecutive matching samples required before firing (anti-jitter debounce).
    pub debounce_hits: u32,
    /// Minimum milliseconds between consecutive wakeups from this rule.
    pub cooldown_ms: u64,
    pub severity: TriggerSeverity,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WakeupBudget {
    pub max_wakeups_per_session: u32,
    pub min_global_interval_ms: u64,
}

impl Default for WakeupBudget {
    fn default() -> Self {
        Self {
            max_wakeups_per_session: 30,
            min_global_interval_ms: 2_000,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalWindowStats {
    pub count: u64,
    pub min: f64,
    pub max: f64,
    pub last: f64,
}

/// Compact structured summary pushed to the L2 Cognitive LLM Agent on edge trigger.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WakeupDigest {
    pub rule_id: String,
    pub channel_id: ChannelId,
    pub signal: String,
    pub severity: TriggerSeverity,
    pub observed_value: SignalValue,
    pub t_mono_ns: u64,
    pub seq: u64,
    pub signal_stats: HashMap<String, SignalWindowStats>,
    pub wakeups_used: u32,
    pub wakeups_remaining: u32,
}

#[derive(Default)]
struct RuleRuntimeState {
    consecutive_hits: u32,
    last_fired_mono_ns: Option<u64>,
}

pub struct EdgeTriggerEngine {
    rules: Vec<TriggerRule>,
    rule_states: HashMap<String, RuleRuntimeState>,
    signal_stats: HashMap<String, SignalWindowStats>,
    budget: WakeupBudget,
    wakeups_used: u32,
    last_global_wakeup_mono_ns: Option<u64>,
}

impl EdgeTriggerEngine {
    pub fn new(budget: WakeupBudget) -> Self {
        Self {
            rules: Vec::new(),
            rule_states: HashMap::new(),
            signal_stats: HashMap::new(),
            budget,
            wakeups_used: 0,
            last_global_wakeup_mono_ns: None,
        }
    }

    pub fn add_rule(&mut self, rule: TriggerRule) {
        self.rules.retain(|r| r.id != rule.id);
        self.rules.push(rule);
    }

    pub fn wakeups_used(&self) -> u32 {
        self.wakeups_used
    }

    pub fn evaluate(&mut self, sample: &SignalSample, now_mono_ns: u64) -> Option<WakeupDigest> {
        if let Some(v) = sample.value.as_f64() {
            self.signal_stats
                .entry(sample.signal.clone())
                .and_modify(|s| {
                    s.count += 1;
                    if v < s.min {
                        s.min = v;
                    }
                    if v > s.max {
                        s.max = v;
                    }
                    s.last = v;
                })
                .or_insert(SignalWindowStats {
                    count: 1,
                    min: v,
                    max: v,
                    last: v,
                });
        }

        if self.wakeups_used >= self.budget.max_wakeups_per_session {
            return None;
        }
        if let Some(last_global) = self.last_global_wakeup_mono_ns {
            let min_gap_ns = self.budget.min_global_interval_ms.saturating_mul(1_000_000);
            if now_mono_ns.saturating_sub(last_global) < min_gap_ns {
                return None;
            }
        }

        for rule in &self.rules {
            if rule.signal != sample.signal {
                continue;
            }
            let st = self.rule_states.entry(rule.id.clone()).or_default();
            if rule.condition.matches(&sample.value) {
                st.consecutive_hits = st.consecutive_hits.saturating_add(1);
                let needed = rule.debounce_hits.max(1);
                if st.consecutive_hits < needed {
                    continue;
                }
                if let Some(last_fired) = st.last_fired_mono_ns {
                    let cooldown_ns = rule.cooldown_ms.saturating_mul(1_000_000);
                    if now_mono_ns.saturating_sub(last_fired) < cooldown_ns {
                        continue;
                    }
                }

                st.consecutive_hits = 0;
                st.last_fired_mono_ns = Some(now_mono_ns);
                self.wakeups_used += 1;
                self.last_global_wakeup_mono_ns = Some(now_mono_ns);

                return Some(WakeupDigest {
                    rule_id: rule.id.clone(),
                    channel_id: sample.channel_id.clone(),
                    signal: sample.signal.clone(),
                    severity: rule.severity,
                    observed_value: sample.value.clone(),
                    t_mono_ns: sample.t_mono_ns,
                    seq: sample.seq,
                    signal_stats: self.signal_stats.clone(),
                    wakeups_used: self.wakeups_used,
                    wakeups_remaining: self
                        .budget
                        .max_wakeups_per_session
                        .saturating_sub(self.wakeups_used),
                });
            } else {
                st.consecutive_hits = 0;
            }
        }

        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(val: f64, seq: u64, t_ms: u64) -> SignalSample {
        SignalSample {
            channel_id: "uart:COM3".into(),
            signal: "motor.temp".into(),
            value: SignalValue::Float(val),
            unit: Some("C".into()),
            t_mono_ns: t_ms * 1_000_000,
            seq,
        }
    }

    #[test]
    fn debounce_cooldown_and_budget_circuit_breaker_work() {
        let mut engine = EdgeTriggerEngine::new(WakeupBudget {
            max_wakeups_per_session: 2,
            min_global_interval_ms: 100,
        });
        engine.add_rule(TriggerRule {
            id: "temp_warn".into(),
            signal: "motor.temp".into(),
            condition: TriggerCondition::GreaterThan(75.0),
            debounce_hits: 2,
            cooldown_ms: 500,
            severity: TriggerSeverity::Warning,
        });

        // 1st hit: debounced
        assert!(engine.evaluate(&sample(78.0, 1, 1_000), 1_000_000_000).is_none());
        // 2nd consecutive hit: fires wakeup #1
        let d1 = engine
            .evaluate(&sample(79.5, 2, 1_050), 1_050_000_000)
            .expect("should fire after 2 consecutive hits");
        assert_eq!(d1.wakeups_used, 1);
        assert_eq!(d1.wakeups_remaining, 1);
        assert_eq!(d1.signal_stats["motor.temp"].max, 79.5);

        // Within 500ms cooldown: suppressed
        assert!(engine.evaluate(&sample(80.0, 3, 1_200), 1_200_000_000).is_none());
        assert!(engine.evaluate(&sample(81.0, 4, 1_300), 1_300_000_000).is_none());

        // After cooldown (t=1700ms): fires wakeup #2
        let d2 = engine
            .evaluate(&sample(82.0, 5, 1_700), 1_700_000_000)
            .expect("should fire after cooldown");
        assert_eq!(d2.wakeups_used, 2);
        assert_eq!(d2.wakeups_remaining, 0);

        // Session budget exhausted: permanently suppressed
        assert!(engine.evaluate(&sample(85.0, 6, 3_000), 3_000_000_000).is_none());
        assert!(engine.evaluate(&sample(86.0, 7, 4_000), 4_000_000_000).is_none());
    }
}
