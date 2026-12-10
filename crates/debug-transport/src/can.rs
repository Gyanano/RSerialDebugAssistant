//! Message-oriented CAN / CAN-FD transport plugin.
//!
//! Preserves native CAN arbitration IDs, extended/FD/BRS flags, and DLC via `TransportMeta::Can`.
//! Includes a cross-platform virtual CAN (`vcan`) loopback implementation for deterministic CI/HIL
//! testing without requiring OS-specific kernel drivers.

use crate::{
    EndpointDescriptor, SplitTransport, TransportCapabilities, TransportFactory, TransportReader,
    TransportWriter,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use bytes::Bytes;
use chrono::Utc;
use debug_core::{mono_now_ns, ChannelId, Direction, TransportFrame, TransportMeta};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Deserialize)]
pub struct CanConfig {
    pub interface: String,
    #[serde(default = "default_bitrate")]
    pub bitrate: u32,
    #[serde(default)]
    pub fd_mode: bool,
    #[serde(default)]
    pub filter_ids: Vec<u32>,
}

fn default_bitrate() -> u32 {
    500_000
}

struct CanMessage {
    payload: Bytes,
    meta: TransportMeta,
}

pub struct VirtualCanReader {
    channel_id: ChannelId,
    seq: u64,
    filter_ids: Vec<u32>,
    rx: mpsc::UnboundedReceiver<CanMessage>,
}

#[async_trait]
impl TransportReader for VirtualCanReader {
    async fn read_frame(&mut self) -> Result<Option<TransportFrame>> {
        while let Some(msg) = self.rx.recv().await {
            if !self.filter_ids.is_empty() {
                if let TransportMeta::Can { id, .. } = msg.meta {
                    if !self.filter_ids.contains(&id) {
                        continue;
                    }
                }
            }
            self.seq += 1;
            return Ok(Some(TransportFrame {
                channel_id: self.channel_id.clone(),
                session: 1,
                seq: self.seq,
                dir: Direction::Rx,
                t_mono_ns: mono_now_ns(),
                t_wall: Utc::now(),
                payload: msg.payload,
                meta: msg.meta,
            }));
        }
        Ok(None)
    }
}

pub struct VirtualCanWriter {
    fd_mode: bool,
    tx: mpsc::UnboundedSender<CanMessage>,
}

#[async_trait]
impl TransportWriter for VirtualCanWriter {
    async fn write_frame(&mut self, payload: Bytes, meta: Option<TransportMeta>) -> Result<usize> {
        let max_len = if self.fd_mode { 64 } else { 8 };
        if payload.len() > max_len {
            return Err(anyhow!(
                "CAN payload length {} exceeds max {} bytes (fd_mode={})",
                payload.len(),
                max_len,
                self.fd_mode
            ));
        }
        let len = payload.len();
        let can_meta = match meta {
            Some(m @ TransportMeta::Can { .. }) => m,
            _ => TransportMeta::Can {
                id: 0x100,
                extended: false,
                is_fd: self.fd_mode,
                brs: self.fd_mode,
                dlc: len as u8,
            },
        };
        self.tx
            .send(CanMessage {
                payload,
                meta: can_meta,
            })
            .map_err(|_| anyhow!("Virtual CAN bus closed"))?;
        Ok(len)
    }

    async fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

pub struct CanTransportFactory;

#[async_trait]
impl TransportFactory for CanTransportFactory {
    fn kind(&self) -> &'static str {
        "can"
    }

    fn capabilities(&self) -> TransportCapabilities {
        TransportCapabilities {
            is_message_oriented: true,
            max_mtu: 64,
            supports_flow_signals: false,
        }
    }

    fn config_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "interface": { "type": "string", "default": "vcan0" },
                "bitrate": { "type": "integer", "default": 500000 },
                "fd_mode": { "type": "boolean", "default": false },
                "filter_ids": { "type": "array", "items": { "type": "integer" } }
            },
            "required": ["interface"]
        })
    }

    async fn discover(&self) -> Result<Vec<EndpointDescriptor>> {
        Ok(vec![EndpointDescriptor {
            channel_id: "can:vcan0".into(),
            transport_kind: "can".into(),
            display_name: "Virtual CAN Loopback (vcan0)".into(),
            description: Some("Cross-platform virtual CAN / CAN-FD loopback bus".into()),
            metadata: json!({ "interface": "vcan0", "fd_supported": true }),
        }])
    }

    async fn open(&self, channel_id: ChannelId, config: serde_json::Value) -> Result<SplitTransport> {
        let cfg: CanConfig = serde_json::from_value(config)?;
        if cfg.interface.trim().is_empty() {
            return Err(anyhow!("CAN interface must not be empty"));
        }
        if !cfg.interface.starts_with("vcan") {
            return Err(anyhow!(
                "Hardware CAN interface '{}' requires platform adapter; use 'vcan*' for virtual loopback",
                cfg.interface
            ));
        }

        let (tx, rx) = mpsc::unbounded_channel();
        Ok((
            Box::new(VirtualCanReader {
                channel_id,
                seq: 0,
                filter_ids: cfg.filter_ids,
                rx,
            }),
            Box::new(VirtualCanWriter {
                fd_mode: cfg.fd_mode,
                tx,
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn virtual_can_preserves_arbitration_id_and_enforces_mtu() {
        let factory = CanTransportFactory;
        let (mut reader, mut writer) = factory
            .open(
                "can:vcan0".into(),
                json!({ "interface": "vcan0", "fd_mode": false, "filter_ids": [0x201] }),
            )
            .await
            .unwrap();

        // Classic CAN rejects >8 bytes
        assert!(writer
            .write_frame(Bytes::from(vec![0u8; 9]), None)
            .await
            .is_err());

        // Filtered-out ID 0x100 is skipped; matching ID 0x201 is delivered
        writer
            .write_frame(
                Bytes::from_static(&[0xDE, 0xAD]),
                Some(TransportMeta::Can {
                    id: 0x100,
                    extended: false,
                    is_fd: false,
                    brs: false,
                    dlc: 2,
                }),
            )
            .await
            .unwrap();
        writer
            .write_frame(
                Bytes::from_static(&[0x01, 0x02, 0x03, 0x04]),
                Some(TransportMeta::Can {
                    id: 0x201,
                    extended: false,
                    is_fd: false,
                    brs: false,
                    dlc: 4,
                }),
            )
            .await
            .unwrap();

        let frame = reader.read_frame().await.unwrap().unwrap();
        assert_eq!(frame.payload, Bytes::from_static(&[0x01, 0x02, 0x03, 0x04]));
        assert!(matches!(
            frame.meta,
            TransportMeta::Can {
                id: 0x201,
                dlc: 4,
                ..
            }
        ));
    }
}
