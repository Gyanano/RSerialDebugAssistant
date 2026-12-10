//! Decoupled recording and flight-recorder (Blackbox) sinks.
//!
//! Sinks consume `TransportFrame`s independently of transport I/O loops so slow disk writes
//! never stall UART/TCP/UDP/CAN reception.

use anyhow::Result;
use chrono::{DateTime, Utc};
use debug_core::{Direction, TransportFrame};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

pub trait FrameSink: Send {
    fn write_frame(&mut self, frame: &TransportFrame) -> Result<()>;
    fn flush(&mut self) -> Result<()>;
}

/// Serializable frame record inside a frozen flight-recorder snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlackboxRecord {
    pub channel_id: String,
    pub session: u64,
    pub seq: u64,
    pub dir: Direction,
    pub t_mono_ns: u64,
    pub t_wall: DateTime<Utc>,
    pub payload_hex: String,
    pub payload_len: usize,
}

impl From<&TransportFrame> for BlackboxRecord {
    fn from(f: &TransportFrame) -> Self {
        let mut hex = String::with_capacity(f.payload.len() * 2);
        for b in &f.payload {
            use std::fmt::Write as _;
            let _ = write!(&mut hex, "{:02X}", b);
        }
        Self {
            channel_id: f.channel_id.clone(),
            session: f.session,
            seq: f.seq,
            dir: f.dir,
            t_mono_ns: f.t_mono_ns,
            t_wall: f.t_wall,
            payload_hex: hex,
            payload_len: f.payload.len(),
        }
    }
}

/// Immutable post-mortem flight-recorder dump frozen on E-Stop or trigger fault.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlackboxSnapshot {
    pub reason: String,
    pub frozen_at_wall: DateTime<Utc>,
    pub dropped_frames: u64,
    pub frames: Vec<BlackboxRecord>,
}

impl BlackboxSnapshot {
    pub fn write_json_to_path(&self, path: impl AsRef<Path>) -> Result<()> {
        let file = File::create(path)?;
        let mut writer = BufWriter::new(file);
        serde_json::to_writer_pretty(&mut writer, self)?;
        writer.flush()?;
        Ok(())
    }
}

/// Bounded in-memory ring buffer acting as an aircraft-style flight recorder.
pub struct BlackboxRingSink {
    max_frames: usize,
    max_bytes: usize,
    current_bytes: usize,
    dropped_frames: u64,
    ring: VecDeque<TransportFrame>,
}

impl BlackboxRingSink {
    pub fn new(max_frames: usize, max_bytes: usize) -> Self {
        Self {
            max_frames: max_frames.max(1),
            max_bytes: max_bytes.max(64),
            current_bytes: 0,
            dropped_frames: 0,
            ring: VecDeque::with_capacity(max_frames.min(4096)),
        }
    }

    pub fn len(&self) -> usize {
        self.ring.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames
    }

    pub fn freeze_snapshot(&self, reason: impl Into<String>) -> BlackboxSnapshot {
        BlackboxSnapshot {
            reason: reason.into(),
            frozen_at_wall: Utc::now(),
            dropped_frames: self.dropped_frames,
            frames: self.ring.iter().map(BlackboxRecord::from).collect(),
        }
    }
}

