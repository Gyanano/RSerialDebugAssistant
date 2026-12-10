//! Checksum algorithms ported bit-for-bit from `frontend/src/utils/checksum.ts`
//! so GUI, CLI, automation scripts, and MCP AI Agents share one canonical implementation.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChecksumType {
    None,
    #[serde(rename = "XOR")]
    Xor,
    #[serde(rename = "ADD8")]
    Add8,
    #[serde(rename = "CRC8")]
    Crc8,
    #[serde(rename = "CRC16")]
    Crc16,
    #[serde(rename = "CCITT-CRC16")]
    CcittCrc16,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChecksumConfig {
    #[serde(rename = "type")]
    pub kind: ChecksumType,
    /// 0-indexed start position (0 = first byte).
    #[serde(rename = "startIndex")]
    pub start_index: isize,
    /// 0-indexed inclusive end position; supports negative Python-style indexing (-1 = last byte).
    #[serde(rename = "endIndex")]
    pub end_index: isize,
}

pub fn calculate_xor(data: &[u8]) -> Vec<u8> {
    let acc = data.iter().fold(0u8, |a, &b| a ^ b);
    vec![acc]
}

pub fn calculate_add8(data: &[u8]) -> Vec<u8> {
    let acc = data.iter().fold(0u8, |a, &b| a.wrapping_add(b));
    vec![acc]
}

/// CRC-8 (polynomial 0x07, init 0x00).
pub fn calculate_crc8(data: &[u8]) -> Vec<u8> {
    const POLY: u8 = 0x07;
    let mut crc: u8 = 0x00;
    for &byte in data {
        crc ^= byte;
        for _ in 0..8 {
            if (crc & 0x80) != 0 {
                crc = (crc << 1) ^ POLY;
            } else {
                crc <<= 1;
            }
        }
    }
    vec![crc]
}

/// CRC-16-IBM / Modbus (reflected polynomial 0xA001, init 0xFFFF, little-endian output).
pub fn calculate_crc16(data: &[u8]) -> Vec<u8> {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= byte as u16;
        for _ in 0..8 {
            if (crc & 0x0001) != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    vec![(crc & 0xFF) as u8, ((crc >> 8) & 0xFF) as u8]
}

/// CRC-16-CCITT (polynomial 0x1021, init 0xFFFF, big-endian output).
pub fn calculate_ccitt_crc16(data: &[u8]) -> Vec<u8> {
    const POLY: u16 = 0x1021;
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ POLY;
            } else {
                crc <<= 1;
            }
        }
    }
    vec![((crc >> 8) & 0xFF) as u8, (crc & 0xFF) as u8]
}

pub fn get_checksum_range(data: &[u8], start_index: isize, end_index: isize) -> &[u8] {
    let len = data.len() as isize;
    let start = start_index.max(0);
    let end = if end_index < 0 {
        len.saturating_add(end_index).saturating_add(1)
    } else {
        end_index.saturating_add(1).min(len)
    };
    if start >= len || end <= start {
        return &[];
    }
    &data[start as usize..end as usize]
}

pub fn calculate_checksum(data: &[u8], config: ChecksumConfig) -> Vec<u8> {
    if config.kind == ChecksumType::None {
        return Vec::new();
    }
    let slice = get_checksum_range(data, config.start_index, config.end_index);
    if slice.is_empty() {
        return Vec::new();
    }
    match config.kind {
        ChecksumType::None => Vec::new(),
        ChecksumType::Xor => calculate_xor(slice),
        ChecksumType::Add8 => calculate_add8(slice),
        ChecksumType::Crc8 => calculate_crc8(slice),
        ChecksumType::Crc16 => calculate_crc16(slice),
        ChecksumType::CcittCrc16 => calculate_ccitt_crc16(slice),
    }
}

pub fn append_checksum(data: &[u8], config: ChecksumConfig) -> Vec<u8> {
    let mut out = data.to_vec();
    out.extend_from_slice(&calculate_checksum(data, config));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_modbus_matches_standard_vector() {
        // Standard Modbus RTU test vector: "123456789" -> 0x4B37 => little-endian [0x37, 0x4B]
        assert_eq!(calculate_crc16(b"123456789"), vec![0x37, 0x4B]);
    }

    #[test]
    fn ccitt_crc16_matches_standard_vector() {
        // CRC-16/CCITT-FALSE "123456789" -> 0x29B1 => big-endian [0x29, 0xB1]
        assert_eq!(calculate_ccitt_crc16(b"123456789"), vec![0x29, 0xB1]);
    }

    #[test]
    fn negative_end_index_and_append_work_like_frontend() {
        let payload = [0xAA, 0x01, 0x02, 0x03, 0x55];
        let cfg = ChecksumConfig {
            kind: ChecksumType::Xor,
            start_index: 1,
            end_index: -2, // covers [0x01, 0x02, 0x03] => 0x00
        };
        assert_eq!(calculate_checksum(&payload, cfg), vec![0x00]);
        assert_eq!(append_checksum(&payload, cfg), vec![0xAA, 0x01, 0x02, 0x03, 0x55, 0x00]);
    }
}
