//! Cross-platform UART / Serial transport plugin powered by `serialport`.
//!
//! Preserves macOS `/dev/cu.*` vs `/dev/tty.*` deduplication, system virtual port filtering,
//! and USB-first ordering from legacy `src-tauri/src/serial_manager.rs`, while decoupling
//! TX and RX onto independent async handles so writes never stall reads or control queries.

use crate::{
    EndpointDescriptor, SplitTransport, TransportCapabilities, TransportFactory, TransportReader,
    TransportWriter,
};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use bytes::Bytes;
use chrono::Utc;
use debug_core::{mono_now_ns, ChannelId, Direction, TransportFrame, TransportMeta};
use serde::{Deserialize, Serialize};
use serde_json::json;
use serialport::{SerialPort, SerialPortType};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UartConfig {
    pub port_name: String,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub parity: String,
    pub stop_bits: u8,
    pub flow_control: String,
    pub read_timeout_ms: u64,
    pub write_timeout_ms: u64,
}

impl Default for UartConfig {
    fn default() -> Self {
        Self {
            port_name: String::new(),
            baud_rate: 115200,
            data_bits: 8,
            parity: "none".into(),
            stop_bits: 1,
            flow_control: "none".into(),
            read_timeout_ms: 50,
            write_timeout_ms: 1000,
        }
    }
}

pub struct UartTransportReader {
    channel_id: ChannelId,
    baud_rate: u32,
    seq: u64,
    port: Arc<Mutex<Box<dyn SerialPort>>>,
}

#[async_trait]
impl TransportReader for UartTransportReader {
    async fn read_frame(&mut self) -> Result<Option<TransportFrame>> {
        let port = Arc::clone(&self.port);
        let chunk = tokio::task::spawn_blocking(move || {
            let mut guard = port.lock().unwrap();
            let mut buf = [0u8; 2048];
            match guard.read(&mut buf) {
                Ok(n) if n > 0 => Ok(Some(Bytes::copy_from_slice(&buf[..n]))),
                Ok(_) => Ok(None),
                Err(ref e) if e.kind() == std::io::ErrorKind::TimedOut => Ok(Some(Bytes::new())),
                Err(e) => Err(anyhow!("UART read error: {}", e)),
            }
        })
        .await??;

        let Some(payload) = chunk else {
            return Ok(None);
        };
        if payload.is_empty() {
            return Ok(Some(TransportFrame {
                channel_id: self.channel_id.clone(),
                session: 1,
                seq: self.seq,
                dir: Direction::Rx,
                t_mono_ns: mono_now_ns(),
                t_wall: Utc::now(),
                payload,
                meta: TransportMeta::Uart {
                    baud_rate: self.baud_rate,
                },
            }));
        }

        self.seq += 1;
        Ok(Some(TransportFrame {
            channel_id: self.channel_id.clone(),
            session: 1,
            seq: self.seq,
            dir: Direction::Rx,
            t_mono_ns: mono_now_ns(),
            t_wall: Utc::now(),
            payload,
            meta: TransportMeta::Uart {
                baud_rate: self.baud_rate,
            },
        }))
    }
}

pub struct UartTransportWriter {
    port: Arc<Mutex<Box<dyn SerialPort>>>,
}

#[async_trait]
impl TransportWriter for UartTransportWriter {
    async fn write_frame(&mut self, payload: Bytes, _meta: Option<TransportMeta>) -> Result<usize> {
        let port = Arc::clone(&self.port);
        let len = payload.len();
        tokio::task::spawn_blocking(move || {
            let mut guard = port.lock().unwrap();
            guard.write_all(&payload)?;
            Ok::<usize, anyhow::Error>(len)
        })
        .await?
    }

    async fn flush(&mut self) -> Result<()> {
        let port = Arc::clone(&self.port);
        tokio::task::spawn_blocking(move || {
            let mut guard = port.lock().unwrap();
            guard.flush()?;
            Ok::<(), anyhow::Error>(())
        })
        .await?
    }
}

pub struct UartTransportFactory;

