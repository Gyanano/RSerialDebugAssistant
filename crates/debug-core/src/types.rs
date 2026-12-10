use bytes::Bytes;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

/// Unique logical channel identifier, e.g. `"uart:/dev/cu.usbserial-140"` or `"can:can0"`.
pub type ChannelId = String;
pub type SessionId = u64;
pub type Seq = u64;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Tx,
    Rx,
}

/// Media-native metadata preserved alongside raw payload bytes.
/// Avoids flattening message-oriented transports (CAN, BLE GATT, UDP) into raw byte streams.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TransportMeta {
    Uart {
        baud_rate: u32,
    },
    Tcp {
        peer_addr: SocketAddr,
    },
    Udp {
        peer_addr: SocketAddr,
    },
    BleGatt {
        service_uuid: String,
        char_uuid: String,
        rssi: Option<i8>,
    },
    Can {
        id: u32,
        extended: bool,
        is_fd: bool,
        brs: bool,
        dlc: u8,
    },
    MockReplay {
        source: String,
    },
}

/// Canonical zero-copy bus envelope produced by any transport and fanned out to all sinks.
#[derive(Debug, Clone)]
pub struct TransportFrame {
    pub channel_id: ChannelId,
    pub session: SessionId,
    pub seq: Seq,
    pub dir: Direction,
    pub t_mono_ns: u64,
    pub t_wall: DateTime<Utc>,
    pub payload: Bytes,
    pub meta: TransportMeta,
}

/// Strongly typed value extracted by a protocol `Codec` from a `TransportFrame`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum SignalValue {
    Float(f64),
    Int(i64),
    Bool(bool),
    Text(String),
}

impl SignalValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(v) => Some(*v),
            Self::Int(v) => Some(*v as f64),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Self::Text(_) => None,
        }
    }
}

/// Decoded telemetry signal sample stamped with the originating frame's monotonic clock.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SignalSample {
    pub channel_id: ChannelId,
    pub signal: String,
    pub value: SignalValue,
    pub unit: Option<String>,
    pub t_mono_ns: u64,
    pub seq: Seq,
}

/// Schema entry registered by an active `Codec` so `debug-safety` can reject hallucinated signal names.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SignalDescriptor {
    pub name: String,
    pub unit: Option<String>,
    pub description: Option<String>,
}
