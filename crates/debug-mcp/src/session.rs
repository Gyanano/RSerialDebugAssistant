//! Headless multi-channel session orchestrator owning transports, EventBus,
//! SafetyGatekeeper, EdgeTriggerEngine, BlackboxRingSink, and active ChannelRuntimes.

use anyhow::{anyhow, Result};
use debug_automation::{ChannelRuntime, EdgeTriggerEngine, WakeupBudget};
use debug_core::{mono_now_ns, ChannelId, EventBus, SignalDescriptor, TransportMeta};
use debug_pipeline::{
    BlackboxRingSink, BlackboxSnapshot, Codec, FrameDelimiter, FrameSegmentationConfig,
    FrameSegmentationMode, FrameSegmenter, Framer, JsonLinesCodec, PassThroughFramer, SymbolTable,
};
use debug_safety::{
    GuardedTxRequest, HumanApproval, L0ChangeProposal, SafetyGatekeeper, SafetyReject, SafetyRule,
    WriteLease,
};
use debug_transport::{EndpointDescriptor, TransportRegistry};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyStateSummary {
    pub policy_version: u64,
    pub state_epoch: u64,
    pub l0_rules: Vec<SafetyRule>,
    pub l1_rules: Vec<SafetyRule>,
    pub l2_rules: Vec<SafetyRule>,
    pub pending_l0_proposals: Vec<L0ChangeProposal>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TransportKindInfo {
    pub kind: String,
    pub is_message_oriented: bool,
    pub max_mtu: usize,
    pub supports_flow_signals: bool,
    pub config_schema: Value,
}

pub struct OmniSessionManager {
    registry: Arc<TransportRegistry>,
    bus: Arc<EventBus>,
    gatekeeper: Arc<Mutex<SafetyGatekeeper>>,
    trigger_engine: Arc<Mutex<EdgeTriggerEngine>>,
    blackbox: Arc<Mutex<BlackboxRingSink>>,
    codec: Option<Arc<dyn Codec>>,
    channels: Mutex<HashMap<ChannelId, Arc<ChannelRuntime>>>,
}

impl OmniSessionManager {
    pub fn new(
        registry: TransportRegistry,
        initial_l0: Vec<SafetyRule>,
        declared_signals: Vec<SignalDescriptor>,
    ) -> Result<Self> {
        let mut symbols = SymbolTable::new();
        for desc in &declared_signals {
            symbols.register(desc.clone());
        }
        let gatekeeper = SafetyGatekeeper::try_new(initial_l0, symbols)?;
        let codec: Option<Arc<dyn Codec>> = if declared_signals.is_empty() {
            None
        } else {
            Some(Arc::new(JsonLinesCodec::new(declared_signals)))
        };

        Ok(Self {
            registry: Arc::new(registry),
            bus: Arc::new(EventBus::new()),
            gatekeeper: Arc::new(Mutex::new(gatekeeper)),
            trigger_engine: Arc::new(Mutex::new(EdgeTriggerEngine::new(WakeupBudget::default()))),
            blackbox: Arc::new(Mutex::new(BlackboxRingSink::new(2048, 4 * 1024 * 1024))),
            codec,
            channels: Mutex::new(HashMap::new()),
        })
    }

    pub fn list_transports(&self) -> Vec<TransportKindInfo> {
        self.registry
            .list_kinds()
            .into_iter()
            .filter_map(|kind| {
                let f = self.registry.get(&kind)?;
                let caps = f.capabilities();
                Some(TransportKindInfo {
                    kind,
                    is_message_oriented: caps.is_message_oriented,
                    max_mtu: caps.max_mtu,
                    supports_flow_signals: caps.supports_flow_signals,
                    config_schema: f.config_schema(),
                })
            })
            .collect()
    }

    pub async fn discover_endpoints(&self, kind: &str) -> Result<Vec<EndpointDescriptor>> {
        let factory = self
            .registry
            .get(kind)
            .ok_or_else(|| anyhow!("Unknown transport kind: {kind}"))?;
        factory.discover().await
    }

    pub async fn open_channel(
        &self,
        kind: &str,
        channel_id: ChannelId,
        config: Value,
    ) -> Result<()> {
        let factory = self
            .registry
            .get(kind)
            .ok_or_else(|| anyhow!("Unknown transport kind: {kind}"))?;
        let caps = factory.capabilities();
        let (reader, writer) = factory.open(channel_id.clone(), config.clone()).await?;

        let framer: Box<dyn Framer> = if caps.is_message_oriented {
            Box::new(PassThroughFramer)
        } else {
            Box::new(FrameSegmenter::new(
                FrameSegmentationConfig {
                    mode: FrameSegmentationMode::Combined,
                    delimiter: FrameDelimiter::AnyNewline,
                    ..Default::default()
                },
                Instant::now(),
            ))
        };

        let default_tx_meta = match kind {
            "uart" => TransportMeta::Uart {
                baud_rate: config
                    .get("baud_rate")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(115200) as u32,
            },
            "tcp" => {
                let host = config.get("host").and_then(|v| v.as_str()).unwrap_or("127.0.0.1");
                let port = config.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
                format!("{host}:{port}")
                    .parse()
                    .map(|peer_addr| TransportMeta::Tcp { peer_addr })
                    .unwrap_or_else(|_| TransportMeta::MockReplay {
                        source: format!("mcp:{kind}"),
                    })
            }
            "udp" => {
                let remote = config
                    .get("remote_addr")
                    .and_then(|v| v.as_str())
                    .unwrap_or("127.0.0.1:0");
                remote
                    .parse()
                    .map(|peer_addr| TransportMeta::Udp { peer_addr })
                    .unwrap_or_else(|_| TransportMeta::MockReplay {
                        source: format!("mcp:{kind}"),
                    })
            }
            _ => TransportMeta::MockReplay {
                source: format!("mcp:{kind}"),
            },
        };

        let (runtime, _estop_rx, _wakeup_rx) = ChannelRuntime::spawn(
            channel_id.clone(),
            reader,
            writer,
            framer,
            self.codec.clone(),
            Arc::clone(&self.bus),
            Arc::clone(&self.gatekeeper),
            Arc::clone(&self.trigger_engine),
            Arc::clone(&self.blackbox),
            default_tx_meta,
        );

        let mut map = self.channels.lock().unwrap();
        if let Some(prev) = map.insert(channel_id, Arc::new(runtime)) {
            prev.abort();
        }
        Ok(())
    }

    pub fn close_channel(&self, channel_id: &str) -> bool {
        let mut map = self.channels.lock().unwrap();
        if let Some(rt) = map.remove(channel_id) {
            rt.abort();
            true
        } else {
            false
        }
    }

    pub fn list_open_channels(&self) -> Vec<ChannelId> {
        let mut keys: Vec<ChannelId> = self.channels.lock().unwrap().keys().cloned().collect();
        keys.sort();
        keys
    }

    pub fn grant_lease(&self, lease: WriteLease) {
        self.gatekeeper.lock().unwrap().grant_lease(lease);
    }

    pub fn human_preempt_channel(&self, channel_id: &str) -> u64 {
        let mut gk = self.gatekeeper.lock().unwrap();
        gk.human_preempt_channel(channel_id);
        gk.state_epoch()
    }

    pub async fn send_guarded(&self, req: &GuardedTxRequest) -> Result<usize, String> {
        let rt = {
            let map = self.channels.lock().unwrap();
            map.get(&req.channel_id).cloned()
        }
        .ok_or_else(|| format!("CHANNEL_NOT_OPEN: '{}'", req.channel_id))?;

        rt.send_guarded(req).await.map_err(|e| e.to_string())
    }

    pub fn propose_l0_change(
        &self,
        proposal_id: String,
        target_rule_id: String,
        proposed_rule: Option<SafetyRule>,
        rationale: String,
        evidence_refs: Vec<String>,
    ) -> Result<L0ChangeProposal, SafetyReject> {
        self.gatekeeper.lock().unwrap().propose_l0_change(
            proposal_id,
            target_rule_id,
            proposed_rule,
            rationale,
            evidence_refs,
        )
    }

    pub fn commit_l0_proposal(&self, approval: &HumanApproval) -> Result<u64, SafetyReject> {
        self.gatekeeper.lock().unwrap().commit_l0_proposal(approval)
    }

    pub fn upsert_l1_guard(&self, rule: SafetyRule) -> Result<u64, SafetyReject> {
        self.gatekeeper.lock().unwrap().upsert_l1_tighten_only(rule)
    }

    pub fn upsert_l2_sandbox_guard(&self, rule: SafetyRule) -> Result<u64, SafetyReject> {
        self.gatekeeper
            .lock()
            .unwrap()
            .upsert_l2_sandbox(rule, mono_now_ns())
    }

    pub fn delete_l2_sandbox_guard(&self, experiment_id: &str, rule_id: &str) -> bool {
        self.gatekeeper
            .lock()
            .unwrap()
            .delete_l2_sandbox(experiment_id, rule_id)
    }

    pub fn get_safety_state(&self) -> SafetyStateSummary {
        let now = mono_now_ns();
        let gk = self.gatekeeper.lock().unwrap();
        SafetyStateSummary {
            policy_version: gk.policy_version(),
            state_epoch: gk.state_epoch(),
            l0_rules: gk.list_l0_rules(),
            l1_rules: gk.list_l1_rules(),
            l2_rules: gk.list_l2_rules(now),
            pending_l0_proposals: gk.list_pending_l0_proposals(),
        }
    }

    pub fn freeze_blackbox_snapshot(&self, reason: String) -> BlackboxSnapshot {
        self.blackbox.lock().unwrap().freeze_snapshot(reason)
    }
}
