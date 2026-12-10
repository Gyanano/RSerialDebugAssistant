//! End-to-end `ChannelRuntime` connecting Transport -> Framer -> EventBus/Blackbox -> Codec ->
//! L0/L1/L2 `SafetyGatekeeper` (<1ms E-Stop reflex) -> L1 `EdgeTriggerEngine` (WakeupDigest).

use crate::trigger::{EdgeTriggerEngine, WakeupDigest};
use anyhow::Result;
use bytes::Bytes;
use debug_core::{mono_now_ns, ChannelId, Direction, EventBus, TransportMeta};
use debug_pipeline::{BlackboxRingSink, BlackboxSnapshot, Codec, FrameSink, Framer};
use debug_safety::{EStopEvent, EmergencyAction, GuardedTxRequest, SafetyGatekeeper, SafetyReject};
use debug_transport::{TransportReader, TransportWriter};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, Mutex as AsyncMutex};
use tokio::task::JoinHandle;

#[derive(Debug, Clone)]
pub struct RuntimeEStopRecord {
    pub event: EStopEvent,
    pub snapshot: BlackboxSnapshot,
}

pub struct ChannelRuntime {
    channel_id: ChannelId,
    bus: Arc<EventBus>,
    writer: Arc<AsyncMutex<Box<dyn TransportWriter>>>,
    gatekeeper: Arc<Mutex<SafetyGatekeeper>>,
    blackbox: Arc<Mutex<BlackboxRingSink>>,
    default_tx_meta: TransportMeta,
    rx_task: JoinHandle<()>,
}

impl ChannelRuntime {
    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        channel_id: ChannelId,
        mut reader: Box<dyn TransportReader>,
        writer: Box<dyn TransportWriter>,
        mut framer: Box<dyn Framer>,
        codec: Option<Arc<dyn Codec>>,
        bus: Arc<EventBus>,
        gatekeeper: Arc<Mutex<SafetyGatekeeper>>,
        trigger_engine: Arc<Mutex<EdgeTriggerEngine>>,
        blackbox: Arc<Mutex<BlackboxRingSink>>,
        default_tx_meta: TransportMeta,
    ) -> (
        Self,
        mpsc::UnboundedReceiver<RuntimeEStopRecord>,
        mpsc::UnboundedReceiver<WakeupDigest>,
    ) {
        bus.start_session(&channel_id);

        let writer = Arc::new(AsyncMutex::new(writer));
        let (estop_tx, estop_rx) = mpsc::unbounded_channel();
        let (wakeup_tx, wakeup_rx) = mpsc::unbounded_channel();

        let rx_channel_id = channel_id.clone();
        let rx_bus = Arc::clone(&bus);
        let rx_writer = Arc::clone(&writer);
        let rx_gatekeeper = Arc::clone(&gatekeeper);
        let rx_trigger = Arc::clone(&trigger_engine);
        let rx_blackbox = Arc::clone(&blackbox);
        let rx_tx_meta = default_tx_meta.clone();

        let rx_task = tokio::spawn(async move {
            while let Ok(Some(raw_chunk)) = reader.read_frame().await {
                let framed_payloads = framer.feed(&raw_chunk.payload, std::time::Instant::now());
                for payload in framed_payloads {
                    let frame = rx_bus.alloc_frame(
                        &rx_channel_id,
                        Direction::Rx,
                        payload,
                        raw_chunk.meta.clone(),
                    );
                    rx_bus.publish(&frame);

                    {
                        let mut bb = rx_blackbox.lock().unwrap();
                        let _ = bb.write_frame(&frame);
                    }

                    if let Some(ref c) = codec {
                        if let Ok(samples) = c.decode(&frame) {
                            let now = mono_now_ns();
                            for sample in &samples {
                                // 1. L0/L1/L2 Strict AND Deterministic Reflex (<1ms path)
                                let estop = {
                                    let mut gk = rx_gatekeeper.lock().unwrap();
                                    gk.evaluate_rx_signal(sample, now)
                                };

                                if let Some(ev) = estop {
                                    // Inject deterministic E-Stop payload immediately if configured
                                    if let EmergencyAction::FreezeAndInjectFrame {
                                        ref payload,
                                        ..
                                    } = ev.action
                                    {
                                        let bytes = Bytes::copy_from_slice(payload);
                                        {
                                            let mut w = rx_writer.lock().await;
                                            let _ = w
                                                .write_frame(bytes.clone(), Some(rx_tx_meta.clone()))
                                                .await;
                                            let _ = w.flush().await;
                                        }
                                        let tx_frame = rx_bus.alloc_frame(
                                            &rx_channel_id,
                                            Direction::Tx,
                                            bytes,
                                            rx_tx_meta.clone(),
                                        );
                                        rx_bus.publish(&tx_frame);
                                        let mut bb = rx_blackbox.lock().unwrap();
                                        let _ = bb.write_frame(&tx_frame);
                                    }

                                    let snapshot = {
                                        let bb = rx_blackbox.lock().unwrap();
                                        bb.freeze_snapshot(format!(
                                            "E-Stop rule '{}' ({:?}) on {}={}",
                                            ev.rule_id, ev.layer, ev.signal, ev.observed_value
                                        ))
                                    };
                                    let _ = estop_tx.send(RuntimeEStopRecord {
                                        event: ev,
                                        snapshot,
                                    });
                                }

                                // 2. L1 Edge Trigger -> WakeupDigest for L2 Agent
                                let digest = {
                                    let mut trig = rx_trigger.lock().unwrap();
                                    trig.evaluate(sample, now)
                                };
                                if let Some(d) = digest {
                                    let _ = wakeup_tx.send(d);
                                }
                            }
                        }
                    }
                }
            }
        });

        (
            Self {
                channel_id,
                bus,
                writer,
                gatekeeper,
                blackbox,
                default_tx_meta,
                rx_task,
            },
            estop_rx,
            wakeup_rx,
        )
    }

    /// Agent/script guarded TX: requires valid WriteLease, fresh `state_epoch`, matching
    /// `policy_version`, and passing L0 ∧ L1 ∧ L2 TX firewall.
    pub async fn send_guarded(&self, req: &GuardedTxRequest) -> Result<usize, SafetyReject> {
        let now = mono_now_ns();
        {
            let mut gk = self.gatekeeper.lock().unwrap();
            gk.validate_tx(req, now)?;
        }

        let payload = Bytes::copy_from_slice(&req.payload);
        let written = {
            let mut w = self.writer.lock().await;
            let n = w
                .write_frame(payload.clone(), Some(self.default_tx_meta.clone()))
                .await
                .map_err(|e| SafetyReject::FirewallBlocked(format!("Transport write error: {e}")))?;
            let _ = w.flush().await;
            n
        };

        let tx_frame = self.bus.alloc_frame(
            &self.channel_id,
            Direction::Tx,
            payload,
            self.default_tx_meta.clone(),
        );
        self.bus.publish(&tx_frame);
        {
            let mut bb = self.blackbox.lock().unwrap();
            let _ = bb.write_frame(&tx_frame);
        }

        Ok(written)
    }

    /// Human operator override: immediately preempts any Agent lease, bumps `state_epoch`, and sends.
    pub async fn send_human_override(&self, payload: Bytes) -> Result<usize> {
        {
            let mut gk = self.gatekeeper.lock().unwrap();
            gk.human_preempt_channel(&self.channel_id);
        }

        let written = {
            let mut w = self.writer.lock().await;
            let n = w
                .write_frame(payload.clone(), Some(self.default_tx_meta.clone()))
                .await?;
            w.flush().await?;
            n
        };

        let tx_frame = self.bus.alloc_frame(
            &self.channel_id,
            Direction::Tx,
            payload,
            self.default_tx_meta.clone(),
        );
        self.bus.publish(&tx_frame);
        {
            let mut bb = self.blackbox.lock().unwrap();
            let _ = bb.write_frame(&tx_frame);
        }

        Ok(written)
    }

    pub fn abort(&self) {
        self.rx_task.abort();
    }
}

