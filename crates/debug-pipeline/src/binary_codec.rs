//! Declarative binary frame protocol codec for embedded MCU telemetry packets.
//!
//! Extracts typed numeric signals by byte offset, endianness, linear scale/bias, with optional
//! header magic matching and trailing checksum validation via `crate::checksum`.

use crate::checksum::{calculate_checksum, ChecksumConfig, ChecksumType};
use crate::codec::Codec;
use anyhow::{anyhow, Result};
use debug_core::{SignalDescriptor, SignalSample, SignalValue, TransportFrame};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BinaryFieldType {
    U8,
    I8,
    U16Le,
    U16Be,
    I16Le,
    I16Be,
    U32Le,
    U32Be,
    I32Le,
    I32Be,
    F32Le,
    F32Be,
}

impl BinaryFieldType {
    pub fn byte_len(self) -> usize {
        match self {
            Self::U8 | Self::I8 => 1,
            Self::U16Le | Self::U16Be | Self::I16Le | Self::I16Be => 2,
            Self::U32Le | Self::U32Be | Self::I32Le | Self::I32Be | Self::F32Le | Self::F32Be => 4,
        }
    }

    fn read_raw(self, slice: &[u8]) -> f64 {
        match self {
            Self::U8 => f64::from(slice[0]),
            Self::I8 => f64::from(slice[0] as i8),
            Self::U16Le => f64::from(u16::from_le_bytes([slice[0], slice[1]])),
            Self::U16Be => f64::from(u16::from_be_bytes([slice[0], slice[1]])),
            Self::I16Le => f64::from(i16::from_le_bytes([slice[0], slice[1]])),
            Self::I16Be => f64::from(i16::from_be_bytes([slice[0], slice[1]])),
            Self::U32Le => f64::from(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])),
            Self::U32Be => f64::from(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]])),
            Self::I32Le => f64::from(i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])),
            Self::I32Be => f64::from(i32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]])),
            Self::F32Le => f64::from(f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])),
            Self::F32Be => f64::from(f32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]])),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryFieldSpec {
    pub signal: String,
    pub offset: usize,
    pub field_type: BinaryFieldType,
    #[serde(default = "default_scale")]
    pub scale: f64,
    #[serde(default)]
    pub bias: f64,
    pub unit: Option<String>,
    pub description: Option<String>,
}

fn default_scale() -> f64 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryFrameSchema {
    pub header_magic: Vec<u8>,
    pub min_frame_len: usize,
    pub checksum: Option<ChecksumConfig>,
    pub fields: Vec<BinaryFieldSpec>,
}

pub struct BinaryFrameCodec {
    schema: BinaryFrameSchema,
}

impl BinaryFrameCodec {
    pub fn new(schema: BinaryFrameSchema) -> Self {
        Self { schema }
    }
}

impl Codec for BinaryFrameCodec {
    fn name(&self) -> &'static str {
        "binary_frame"
    }

    fn declared_signals(&self) -> Vec<SignalDescriptor> {
        self.schema
            .fields
            .iter()
            .map(|f| SignalDescriptor {
                name: f.signal.clone(),
                unit: f.unit.clone(),
                description: f.description.clone(),
            })
            .collect()
    }

    fn decode(&self, frame: &TransportFrame) -> Result<Vec<SignalSample>> {
        let data = &frame.payload;
        if data.len() < self.schema.min_frame_len {
            return Err(anyhow!(
                "Binary frame too short: {} < {}",
                data.len(),
                self.schema.min_frame_len
            ));
        }
        if !self.schema.header_magic.is_empty() && !data.starts_with(&self.schema.header_magic) {
            return Err(anyhow!("Binary frame header magic mismatch"));
        }

        if let Some(cs) = self.schema.checksum {
            if cs.kind != ChecksumType::None {
                let expected = calculate_checksum(data, cs);
                if expected.is_empty() || data.len() < expected.len() {
                    return Err(anyhow!("Binary frame checksum range invalid"));
                }
                let actual = &data[data.len() - expected.len()..];
                if actual != expected.as_slice() {
                    return Err(anyhow!(
                        "Binary frame checksum mismatch: expected {:02X?}, got {:02X?}",
                        expected,
                        actual
                    ));
                }
            }
        }

        let mut samples = Vec::with_capacity(self.schema.fields.len());
        for field in &self.schema.fields {
            let end = field
                .offset
                .checked_add(field.field_type.byte_len())
                .ok_or_else(|| anyhow!("Field offset overflow for '{}'", field.signal))?;
            if end > data.len() {
                return Err(anyhow!(
                    "Field '{}' out of bounds ({}..{} > {})",
                    field.signal,
                    field.offset,
                    end,
                    data.len()
                ));
            }
            let raw = field.field_type.read_raw(&data[field.offset..end]);
            let val = raw * field.scale + field.bias;
            samples.push(SignalSample {
                channel_id: frame.channel_id.clone(),
                signal: field.signal.clone(),
                value: SignalValue::Float(val),
                unit: field.unit.clone(),
                t_mono_ns: frame.t_mono_ns,
                seq: frame.seq,
            });
        }
        Ok(samples)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checksum::append_checksum;
    use bytes::Bytes;
    use debug_core::{Direction, EventBus, TransportMeta};

    #[test]
    fn binary_codec_decodes_scaled_fields_and_rejects_bad_crc16() {
        let cs = ChecksumConfig {
            kind: ChecksumType::Crc16,
            start_index: 0,
            end_index: -3, // exclude trailing 2-byte CRC16
        };
        let codec = BinaryFrameCodec::new(BinaryFrameSchema {
            header_magic: vec![0xAA, 0x55],
            min_frame_len: 8,
            checksum: Some(cs),
            fields: vec![
                BinaryFieldSpec {
                    signal: "motor.temp".into(),
                    offset: 2,
                    field_type: BinaryFieldType::I16Le,
                    scale: 0.1,
                    bias: 0.0,
                    unit: Some("C".into()),
                    description: None,
                },
                BinaryFieldSpec {
                    signal: "bus.voltage".into(),
                    offset: 4,
                    field_type: BinaryFieldType::U16Be,
                    scale: 0.01,
                    bias: 0.0,
                    unit: Some("V".into()),
                    description: None,
                },
            ],
        });

        // Header AA 55 | temp=625 (62.5C i16 LE = 0x71, 0x02) | volt=2410 (24.10V u16 BE = 0x09, 0x6A)
        let payload_no_crc = vec![0xAA, 0x55, 0x71, 0x02, 0x09, 0x6A];
        let valid_packet = append_checksum(
            &payload_no_crc,
            ChecksumConfig {
                kind: ChecksumType::Crc16,
                start_index: 0,
                end_index: -1,
            },
        );

        let bus = EventBus::new();
        let frame = bus.alloc_frame(
            "uart:COM3",
            Direction::Rx,
            Bytes::from(valid_packet.clone()),
            TransportMeta::Uart { baud_rate: 115200 },
        );
        let samples = codec.decode(&frame).unwrap();
        assert_eq!(samples.len(), 2);
        assert!((samples[0].value.as_f64().unwrap() - 62.5).abs() < 1e-6);
        assert!((samples[1].value.as_f64().unwrap() - 24.10).abs() < 1e-6);

        // Corrupt 1 bit -> CRC16 mismatch rejected
        let mut corrupted = valid_packet;
        corrupted[3] ^= 0x01;
        let bad_frame = bus.alloc_frame(
            "uart:COM3",
            Direction::Rx,
            Bytes::from(corrupted),
            TransportMeta::Uart { baud_rate: 115200 },
        );
        assert!(codec.decode(&bad_frame).is_err());
    }
}
