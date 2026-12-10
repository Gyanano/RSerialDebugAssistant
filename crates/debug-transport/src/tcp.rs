//! Async WiFi / Ethernet TCP stream transport plugin (`tokio::net::TcpStream`).

use crate::{
    EndpointDescriptor, SplitTransport, TransportCapabilities, TransportFactory, TransportReader,
    TransportWriter,
};
use anyhow::Result;
use async_trait::async_trait;
use bytes::Bytes;
use chrono::Utc;
use debug_core::{mono_now_ns, ChannelId, Direction, TransportFrame, TransportMeta};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TcpConfig {
    pub host: String,
    pub port: u16,
    pub connect_timeout_ms: u64,
    pub nodelay: bool,
}

impl Default for TcpConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".into(),
            port: 9000,
            connect_timeout_ms: 3000,
            nodelay: true,
        }
    }
}

pub struct TcpTransportReader {
    channel_id: ChannelId,
    peer_addr: SocketAddr,
    seq: u64,
    reader: OwnedReadHalf,
}

#[async_trait]
impl TransportReader for TcpTransportReader {
    async fn read_frame(&mut self) -> Result<Option<TransportFrame>> {
        let mut buf = vec![0u8; 4096];
        let n = self.reader.read(&mut buf).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.truncate(n);
        self.seq += 1;
        Ok(Some(TransportFrame {
            channel_id: self.channel_id.clone(),
            session: 1,
            seq: self.seq,
            dir: Direction::Rx,
            t_mono_ns: mono_now_ns(),
            t_wall: Utc::now(),
            payload: Bytes::from(buf),
            meta: TransportMeta::Tcp {
                peer_addr: self.peer_addr,
            },
        }))
    }
}

pub struct TcpTransportWriter {
    writer: OwnedWriteHalf,
}

#[async_trait]
impl TransportWriter for TcpTransportWriter {
    async fn write_frame(&mut self, payload: Bytes, _meta: Option<TransportMeta>) -> Result<usize> {
        let len = payload.len();
        self.writer.write_all(&payload).await?;
        Ok(len)
    }

    async fn flush(&mut self) -> Result<()> {
        self.writer.flush().await?;
        Ok(())
    }
}

pub struct TcpTransportFactory;

#[async_trait]
impl TransportFactory for TcpTransportFactory {
    fn kind(&self) -> &'static str {
        "tcp"
    }

    fn capabilities(&self) -> TransportCapabilities {
        TransportCapabilities {
            is_message_oriented: false,
            max_mtu: 64 * 1024,
            supports_flow_signals: false,
        }
    }

    fn config_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "required": ["host", "port"],
            "properties": {
                "host": { "type": "string", "default": "127.0.0.1" },
                "port": { "type": "integer", "minimum": 1, "maximum": 65535, "default": 9000 },
                "connect_timeout_ms": { "type": "integer", "default": 3000 },
                "nodelay": { "type": "boolean", "default": true }
            }
        })
    }

    async fn discover(&self) -> Result<Vec<EndpointDescriptor>> {
        Ok(Vec::new())
    }

    async fn open(&self, channel_id: ChannelId, config: serde_json::Value) -> Result<SplitTransport> {
        let cfg: TcpConfig = serde_json::from_value(config)?;
        let addr = format!("{}:{}", cfg.host, cfg.port);
        let stream = tokio::time::timeout(
            Duration::from_millis(cfg.connect_timeout_ms),
            TcpStream::connect(&addr),
        )
        .await??;
        stream.set_nodelay(cfg.nodelay)?;
        let peer_addr = stream.peer_addr()?;
        let (read_half, write_half) = stream.into_split();

        Ok((
            Box::new(TcpTransportReader {
                channel_id,
                peer_addr,
                seq: 0,
                reader: read_half,
            }),
            Box::new(TcpTransportWriter { writer: write_half }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TransportRegistry;
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn tcp_transport_full_duplex_loopback() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 64];
            let n = sock.read(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], b"PING\r\n");
            sock.write_all(b"PONG\r\n").await.unwrap();
        });

        let reg = TransportRegistry::with_builtins();
        let (mut reader, mut writer) = reg
            .open(
                "tcp",
                format!("tcp:{addr}"),
                json!({ "host": "127.0.0.1", "port": addr.port() }),
            )
            .await
            .unwrap();

        writer
            .write_frame(Bytes::from_static(b"PING\r\n"), None)
            .await
            .unwrap();
        let frame = reader.read_frame().await.unwrap().unwrap();
        assert_eq!(frame.payload, Bytes::from_static(b"PONG\r\n"));
        assert!(matches!(frame.meta, TransportMeta::Tcp { .. }));
        server.await.unwrap();
    }
}