#[async_trait]
impl TransportFactory for UartTransportFactory {
    fn kind(&self) -> &'static str {
        "uart"
    }

    fn capabilities(&self) -> TransportCapabilities {
        TransportCapabilities {
            is_message_oriented: false,
            max_mtu: 64 * 1024,
            supports_flow_signals: true,
        }
    }

    fn config_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "required": ["port_name"],
            "properties": {
                "port_name": { "type": "string" },
                "baud_rate": { "type": "integer", "default": 115200 },
                "data_bits": { "type": "integer", "enum": [5, 6, 7, 8], "default": 8 },
                "parity": { "type": "string", "enum": ["none", "odd", "even"], "default": "none" },
                "stop_bits": { "type": "integer", "enum": [1, 2], "default": 1 },
                "flow_control": { "type": "string", "enum": ["none", "software", "hardware"], "default": "none" },
                "read_timeout_ms": { "type": "integer", "default": 50 },
                "write_timeout_ms": { "type": "integer", "default": 1000 }
            }
        })
    }

    async fn discover(&self) -> Result<Vec<EndpointDescriptor>> {
        let ports = tokio::task::spawn_blocking(serialport::available_ports).await??;
        let raw: Vec<EndpointDescriptor> = ports
            .into_iter()
            .map(|p| {
                let (port_type, description, vid, pid) = match &p.port_type {
                    SerialPortType::UsbPort(u) => (
                        "USB",
                        u.product.clone(),
                        Some(u.vid),
                        Some(u.pid),
                    ),
                    SerialPortType::BluetoothPort => ("Bluetooth", None, None, None),
                    SerialPortType::PciPort => ("PCI", None, None, None),
                    SerialPortType::Unknown => ("Unknown", None, None, None),
                };
                EndpointDescriptor {
                    channel_id: format!("uart:{}", p.port_name),
                    transport_kind: "uart".into(),
                    display_name: p.port_name,
                    description,
                    metadata: json!({
                        "port_type": port_type,
                        "vid": vid,
                        "pid": pid,
                    }),
                }
            })
            .collect();
        Ok(sanitize_uart_endpoints(raw))
    }

    async fn open(&self, channel_id: ChannelId, config: serde_json::Value) -> Result<SplitTransport> {
        let mut cfg: UartConfig = serde_json::from_value(config)?;
        if cfg.port_name.is_empty() {
            cfg.port_name = channel_id
                .strip_prefix("uart:")
                .unwrap_or(&channel_id)
                .to_string();
        }
        let baud_rate = cfg.baud_rate;

        let (read_port, write_port) = tokio::task::spawn_blocking(move || {
            let data_bits = match cfg.data_bits {
                5 => serialport::DataBits::Five,
                6 => serialport::DataBits::Six,
                7 => serialport::DataBits::Seven,
                _ => serialport::DataBits::Eight,
            };
            let parity = match cfg.parity.to_ascii_lowercase().as_str() {
                "odd" => serialport::Parity::Odd,
                "even" => serialport::Parity::Even,
                _ => serialport::Parity::None,
            };
            let stop_bits = match cfg.stop_bits {
                2 => serialport::StopBits::Two,
                _ => serialport::StopBits::One,
            };
            let flow_control = match cfg.flow_control.to_ascii_lowercase().as_str() {
                "software" => serialport::FlowControl::Software,
                "hardware" => serialport::FlowControl::Hardware,
                _ => serialport::FlowControl::None,
            };

            #[allow(unused_mut)]
            let mut write_port = serialport::new(&cfg.port_name, cfg.baud_rate)
                .data_bits(data_bits)
                .parity(parity)
                .stop_bits(stop_bits)
                .flow_control(flow_control)
                .timeout(Duration::from_millis(cfg.read_timeout_ms))
                .open()?;
            let read_port = write_port.try_clone()?;

            #[cfg(unix)]
            let _ = write_port.set_timeout(Duration::from_millis(cfg.write_timeout_ms));

            Ok::<(Box<dyn SerialPort>, Box<dyn SerialPort>), anyhow::Error>((read_port, write_port))
        })
        .await??;

        let reader = UartTransportReader {
            channel_id,
            baud_rate,
            seq: 0,
            port: Arc::new(Mutex::new(read_port)),
        };
        let writer = UartTransportWriter {
            port: Arc::new(Mutex::new(write_port)),
        };
        Ok((Box::new(reader), Box::new(writer)))
    }
}

/// Deduplicates macOS `/dev/cu.*` & `/dev/tty.*` pairs, hides virtual console ports,
/// and prioritizes USB serial adapters first.
pub fn sanitize_uart_endpoints(endpoints: Vec<EndpointDescriptor>) -> Vec<EndpointDescriptor> {
    const HIDDEN: &[&str] = &["debug-console", "Bluetooth-Incoming-Port"];
    let cu_suffixes: HashSet<String> = endpoints
        .iter()
        .filter_map(|e| e.display_name.strip_prefix("/dev/cu.").map(str::to_string))
        .collect();

    let mut filtered: Vec<EndpointDescriptor> = endpoints
        .into_iter()
        .filter(|e| match e.display_name.strip_prefix("/dev/tty.") {
            Some(suffix) => !cu_suffixes.contains(suffix),
            None => true,
        })
        .filter(|e| {
            !HIDDEN.iter().any(|suffix| {
                e.display_name.ends_with(suffix)
                    || e.display_name.ends_with(&format!(".{suffix}"))
            })
        })
        .collect();

    filtered.sort_by(|a, b| {
        let rank = |e: &EndpointDescriptor| {
            if e.metadata.get("port_type").and_then(|v| v.as_str()) == Some("USB") {
                0
            } else {
                1
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.display_name.cmp(&b.display_name))
    });
    filtered
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(name: &str, port_type: &str) -> EndpointDescriptor {
        EndpointDescriptor {
            channel_id: format!("uart:{name}"),
            transport_kind: "uart".into(),
            display_name: name.into(),
            description: None,
            metadata: json!({ "port_type": port_type }),
        }
    }

    #[test]
    fn sanitize_drops_macos_tty_duplicates_and_ranks_usb_first() {
        let list = sanitize_uart_endpoints(vec![
            ep("/dev/cu.debug-console", "Unknown"),
            ep("/dev/tty.usbserial-140", "USB"),
            ep("/dev/cu.OtherPort", "Unknown"),
            ep("/dev/cu.usbserial-140", "USB"),
        ]);
        let names: Vec<&str> = list.iter().map(|e| e.display_name.as_str()).collect();
        assert_eq!(names, vec!["/dev/cu.usbserial-140", "/dev/cu.OtherPort"]);
    }
}