impl Drop for ChannelRuntime {
    fn drop(&mut self) {
        self.rx_task.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trigger::{TriggerCondition, TriggerRule, TriggerSeverity, WakeupBudget};
    use debug_core::SignalDescriptor;
    use debug_pipeline::{
        FrameDelimiter, FrameSegmentationConfig, FrameSegmentationMode, FrameSegmenter,
        JsonLinesCodec, SymbolTable,
    };
    use debug_safety::{GuardPredicate, PolicyLayer, SafetyRule, WriteLease};
    use debug_transport::TransportRegistry;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn end_to_end_tcp_reflex_estop_freezes_blackbox_and_revokes_lease() {
        // 1. Spin up a real localhost TCP server simulating an embedded MCU telemetry stream
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let mcu_task = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            // Send normal telemetry
            sock.write_all(b"{\"motor.temp\": 65.0}\n").await.unwrap();

            // Wait for Agent's authorized command ("SET_RPM 1200\n")
            let mut cmd_buf = [0u8; 64];
            let n = sock.read(&mut cmd_buf).await.unwrap();
            let first_cmd = String::from_utf8_lossy(&cmd_buf[..n]).to_string();

            // Now simulate thermal runaway exceeding L0 90C hard cap
            sock.write_all(b"{\"motor.temp\": 96.4}\n").await.unwrap();

            // Expect immediate deterministic E-Stop injection ("ESTOP\n") from ChannelRuntime
            let mut estop_buf = [0u8; 64];
            let m = sock.read(&mut estop_buf).await.unwrap();
            let estop_cmd = String::from_utf8_lossy(&estop_buf[..m]).to_string();
            (first_cmd, estop_cmd)
        });

