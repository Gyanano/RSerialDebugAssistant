//! Message-oriented BLE GATT transport plugin.
//!
//! Preserves GATT Service UUID, Characteristic UUID, and RSSI via `TransportMeta::BleGatt`.
//! Includes a cross-platform virtual BLE GATT loopback (`vble:*`) for deterministic testing and
//! schema-driven UI/MCP integration.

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
pub struct BleGattConfig {
    pub device_id: String,
    pub service_uuid: String,
    pub notify_char_uuid: String,
    pub write_char_uuid: String,
    #[serde(default = "default_mtu")]
    pub mtu: usize,
}

fn default_mtu() -> usize {
    244
}

pub struct VirtualBleReader {
    channel_id: ChannelId,
    service_uuid: String,
    notify_char_uuid: String,
    seq: u64,
    rx: mpsc::UnboundedReceiver<Bytes>,
}

#[async_trait]
impl TransportReader for VirtualBleReader {
    async fn read_frame(&mut self) -> Result<Option<TransportFrame>> {
        let Some(payload) = self.rx.recv().await else {
            return Ok(None);
        };
        self.seq += 1;
        Ok(Some(TransportFrame {
            channel_id: self.channel_id.clone(),
            session: 1,
            seq: self.seq,
            dir: Direction::Rx,
            t_mono_ns: mono_now_ns(),
            t_wall: Utc::now(),
            payload,
            meta: TransportMeta::BleGatt {
                service_uuid: self.service_uuid.clone(),
                char_uuid: self.notify_char_uuid.clone(),
                rssi: Some(-52),
            },
        }))
    }
}

pub struct VirtualBleWriter {
    mtu: usize,
    tx: mpsc::UnboundedSender<Bytes>,
}

#[async_trait]
impl TransportWriter for VirtualBleWriter {
    async fn write_frame(&mut self, payload: Bytes, _meta: Option<TransportMeta>) -> Result<usize> {
        if payload.len() > self.mtu {
            return Err(anyhow!(
                "BLE GATT payload {} bytes exceeds negotiated MTU {}",
                payload.len(),
                self.mtu
            ));
        }
        let len = payload.len();
        self.tx
            .send(payload)
            .map_err(|_| anyhow!("Virtual BLE GATT peripheral disconnected"))?;
        Ok(len)
    }

    async fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

pub struct BleGattTransportFactory;

#[async_trait]
impl TransportFactory for BleGattTransportFactory {
    fn kind(&self) -> &'static str {
        "ble"
    }

    fn capabilities(&self) -> TransportCapabilities {
        TransportCapabilities {
            is_message_oriented: true,
            max_mtu: 512,
            supports_flow_signals: false,
        }
    }

    fn config_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "device_id": { "type": "string", "default": "vble:nus-sim" },
                "service_uuid": { "type": "string", "default": "6E400001-B5A3-F393-E0A9-E50E24DCCA9E" },
                "notify_char_uuid": { "type": "string", "default": "6E400003-B5A3-F393-E0A9-E50E24DCCA9E" },
                "write_char_uuid": { "type": "string", "default": "6E400002-B5A3-F393-E0A9-E50E24DCCA9E" },
                "mtu": { "type": "integer", "default": 244, "minimum": 20, "maximum": 512 }
            },
            "required": ["device_id", "service_uuid", "notify_char_uuid", "write_char_uuid"]
        })
    }

    async fn discover(&self) -> Result<Vec<EndpointDescriptor>> {
        Ok(vec![EndpointDescriptor {
            channel_id: "ble:vble:nus-sim".into(),
            transport_kind: "ble".into(),
            display_name: "Virtual BLE NUS Peripheral".into(),
            description: Some("Nordic UART Service virtual GATT loopback".into()),
            metadata: json!({ "service_uuid": "6E400001-B5A3-F393-E0A9-E50E24DCCA9E" }),
        }])
    }

    async fn open(&self, channel_id: ChannelId, config: serde_json::Value) -> Result<SplitTransport> {
        let cfg: BleGattConfig = serde_json::from_value(config)?;
        if !cfg.device_id.starts_with("vble:") {
            return Err(anyhow!(
                "Physical BLE device '{}' requires OS Bluetooth adapter; use 'vble:*' for virtual GATT loopback",
                cfg.device_id
            ));
        }
        let mtu = cfg.mtu.clamp(20, 512);
        let (tx, rx) = mpsc::unbounded_channel();
        Ok((
            Box::new(VirtualBleReader {
                channel_id,
                service_uuid: cfg.service_uuid,
                notify_char_uuid: cfg.notify_char_uuid,
                seq: 0,
                rx,
            }),
            Box::new(VirtualBleWriter { mtu, tx }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn virtual_ble_gatt_roundtrip_and_mtu_check() {
        let factory = BleGattTransportFactory;
        let (mut reader, mut writer) = factory
            .open(
                "ble:vble:nus-sim".into(),
                json!({
                    "device_id": "vble:nus-sim",
                    "service_uuid": "6E400001-B5A3-F393-E0A9-E50E24DCCA9E",
                    "notify_char_uuid": "6E400003-B5A3-F393-E0A9-E50E24DCCA9E",
                    "write_char_uuid": "6E400002-B5A3-F393-E0A9-E50E24DCCA9E",
                    "mtu": 20
                }),
            )
            .await
            .unwrap();

        assert!(writer
            .write_frame(Bytes::from(vec![0xAA; 25]), None)
            .await
            .is_err());

        writer
            .write_frame(Bytes::from_static(b"BLE_OK"), None)
            .await
            .unwrap();
        let frame = reader.read_frame().await.unwrap().unwrap();
        assert_eq!(frame.payload, Bytes::from_static(b"BLE_OK"));
        assert!(matches!(
            frame.meta,
            TransportMeta::BleGatt {
                rssi: Some(-52),
                ..
            }
        ));
    }
}
