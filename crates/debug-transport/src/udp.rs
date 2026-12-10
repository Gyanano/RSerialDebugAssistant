//! Async message-oriented UDP transport plugin (`tokio::net::UdpSocket`).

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
use std::sync::Arc;
use tokio::net::UdpSocket;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UdpConfig {
    pub local_bind: String,
    pub remote_addr: String,
}

impl Default for UdpConfig {
    fn default() -> Self {
        Self {
            local_bind: "0.0.0.0:0".into(),
            remote_addr: "127.0.0.1:9001".into(),
        }
    }
}

pub struct UdpTransportReader {
    channel_id: ChannelId,
    seq: u64,
    socket: Arc<UdpSocket>,
}

#[async_trait]
impl TransportReader for UdpTransportReader {
    async fn read_frame(&mut self) -> Result<Option<TransportFrame>> {
        let mut buf = vec![0u8; 65507];
        let (n, peer_addr) = self.socket.recv_from(&mut buf).await?;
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
            meta: TransportMeta::Udp { peer_addr },
        }))
    }
}

pub struct UdpTransportWriter {
    default_remote: SocketAddr,
    socket: Arc<UdpSocket>,
}

#[async_trait]
impl TransportWriter for UdpTransportWriter {
    async fn write_frame(&mut self, payload: Bytes, meta: Option<TransportMeta>) -> Result<usize> {
        let target = match meta {
            Some(TransportMeta::Udp { peer_addr }) => peer_addr,
            _ => self.default_remote,
        };
        let n = self.socket.send_to(&payload, target).await?;
        Ok(n)
    }

    async fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

pub struct UdpTransportFactory;

#[async_trait]
impl TransportFactory for UdpTransportFactory {
    fn kind(&self) -> &'static str {
        "udp"
    }

    fn capabilities(&self) -> TransportCapabilities {
        TransportCapabilities {
            is_message_oriented: true,
            max_mtu: 65507,
            supports_flow_signals: false,
        }
    }

    fn config_schema(&self) -> serde_json::Value {
        json!({
            "type": "object",
            "required": ["remote_addr"],
            "properties": {
                "local_bind": { "type": "string", "default": "0.0.0.0:0" },
                "remote_addr": { "type": "string", "default": "127.0.0.1:9001" }
            }
        })
    }

    async fn discover(&self) -> Result<Vec<EndpointDescriptor>> {
        Ok(Vec::new())
    }

    async fn open(&self, channel_id: ChannelId, config: serde_json::Value) -> Result<SplitTransport> {
        let cfg: UdpConfig = serde_json::from_value(config)?;
        let default_remote: SocketAddr = cfg.remote_addr.parse()?;
        let socket = Arc::new(UdpSocket::bind(&cfg.local_bind).await?);

        Ok((
            Box::new(UdpTransportReader {
                channel_id,
                seq: 0,
                socket: Arc::clone(&socket),
            }),
            Box::new(UdpTransportWriter {
                default_remote,
                socket,
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TransportRegistry;

    #[tokio::test]
    async fn udp_transport_preserves_datagram_boundaries_and_peer_meta() {
        let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer_addr = peer.local_addr().unwrap();

        let echo = tokio::spawn(async move {
            let mut buf = [0u8; 128];
            let (n, from) = peer.recv_from(&mut buf).await.unwrap();
            peer.send_to(&buf[..n], from).await.unwrap();
        });

        let reg = TransportRegistry::with_builtins();
        let (mut reader, mut writer) = reg
            .open(
                "udp",
                "udp:sensor0".into(),
                json!({ "local_bind": "127.0.0.1:0", "remote_addr": peer_addr.to_string() }),
            )
            .await
            .unwrap();

        writer
            .write_frame(Bytes::from_static(b"{\"v\":24.2}"), None)
            .await
            .unwrap();
        let rx = reader.read_frame().await.unwrap().unwrap();
        assert_eq!(rx.payload, Bytes::from_static(b"{\"v\":24.2}"));
        assert_eq!(rx.meta, TransportMeta::Udp { peer_addr });
        echo.await.unwrap();
    }
}