        // 2. Open TCP transport via built-in TransportRegistry
        let reg = TransportRegistry::with_builtins();
        let channel_id = format!("tcp:{}", addr);
        let (reader, writer) = reg
            .open(
                "tcp",
                channel_id.clone(),
                serde_json::json!({ "host": addr.ip().to_string(), "port": addr.port() }),
            )
            .await
            .unwrap();

        // 3. Configure Framing (LF delimiter), Codec (JSONL), SafetyGatekeeper (L0), and L1 Trigger
        let framer = Box::new(FrameSegmenter::new(
            FrameSegmentationConfig {
                mode: FrameSegmentationMode::Combined,
                delimiter: FrameDelimiter::LF,
                ..Default::default()
            },
            std::time::Instant::now(),
        ));

        let sig_desc = SignalDescriptor {
            name: "motor.temp".into(),
            unit: Some("C".into()),
            description: Some("Stator temperature".into()),
        };
        let mut symbols = SymbolTable::new();
        symbols.register(sig_desc.clone());
        let codec: Arc<dyn Codec> = Arc::new(JsonLinesCodec::new(vec![sig_desc]));

        let l0_rule = SafetyRule {
            id: "l0_temp_redline".into(),
            layer: PolicyLayer::L0Constitution,
            predicate: GuardPredicate::MaxThreshold {
                signal: "motor.temp".into(),
                limit: 90.0,
                debounce_ms: 0,
            },
            on_trigger: EmergencyAction::FreezeAndInjectFrame {
                channel_id: channel_id.clone(),
                payload: b"ESTOP\n".to_vec(),
                reason: "Motor over-temperature > 90C".into(),
            },
            experiment_id: None,
            shadow_until_mono_ns: None,
            expires_at_mono_ns: None,
        };

        let gatekeeper = Arc::new(Mutex::new(
            SafetyGatekeeper::try_new(vec![l0_rule], symbols).unwrap(),
        ));
        {
            let mut gk = gatekeeper.lock().unwrap();
            gk.grant_lease(WriteLease {
                token: "agent-lease-1".into(),
                holder: "ai-tuner".into(),
                channel_id: channel_id.clone(),
                expires_at_mono_ns: mono_now_ns() + 60_000_000_000,
            });
        }

        let mut trig = EdgeTriggerEngine::new(WakeupBudget::default());
        trig.add_rule(TriggerRule {
            id: "warn_temp".into(),
            signal: "motor.temp".into(),
            condition: TriggerCondition::GreaterThan(90.0),
            debounce_hits: 1,
            cooldown_ms: 100,
            severity: TriggerSeverity::Critical,
        });

        let bus = Arc::new(EventBus::new());
        let blackbox = Arc::new(Mutex::new(BlackboxRingSink::new(64, 64 * 1024)));

        let (runtime, mut estop_rx, mut wakeup_rx) = ChannelRuntime::spawn(
            channel_id.clone(),
            reader,
            writer,
            framer,
            Some(codec),
            Arc::clone(&bus),
            Arc::clone(&gatekeeper),
            Arc::new(Mutex::new(trig)),
            Arc::clone(&blackbox),
            TransportMeta::Tcp { peer_addr: addr },
        );

        // 4. Agent sends an authorized command under valid lease & epoch
        let (epoch, pver) = {
            let gk = gatekeeper.lock().unwrap();
            (gk.state_epoch(), gk.policy_version())
        };
        let req = GuardedTxRequest {
            channel_id: channel_id.clone(),
            lease_token: "agent-lease-1".into(),
            expected_state_epoch: epoch,
            expected_policy_version: pver,
            payload: b"SET_RPM 1200\n".to_vec(),
        };
        runtime.send_guarded(&req).await.unwrap();

        // 5. Wait for E-Stop event and L1 WakeupDigest triggered by 96.4C telemetry
        let estop_rec = tokio::time::timeout(std::time::Duration::from_secs(3), estop_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(estop_rec.event.rule_id, "l0_temp_redline");
        assert!(estop_rec.snapshot.frames.len() >= 3);

        let digest = tokio::time::timeout(std::time::Duration::from_secs(3), wakeup_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(digest.rule_id, "warn_temp");

        // 6. Verify MCU received both the initial command and the automatic E-Stop frame
        let (first_cmd, estop_cmd) = mcu_task.await.unwrap();
        assert_eq!(first_cmd, "SET_RPM 1200\n");
        assert_eq!(estop_cmd, "ESTOP\n");

        // 7. Verify Agent's old lease/epoch is now rejected after E-Stop
        let err = runtime.send_guarded(&req).await.unwrap_err();
        assert!(matches!(err, SafetyReject::StaleStateEpoch { .. }));
    }
}
