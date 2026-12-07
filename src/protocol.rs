//! Framing and Protocol Analyzer utilities.
//! Supports packet delimiter inspectors (SLIP 0xC0, COBS, STX-ETX, DLE-STX / DLE-ETX, Fixed Length)
//! and Bidirectional Packet Interleaving inspection (TX + RX tracking with round-trip delta).

use chrono::{
    DateTime,
    Local,
};
use serde::{
    Deserialize,
    Serialize,
};

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Default)]
pub enum FramingMode {
    #[default]
    None,
    /// STX (0x02) ... ETX (0x03)
    StxEtx,
    /// DLE (0x10) STX (0x02) ... DLE (0x10) ETX (0x03) with DLE byte stuffing
    DleStxEtx,
    /// SLIP RFC 1055 (END = 0xC0, ESC = 0xDB)
    Slip,
    /// Consistent Overhead Byte Stuffing (0x00 delimiter)
    Cobs,
    /// Custom 1- or 2-byte start & end delimiters
    CustomDelimiter,
    /// Fixed packet length
    FixedLength,
    /// Declarative TOML / MessagePack protocol schema
    DeclarativeSchema,
}

impl FramingMode {
    #[must_use]
    pub fn description(&self) -> &'static str {
        match self {
            Self::None => "None (Raw Stream)",
            Self::StxEtx => "STX (0x02) ... ETX (0x03)",
            Self::DleStxEtx => "DLE-STX ... DLE-ETX (Binary Framing)",
            Self::Slip => "SLIP (0xC0 Delimiter)",
            Self::Cobs => "COBS (0x00 Delimiter)",
            Self::CustomDelimiter => "Custom Delimiters",
            Self::FixedLength => "Fixed Length (Bytes)",
            Self::DeclarativeSchema => "Declarative Schema (TOML / MsgPack)",
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketDirection {
    Tx,
    Rx,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct FramedPacket {
    pub timestamp: DateTime<Local>,
    pub direction: PacketDirection,
    pub raw: Vec<u8>,
    pub payload: Vec<u8>,
    pub elapsed_since_tx_ms: Option<u64>,
}

/// Decodes COBS-encoded data slice into original bytes.
#[must_use]
pub fn cobs_decode(src: &[u8]) -> Option<Vec<u8>> {
    let mut dst = Vec::new();
    let mut i = 0;
    while i < src.len() {
        let code = src[i] as usize;
        if code == 0 {
            return None; // 0 is unexpected inside COBS body
        }
        i += 1;
        for _ in 1..code {
            if i >= src.len() {
                return None;
            }
            dst.push(src[i]);
            i += 1;
        }
        if code < 0xFF && i < src.len() {
            dst.push(0x00);
        }
    }
    Some(dst)
}

/// Encodes payload using COBS (terminator 0x00 not appended).
#[allow(dead_code)]
#[must_use]
pub fn cobs_encode(src: &[u8]) -> Vec<u8> {
    let mut dst = Vec::new();
    let mut code_idx = 0;
    dst.push(0x01);

    for &b in src {
        if b == 0x00 {
            let code = dst.len() - code_idx;
            dst[code_idx] = code as u8;
            code_idx = dst.len();
            dst.push(0x01);
        } else {
            dst.push(b);
            let code = dst.len() - code_idx;
            if code == 0xFF {
                dst[code_idx] = 0xFF;
                code_idx = dst.len();
                dst.push(0x01);
            }
        }
    }
    let code = dst.len() - code_idx;
    dst[code_idx] = code as u8;
    dst
}

/// Decodes SLIP (RFC 1055) packet payload.
#[must_use]
pub fn slip_decode(src: &[u8]) -> Vec<u8> {
    const SLIP_END: u8 = 0xC0;
    const SLIP_ESC: u8 = 0xDB;
    const SLIP_ESC_END: u8 = 0xDC;
    const SLIP_ESC_ESC: u8 = 0xDD;

    let mut out = Vec::with_capacity(src.len());
    let mut i = 0;
    while i < src.len() {
        let b = src[i];
        if b == SLIP_END {
            i += 1;
            continue;
        }
        if b == SLIP_ESC && i + 1 < src.len() {
            i += 1;
            match src[i] {
                SLIP_ESC_END => out.push(SLIP_END),
                SLIP_ESC_ESC => out.push(SLIP_ESC),
                other => {
                    out.push(SLIP_ESC);
                    out.push(other);
                }
            }
        } else {
            out.push(b);
        }
        i += 1;
    }
    out
}

/// Decodes DLE-STX ... DLE-ETX framed packet (unstuffs DLE-DLE -> DLE).
#[must_use]
pub fn dle_unstuff(payload_with_dle: &[u8]) -> Vec<u8> {
    const DLE: u8 = 0x10;
    let mut out = Vec::with_capacity(payload_with_dle.len());
    let mut i = 0;
    while i < payload_with_dle.len() {
        if payload_with_dle[i] == DLE
            && i + 1 < payload_with_dle.len()
            && payload_with_dle[i + 1] == DLE
        {
            out.push(DLE);
            i += 2;
        } else {
            out.push(payload_with_dle[i]);
            i += 1;
        }
    }
    out
}

/// Extracts discrete packets from a byte stream according to FramingMode.
/// Returns a list of (raw_bytes, payload_bytes).
pub fn extract_packets(
    stream: &[u8],
    mode: FramingMode,
    custom_start: &[u8],
    custom_end: &[u8],
    fixed_len: usize,
) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut packets = Vec::new();
    if stream.is_empty() {
        return packets;
    }

    match mode {
        FramingMode::None => {
            // No framing, return whole stream as one packet
            packets.push((stream.to_vec(), stream.to_vec()));
        }
        FramingMode::StxEtx => {
            const STX: u8 = 0x02;
            const ETX: u8 = 0x03;
            let mut i = 0;
            while i < stream.len() {
                if let Some(start_pos) = stream[i..].iter().position(|&b| b == STX) {
                    let actual_start = i + start_pos;
                    if let Some(end_pos) = stream[actual_start + 1..].iter().position(|&b| b == ETX)
                    {
                        let actual_end = actual_start + 1 + end_pos;
                        let raw = stream[actual_start..=actual_end].to_vec();
                        let payload = stream[actual_start + 1..actual_end].to_vec();
                        packets.push((raw, payload));
                        i = actual_end + 1;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        FramingMode::DleStxEtx => {
            const DLE: u8 = 0x10;
            const STX: u8 = 0x02;
            const ETX: u8 = 0x03;

            let mut i = 0;
            while i + 1 < stream.len() {
                if stream[i] == DLE && stream[i + 1] == STX {
                    let start = i;
                    let mut j = i + 2;
                    while j + 1 < stream.len() {
                        if stream[j] == DLE && stream[j + 1] == ETX {
                            let end = j + 1;
                            let raw = stream[start..=end].to_vec();
                            let inner = &stream[start + 2..j];
                            let payload = dle_unstuff(inner);
                            packets.push((raw, payload));
                            i = end + 1;
                            break;
                        } else if stream[j] == DLE && stream[j + 1] == DLE {
                            // Escaped DLE, skip pair
                            j += 2;
                        } else {
                            j += 1;
                        }
                    }
                    if j + 1 >= stream.len() {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        }
        FramingMode::Slip => {
            const SLIP_END: u8 = 0xC0;
            let mut i = 0;
            while i < stream.len() {
                // Find start delimiter (or between two END bytes)
                if stream[i] == SLIP_END {
                    i += 1;
                    continue;
                }
                if let Some(end_pos) = stream[i..].iter().position(|&b| b == SLIP_END) {
                    let actual_end = i + end_pos;
                    let raw = stream[i..actual_end].to_vec();
                    if !raw.is_empty() {
                        let payload = slip_decode(&raw);
                        let mut full_raw = vec![SLIP_END];
                        full_raw.extend(&raw);
                        full_raw.push(SLIP_END);
                        packets.push((full_raw, payload));
                    }
                    i = actual_end + 1;
                } else {
                    break;
                }
            }
        }
        FramingMode::Cobs => {
            let mut i = 0;
            while i < stream.len() {
                if stream[i] == 0x00 {
                    i += 1;
                    continue;
                }
                if let Some(end_pos) = stream[i..].iter().position(|&b| b == 0x00) {
                    let actual_end = i + end_pos;
                    let cobs_chunk = &stream[i..actual_end];
                    if let Some(payload) = cobs_decode(cobs_chunk) {
                        let mut full_raw = cobs_chunk.to_vec();
                        full_raw.push(0x00);
                        packets.push((full_raw, payload));
                    }
                    i = actual_end + 1;
                } else {
                    break;
                }
            }
        }
        FramingMode::CustomDelimiter => {
            if custom_start.is_empty() && custom_end.is_empty() {
                packets.push((stream.to_vec(), stream.to_vec()));
                return packets;
            }

            let mut i = 0;
            while i < stream.len() {
                let start_idx = if !custom_start.is_empty() {
                    if let Some(pos) = stream[i..]
                        .windows(custom_start.len())
                        .position(|w| w == custom_start)
                    {
                        i + pos
                    } else {
                        break;
                    }
                } else {
                    i
                };

                let search_from = start_idx + custom_start.len();
                if search_from >= stream.len() {
                    break;
                }

                if !custom_end.is_empty() {
                    if let Some(pos) = stream[search_from..]
                        .windows(custom_end.len())
                        .position(|w| w == custom_end)
                    {
                        let end_idx = search_from + pos + custom_end.len();
                        let raw = stream[start_idx..end_idx].to_vec();
                        let payload =
                            stream[start_idx + custom_start.len()..search_from + pos].to_vec();
                        packets.push((raw, payload));
                        i = end_idx;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        FramingMode::FixedLength => {
            let chunk_len = fixed_len.max(1);
            for chunk in stream.chunks_exact(chunk_len) {
                packets.push((chunk.to_vec(), chunk.to_vec()));
            }
        }
        FramingMode::DeclarativeSchema => {
            packets.push((stream.to_vec(), stream.to_vec()));
        }
    }

    packets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stx_etx_extraction() {
        let stream = vec![
            0xFF, 0x02, b'H', b'E', b'L', b'L', b'O', 0x03, 0xAA, 0x02, b'W', 0x03,
        ];
        let pkts = extract_packets(&stream, FramingMode::StxEtx, &[], &[], 0);
        assert_eq!(pkts.len(), 2);
        assert_eq!(pkts[0].1, b"HELLO");
        assert_eq!(pkts[1].1, b"W");
    }

    #[test]
    fn test_dle_stx_etx_extraction_with_stuffing() {
        // DLE STX 'A' DLE DLE 'B' DLE ETX
        let stream = vec![0x10, 0x02, 0x41, 0x10, 0x10, 0x42, 0x10, 0x03];
        let pkts = extract_packets(&stream, FramingMode::DleStxEtx, &[], &[], 0);
        assert_eq!(pkts.len(), 1);
        assert_eq!(pkts[0].1, vec![0x41, 0x10, 0x42]);
    }

    #[test]
    fn test_cobs_roundtrip() {
        let original = vec![0x00, 0x01, 0x00, 0x02, 0x03];
        let encoded = cobs_encode(&original);
        assert!(!encoded.contains(&0x00));
        let decoded = cobs_decode(&encoded).expect("COBS decode failed");
        assert_eq!(decoded, original);
    }

    #[test]
    fn test_slip_decoding() {
        // 0xC0, 'A', 0xDB, 0xDC, 'B', 0xC0 -> 'A', 0xC0, 'B'
        let stream = vec![0xC0, 0x41, 0xDB, 0xDC, 0x42, 0xC0];
        let pkts = extract_packets(&stream, FramingMode::Slip, &[], &[], 0);
        assert_eq!(pkts.len(), 1);
        assert_eq!(pkts[0].1, vec![0x41, 0xC0, 0x42]);
    }

    #[test]
    fn test_custom_delimiters() {
        // Start: '<', End: '>'
        let stream = b"ignore<MSG1>garbage<MSG2>more";
        let pkts = extract_packets(stream, FramingMode::CustomDelimiter, b"<", b">", 0);
        assert_eq!(pkts.len(), 2);
        assert_eq!(pkts[0].1, b"MSG1");
        assert_eq!(pkts[1].1, b"MSG2");
    }

    #[test]
    fn test_fixed_length() {
        let stream = vec![1, 2, 3, 4, 5, 6, 7];
        let pkts = extract_packets(&stream, FramingMode::FixedLength, &[], &[], 3);
        assert_eq!(pkts.len(), 2);
        assert_eq!(pkts[0].1, vec![1, 2, 3]);
        assert_eq!(pkts[1].1, vec![4, 5, 6]);
    }
}
