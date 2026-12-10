//! Deterministic in-memory mock transport for unit testing, CI HIL, and offline replay.

use crate::{EndpointDescriptor, SplitTransport, TransportCapabilities, TransportFactory, TransportReader, TransportWriter};
use anyhow::Result;
use async_trait::async_trait;
use bytes::Bytes;
use chrono::Utc;
use debug_core::{mono_now_ns, ChannelId, Direction, TransportFrame, TransportMeta};
use serde_json::json;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub struct MockTransportReader {
    channel_id: ChannelId,
    source: String,
    seq: u64,
    rx_queue: VecDeque<Bytes>,
}

#[async_trait]
impl TransportReader for MockTransportReader {
    async fn read_frame(&mut self) -> Result<Option<TransportFrame>> {
        let Some(payload) = self.rx_queue.pop_front() else {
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
            meta: TransportMeta::MockReplay {
                source: self.source.clone(),
            },
        }))
    }
}

pub struct MockTransportWriter {
    pub tx_log: Arc<Mutex<Vec<Bytes>>>,
}

#[async_trait]
impl TransportWriter for MockTransportWriter {
    async fn write_frame(&mut self, payload: Bytes, _meta: Option<TransportMeta>) -> Result<usize> {
        let len = payload.len();
        self.tx_log.lock().unwrap().push(payload);
        Ok(len)
    }

    async fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

pub struct MockTransportFactory {
    scripted_rx: Vec<Bytes>,
    pub captured_tx: Arc<Mutex<Vec<Bytes>>>,
}

impl MockTransportFactory {
    pub fn new(scripted_rx: Vec<Bytes>) -> Self {
        Self {
            scripted_rx,
            captured_tx: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

#[async_trait]
impl TransportFactory for MockTransportFactory {
    fn kind(&self) -> &'static str {
        "mock"
    }

    fn capabilities(&self) -> TransportCapabilities {
        TransportCapabilities {
            is_message_oriented: true,
            max_mtu: 64 * 1024,
            supports_flow_signals: false,
        }
    }

    fn config_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "properties": {
                "source": { "type": "string", "default": "scripted" }
            }
        })
    }

    async fn discover(&self) -> Result<Vec<EndpointDescriptor>> {
        Ok(vec![EndpointDescriptor {
            channel_id: "mock:loopback0".into(),
            transport_kind: "mock".into(),
            display_name: "Mock Replay Channel".into(),
            description: Some("Deterministic in-memory channel for CI and replay".into()),
            metadata: json!({}),
        }])
    }

    async fn open(&self, channel_id: ChannelId, config: serde_json::Value) -> Result<SplitTransport> {
        let source = config
            .get("source")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("scripted")
            .to_string();
        let reader = MockTransportReader {
            channel_id,
            source,
            seq: 0,
            rx_queue: VecDeque::from(self.scripted_rx.clone()),
        };
        let writer = MockTransportWriter {
            tx_log: Arc::clone(&self.captured_tx),
        };
        Ok((Box::new(reader), Box::new(writer)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TransportRegistry;

    #[tokio::test]
    async fn registry_opens_split_mock_transport_and_separates_rx_tx() {
        let factory = Arc::new(MockTransportFactory::new(vec![
            Bytes::from_static(b"BOOT OK\r\n"),
            Bytes::from_static(b"TEMP=42.5\r\n"),
        ]));
        let tx_spy = Arc::clone(&factory.captured_tx);

        let registry = TransportRegistry::new();
        registry.register(factory);
        assert_eq!(registry.list_kinds(), vec!["mock"]);

        let (mut reader, mut writer) = registry
            .open("mock", "mock:bench0".into(), json!({}))
            .await
            .unwrap();

        let f1 = reader.read_frame().await.unwrap().unwrap();
        assert_eq!(f1.payload, Bytes::from_static(b"BOOT OK\r\n"));
        assert_eq!(f1.seq, 1);

        writer
            .write_frame(Bytes::from_static(b"STOP\r\n"), None)
            .await
            .unwrap();
        assert_eq!(tx_spy.lock().unwrap().len(), 1);
        assert_eq!(tx_spy.lock().unwrap()[0], Bytes::from_static(b"STOP\r\n"));
    }
}
