//! Pluggable framing stage preserving RFC #3 `FrameSegmenter` semantics for byte streams
//! while adding a zero-overhead `PassThroughFramer` for message-oriented media (CAN/BLE/UDP).

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

pub const DEFAULT_MAX_FRAME_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum FrameSegmentationMode {
    #[default]
    Timeout,
    Combined,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub enum FrameDelimiter {
    #[default]
    AnyNewline,
    CR,
    LF,
    CRLF,
    Custom(Vec<u8>),
}

impl FrameDelimiter {
    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            FrameDelimiter::AnyNewline => vec![],
            FrameDelimiter::CR => vec![0x0D],
            FrameDelimiter::LF => vec![0x0A],
            FrameDelimiter::CRLF => vec![0x0D, 0x0A],
            FrameDelimiter::Custom(bytes) => bytes.clone(),
        }
    }

    pub fn is_any_newline(&self) -> bool {
        matches!(self, FrameDelimiter::AnyNewline)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameSegmentationConfig {
    pub mode: FrameSegmentationMode,
    pub timeout_ms: u64,
    pub delimiter: FrameDelimiter,
}

impl Default for FrameSegmentationConfig {
    fn default() -> Self {
        Self {
            mode: FrameSegmentationMode::Timeout,
            timeout_ms: 10,
            delimiter: FrameDelimiter::AnyNewline,
        }
    }
}

pub trait Framer: Send {
    fn feed(&mut self, bytes: &[u8], now: Instant) -> Vec<Vec<u8>>;
    fn flush_if_idle(&mut self, now: Instant) -> Option<Vec<u8>>;
    fn flush(&mut self) -> Option<Vec<u8>>;
}

/// Zero-buffering framer for message-oriented transports (CAN, BLE GATT, UDP).
#[derive(Default)]
pub struct PassThroughFramer;

impl Framer for PassThroughFramer {
    fn feed(&mut self, bytes: &[u8], _now: Instant) -> Vec<Vec<u8>> {
        if bytes.is_empty() {
            Vec::new()
        } else {
            vec![bytes.to_vec()]
        }
    }

    fn flush_if_idle(&mut self, _now: Instant) -> Option<Vec<u8>> {
        None
    }

    fn flush(&mut self) -> Option<Vec<u8>> {
        None
    }
}

/// Pure deterministic byte-stream frame segmenter migrated from `src-tauri/src/framing.rs`.
pub struct FrameSegmenter {
    config: FrameSegmentationConfig,
    max_frame_bytes: usize,
    buffer: Vec<u8>,
    last_data_time: Instant,
}

impl FrameSegmenter {
    pub fn new(config: FrameSegmentationConfig, now: Instant) -> Self {
        Self::with_max_frame_bytes(config, now, DEFAULT_MAX_FRAME_BYTES)
    }

    pub fn with_max_frame_bytes(
        config: FrameSegmentationConfig,
        now: Instant,
        max_frame_bytes: usize,
    ) -> Self {
        Self {
            config,
            max_frame_bytes: max_frame_bytes.max(1),
            buffer: Vec::new(),
            last_data_time: now,
        }
    }

    pub fn set_config(&mut self, config: FrameSegmentationConfig) {
        self.config = config;
    }
}

impl Framer for FrameSegmenter {
    fn feed(&mut self, bytes: &[u8], now: Instant) -> Vec<Vec<u8>> {
        self.buffer.extend_from_slice(bytes);
        self.last_data_time = now;

        let delimiter = self.config.delimiter.to_bytes();
        let combined = self.config.mode == FrameSegmentationMode::Combined;
        let mut frames = Vec::new();
        loop {
            if combined {
                let hit = {
                    let window = &self.buffer[..self.buffer.len().min(self.max_frame_bytes)];
                    if self.config.delimiter.is_any_newline() {
                        find_any_newline(window)
                    } else {
                        find_delimiter(window, &delimiter).map(|pos| (pos, delimiter.len()))
                    }
                };
                if let Some((pos, len)) = hit {
                    frames.push(self.buffer.drain(..pos + len).collect());
                    continue;
                }
            }
            if self.buffer.len() >= self.max_frame_bytes {
                frames.push(self.buffer.drain(..self.max_frame_bytes).collect());
                continue;
            }
            break;
        }
        frames
    }

    fn flush_if_idle(&mut self, now: Instant) -> Option<Vec<u8>> {
        let timeout = Duration::from_millis(self.config.timeout_ms);
        let should_flush = matches!(
            self.config.mode,
            FrameSegmentationMode::Timeout | FrameSegmentationMode::Combined
        ) && !self.buffer.is_empty()
            && now.duration_since(self.last_data_time) > timeout;

        if should_flush {
            Some(std::mem::take(&mut self.buffer))
        } else {
            None
        }
    }

    fn flush(&mut self) -> Option<Vec<u8>> {
        if self.buffer.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut self.buffer))
        }
    }
}

fn find_delimiter(data: &[u8], delimiter: &[u8]) -> Option<usize> {
    if delimiter.is_empty() || data.len() < delimiter.len() {
        return None;
    }
    data.windows(delimiter.len()).position(|w| w == delimiter)
}

fn find_any_newline(data: &[u8]) -> Option<(usize, usize)> {
    for i in 0..data.len() {
        match data[i] {
            0x0D => {
                if i + 1 < data.len() && data[i + 1] == 0x0A {
                    return Some((i, 2));
                }
                return Some((i, 1));
            }
            0x0A => return Some((i, 1)),
            _ => continue,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_emits_packet_immediately_without_buffering() {
        let mut f = PassThroughFramer;
        let t0 = Instant::now();
        assert_eq!(f.feed(b"\x01\x02", t0), vec![b"\x01\x02".to_vec()]);
        assert!(f.flush().is_none());
    }

    #[test]
    fn segmenter_preserves_combined_newline_and_hard_cap() {
        let t0 = Instant::now();
        let mut seg = FrameSegmenter::with_max_frame_bytes(
            FrameSegmentationConfig {
                mode: FrameSegmentationMode::Combined,
                timeout_ms: 10,
                delimiter: FrameDelimiter::AnyNewline,
            },
            t0,
            8,
        );
        assert_eq!(
            seg.feed(b"AT\r\nOK\r\n", t0),
            vec![b"AT\r\n".to_vec(), b"OK\r\n".to_vec()]
        );
        assert_eq!(
            seg.feed(b"123456789", t0),
            vec![b"12345678".to_vec()]
        );
        assert_eq!(seg.flush(), Some(b"9".to_vec()));
    }
}
