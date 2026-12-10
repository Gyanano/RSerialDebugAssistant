//! Media-agnostic transport abstraction supporting both byte-stream (UART, TCP)
//! and message-oriented (CAN, UDP, BLE GATT) links via split reader/writer tasks.

pub mod ble;
pub mod can;
pub mod mock;
pub mod tcp;
pub mod uart;
pub mod udp;

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use bytes::Bytes;
use debug_core::{ChannelId, TransportFrame, TransportMeta};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EndpointDescriptor {
    pub channel_id: ChannelId,
    pub transport_kind: String,
    pub display_name: String,
    pub description: Option<String>,
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct TransportCapabilities {
    /// `false` for continuous byte streams (UART/TCP); `true` for framed packets (CAN/UDP/BLE).
    pub is_message_oriented: bool,
    pub max_mtu: usize,
    pub supports_flow_signals: bool,
}

#[async_trait]
pub trait TransportReader: Send + 'static {
    /// Read the next chunk or packet from the underlying medium.
    /// Returns `Ok(None)` on graceful EOF / disconnect.
    async fn read_frame(&mut self) -> Result<Option<TransportFrame>>;
}

#[async_trait]
pub trait TransportWriter: Send + 'static {
    async fn write_frame(&mut self, payload: Bytes, meta: Option<TransportMeta>) -> Result<usize>;
    async fn flush(&mut self) -> Result<()>;
}

pub type SplitTransport = (Box<dyn TransportReader>, Box<dyn TransportWriter>);

/// Plugin contract implemented once per physical/logical medium (UART, WiFi TCP/UDP, BLE, CAN, Mock).
#[async_trait]
pub trait TransportFactory: Send + Sync + 'static {
    fn kind(&self) -> &'static str;
    fn capabilities(&self) -> TransportCapabilities;
    /// Declarative JSON Schema used by GUI forms and MCP AI Agents to configure this transport.
    fn config_schema(&self) -> serde_json::Value;
    async fn discover(&self) -> Result<Vec<EndpointDescriptor>>;
    async fn open(&self, channel_id: ChannelId, config: serde_json::Value) -> Result<SplitTransport>;
}

/// Thread-safe registry of installed transport plugins.
#[derive(Default)]
pub struct TransportRegistry {
    factories: RwLock<HashMap<String, Arc<dyn TransportFactory>>>,
}

impl TransportRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a registry pre-loaded with all built-in transports (`uart`, `tcp`, `udp`, `can`, `ble`).
    pub fn with_builtins() -> Self {
        let reg = Self::new();
        reg.register(Arc::new(uart::UartTransportFactory));
        reg.register(Arc::new(tcp::TcpTransportFactory));
        reg.register(Arc::new(udp::UdpTransportFactory));
        reg.register(Arc::new(can::CanTransportFactory));
        reg.register(Arc::new(ble::BleGattTransportFactory));
        reg
    }

    pub fn register(&self, factory: Arc<dyn TransportFactory>) {
        self.factories
            .write()
            .unwrap()
            .insert(factory.kind().to_string(), factory);
    }

    pub fn get(&self, kind: &str) -> Option<Arc<dyn TransportFactory>> {
        self.factories.read().unwrap().get(kind).cloned()
    }

    pub fn list_kinds(&self) -> Vec<String> {
        let mut kinds: Vec<String> = self.factories.read().unwrap().keys().cloned().collect();
        kinds.sort();
        kinds
    }

    pub async fn open(
        &self,
        kind: &str,
        channel_id: ChannelId,
        config: serde_json::Value,
    ) -> Result<SplitTransport> {
        let factory = self
            .get(kind)
            .ok_or_else(|| anyhow!("Unsupported transport kind: {}", kind))?;
        factory.open(channel_id, config).await
    }
}