impl FrameSink for BlackboxRingSink {
    fn write_frame(&mut self, frame: &TransportFrame) -> Result<()> {
        let frame_bytes = frame.payload.len();
        while !self.ring.is_empty()
            && (self.ring.len() >= self.max_frames
                || self.current_bytes.saturating_add(frame_bytes) > self.max_bytes)
        {
            if let Some(evicted) = self.ring.pop_front() {
                self.current_bytes = self.current_bytes.saturating_sub(evicted.payload.len());
                self.dropped_frames += 1;
            }
        }
        self.current_bytes = self.current_bytes.saturating_add(frame_bytes);
        self.ring.push_back(frame.clone());
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// Buffered raw binary recording sink (writes exact payload bytes).
pub struct RawFileSink {
    writer: BufWriter<File>,
}

impl RawFileSink {
    pub fn create(path: impl AsRef<Path>) -> Result<Self> {
        let file = File::create(path)?;
        Ok(Self {
            writer: BufWriter::new(file),
        })
    }
}

impl FrameSink for RawFileSink {
    fn write_frame(&mut self, frame: &TransportFrame) -> Result<()> {
        self.writer.write_all(&frame.payload)?;
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.writer.flush()?;
        Ok(())
    }
}

/// Buffered human-readable timestamped text/hex log sink.
pub struct TextFileSink {
    writer: BufWriter<File>,
    hex_mode: bool,
}

impl TextFileSink {
    pub fn create(path: impl AsRef<Path>, hex_mode: bool) -> Result<Self> {
        let file = File::create(path)?;
        Ok(Self {
            writer: BufWriter::new(file),
            hex_mode,
        })
    }
}

impl FrameSink for TextFileSink {
    fn write_frame(&mut self, frame: &TransportFrame) -> Result<()> {
        let dir = match frame.dir {
            Direction::Tx => "TX",
            Direction::Rx => "RX",
        };
        write!(
            self.writer,
            "[{}][{}][#{}][{}] ",
            frame.t_wall.to_rfc3339(),
            frame.channel_id,
            frame.seq,
            dir
        )?;
        if self.hex_mode {
            for (i, b) in frame.payload.iter().enumerate() {
                if i > 0 {
                    self.writer.write_all(b" ")?;
                }
                write!(self.writer, "{:02X}", b)?;
            }
            self.writer.write_all(b"\n")?;
        } else {
            let text = String::from_utf8_lossy(&frame.payload);
            writeln!(self.writer, "{}", text.trim_end_matches(&['\r', '\n'][..]))?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.writer.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use debug_core::{EventBus, TransportMeta};

    #[test]
    fn blackbox_ring_evicts_oldest_and_freezes_snapshot() {
        let bus = EventBus::new();
        let mut ring = BlackboxRingSink::new(2, 1024);

        for i in 0..4u8 {
            let f = bus.alloc_frame(
                "uart:COM1",
                Direction::Rx,
                Bytes::from(vec![0xA0 + i, 0x01]),
                TransportMeta::Uart { baud_rate: 115200 },
            );
            ring.write_frame(&f).unwrap();
        }

        assert_eq!(ring.len(), 2);
        assert_eq!(ring.dropped_frames(), 2);

        let snap = ring.freeze_snapshot("L0 E-Stop: motor.temp > 90C");
        assert_eq!(snap.frames.len(), 2);
        assert_eq!(snap.frames[0].payload_hex, "A201");
        assert_eq!(snap.frames[1].payload_hex, "A301");
        assert_eq!(snap.dropped_frames, 2);
    }

    #[test]
    fn raw_and_text_file_sinks_write_cleanly() {
        let bus = EventBus::new();
        let dir = std::env::temp_dir();
        let raw_path = dir.join("omnidebug_test_raw.bin");
        let txt_path = dir.join("omnidebug_test_log.txt");

        let f = bus.alloc_frame(
            "tcp:127.0.0.1:9000",
            Direction::Tx,
            Bytes::from_static(b"PING\n"),
            TransportMeta::MockReplay {
                source: "unit".into(),
            },
        );

        let mut raw = RawFileSink::create(&raw_path).unwrap();
        raw.write_frame(&f).unwrap();
        raw.flush().unwrap();

        let mut txt = TextFileSink::create(&txt_path, true).unwrap();
        txt.write_frame(&f).unwrap();
        txt.flush().unwrap();

        assert_eq!(std::fs::read(&raw_path).unwrap(), b"PING\n");
        let txt_content = std::fs::read_to_string(&txt_path).unwrap();
        assert!(txt_content.contains("[TX] 50 49 4E 47 0A"));

        let _ = std::fs::remove_file(raw_path);
        let _ = std::fs::remove_file(txt_path);
    }
}
