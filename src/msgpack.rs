//! Pure-Rust MessagePack decoder and encoder for declarative protocol framing and fields.

use std::collections::BTreeMap;
use std::fmt;

const MAX_RECURSION_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub enum MsgPackValue {
    Nil,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Str(String),
    Bin(Vec<u8>),
    Array(Vec<Self>),
    Map(BTreeMap<String, Self>),
    Ext { type_id: i8, data: Vec<u8> },
}

impl fmt::Display for MsgPackValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Nil => f.write_str("null"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Int(i) => write!(f, "{i}"),
            Self::UInt(u) => write!(f, "{u}"),
            Self::Float(v) => write!(f, "{v:.4}"),
            Self::Str(s) => write!(f, "\"{s}\""),
            Self::Bin(b) => {
                let hex: Vec<String> = b.iter().map(|byte| format!("{byte:02X}")).collect();
                write!(f, "[{}]", hex.join(" "))
            }
            Self::Array(items) => {
                f.write_str("[")?;
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{item}")?;
                }
                f.write_str("]")
            }
            Self::Map(map) => {
                f.write_str("{")?;
                for (idx, (k, v)) in map.iter().enumerate() {
                    if idx > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{k}: {v}")?;
                }
                f.write_str("}")
            }
            Self::Ext { type_id, data } => {
                write!(f, "Ext(type={type_id}, {}B)", data.len())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MsgPackDecodeError {
    Incomplete,
    Invalid(String),
}

/// Decodes one MessagePack value from `bytes`, returning `(value, bytes_consumed)`.
pub fn decode_msgpack_value(
    bytes: &[u8],
    max_frame_bytes: usize,
) -> Result<(MsgPackValue, usize), MsgPackDecodeError> {
    decode_at(bytes, 0, 0, max_frame_bytes)
}

fn read_bytes(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], MsgPackDecodeError> {
    let end = offset
        .checked_add(len)
        .ok_or_else(|| MsgPackDecodeError::Invalid("length overflow".into()))?;
    if end > bytes.len() {
        return Err(MsgPackDecodeError::Incomplete);
    }
    Ok(&bytes[offset..end])
}

fn read_u8(bytes: &[u8], offset: usize) -> Result<u8, MsgPackDecodeError> {
    bytes
        .get(offset)
        .copied()
        .ok_or(MsgPackDecodeError::Incomplete)
}

fn read_u16_be(bytes: &[u8], offset: usize) -> Result<u16, MsgPackDecodeError> {
    let slice = read_bytes(bytes, offset, 2)?;
    Ok(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32_be(bytes: &[u8], offset: usize) -> Result<u32, MsgPackDecodeError> {
    let slice = read_bytes(bytes, offset, 4)?;
    Ok(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn decode_map_key(val: MsgPackValue) -> String {
    match val {
        MsgPackValue::Str(s) => s,
        MsgPackValue::Int(i) => i.to_string(),
        MsgPackValue::UInt(u) => u.to_string(),
        MsgPackValue::Bool(b) => b.to_string(),
        other => other.to_string(),
    }
}

fn decode_at(
    bytes: &[u8],
    offset: usize,
    depth: usize,
    max_frame_bytes: usize,
) -> Result<(MsgPackValue, usize), MsgPackDecodeError> {
    if depth > MAX_RECURSION_DEPTH {
        return Err(MsgPackDecodeError::Invalid(
            "MessagePack nesting depth exceeded".into(),
        ));
    }
    let marker = read_u8(bytes, offset)?;
    let mut pos = offset + 1;

    match marker {
        // Positive fixint (0x00..=0x7F)
        0x00..=0x7F => Ok((MsgPackValue::UInt(u64::from(marker)), 1)),
        // Fixmap (0x80..=0x8F)
        0x80..=0x8F => {
            let count = usize::from(marker & 0x0F);
            decode_map_entries(bytes, pos, count, depth + 1, max_frame_bytes)
                .map(|(m, end)| (m, end - offset))
        }
        // Fixarray (0x90..=0x9F)
        0x90..=0x9F => {
            let count = usize::from(marker & 0x0F);
            decode_array_items(bytes, pos, count, depth + 1, max_frame_bytes)
                .map(|(a, end)| (a, end - offset))
        }
        // Fixstr (0xA0..=0xBF)
        0xA0..=0xBF => {
            let len = usize::from(marker & 0x1F);
            let slice = read_bytes(bytes, pos, len)?;
            let s = String::from_utf8_lossy(slice).into_owned();
            Ok((MsgPackValue::Str(s), 1 + len))
        }
        // Nil
        0xC0 => Ok((MsgPackValue::Nil, 1)),
        // Never used
        0xC1 => Err(MsgPackDecodeError::Invalid(
            "Reserved MessagePack marker 0xC1".into(),
        )),
        // Bool
        0xC2 => Ok((MsgPackValue::Bool(false), 1)),
        0xC3 => Ok((MsgPackValue::Bool(true), 1)),
        // Bin 8/16/32
        0xC4 => {
            let len = usize::from(read_u8(bytes, pos)?);
            pos += 1;
            check_len(len, max_frame_bytes)?;
            let slice = read_bytes(bytes, pos, len)?;
            Ok((MsgPackValue::Bin(slice.to_vec()), 2 + len))
        }
        0xC5 => {
            let len = usize::from(read_u16_be(bytes, pos)?);
            pos += 2;
            check_len(len, max_frame_bytes)?;
            let slice = read_bytes(bytes, pos, len)?;
            Ok((MsgPackValue::Bin(slice.to_vec()), 3 + len))
        }
        0xC6 => {
            let len = read_u32_be(bytes, pos)? as usize;
            pos += 4;
            check_len(len, max_frame_bytes)?;
            let slice = read_bytes(bytes, pos, len)?;
            Ok((MsgPackValue::Bin(slice.to_vec()), 5 + len))
        }
        // Ext 8/16/32
        0xC7 => {
            let len = usize::from(read_u8(bytes, pos)?);
            pos += 1;
            check_len(len, max_frame_bytes)?;
            let type_id = read_u8(bytes, pos)? as i8;
            pos += 1;
            let data = read_bytes(bytes, pos, len)?.to_vec();
            Ok((MsgPackValue::Ext { type_id, data }, 3 + len))
        }
        0xC8 => {
            let len = usize::from(read_u16_be(bytes, pos)?);
            pos += 2;
            check_len(len, max_frame_bytes)?;
            let type_id = read_u8(bytes, pos)? as i8;
            pos += 1;
            let data = read_bytes(bytes, pos, len)?.to_vec();
            Ok((MsgPackValue::Ext { type_id, data }, 4 + len))
        }
        0xC9 => {
            let len = read_u32_be(bytes, pos)? as usize;
            pos += 4;
            check_len(len, max_frame_bytes)?;
            let type_id = read_u8(bytes, pos)? as i8;
            pos += 1;
            let data = read_bytes(bytes, pos, len)?.to_vec();
            Ok((MsgPackValue::Ext { type_id, data }, 6 + len))
        }
        // Float 32 / 64
        0xCA => {
            let slice = read_bytes(bytes, pos, 4)?;
            let v = f32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]);
            Ok((MsgPackValue::Float(f64::from(v)), 5))
        }
        0xCB => {
            let slice = read_bytes(bytes, pos, 8)?;
            let v = f64::from_be_bytes([
                slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
            ]);
            Ok((MsgPackValue::Float(v), 9))
        }
        // UInt 8/16/32/64
        0xCC => Ok((MsgPackValue::UInt(u64::from(read_u8(bytes, pos)?)), 2)),
        0xCD => Ok((MsgPackValue::UInt(u64::from(read_u16_be(bytes, pos)?)), 3)),
        0xCE => Ok((MsgPackValue::UInt(u64::from(read_u32_be(bytes, pos)?)), 5)),
        0xCF => {
            let slice = read_bytes(bytes, pos, 8)?;
            let v = u64::from_be_bytes([
                slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
            ]);
            Ok((MsgPackValue::UInt(v), 9))
        }
        // Int 8/16/32/64
        0xD0 => Ok((MsgPackValue::Int(i64::from(read_u8(bytes, pos)? as i8)), 2)),
        0xD1 => {
            let slice = read_bytes(bytes, pos, 2)?;
            Ok((
                MsgPackValue::Int(i64::from(i16::from_be_bytes([slice[0], slice[1]]))),
                3,
            ))
        }
        0xD2 => {
            let slice = read_bytes(bytes, pos, 4)?;
            Ok((
                MsgPackValue::Int(i64::from(i32::from_be_bytes([
                    slice[0], slice[1], slice[2], slice[3],
                ]))),
                5,
            ))
        }
        0xD3 => {
            let slice = read_bytes(bytes, pos, 8)?;
            let v = i64::from_be_bytes([
                slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
            ]);
            Ok((MsgPackValue::Int(v), 9))
        }
        // Fixext 1/2/4/8/16
        0xD4..=0xD8 => {
            let len = 1usize << (marker - 0xD4);
            let type_id = read_u8(bytes, pos)? as i8;
            pos += 1;
            let data = read_bytes(bytes, pos, len)?.to_vec();
            Ok((MsgPackValue::Ext { type_id, data }, 2 + len))
        }
        // Str 8/16/32
        0xD9 => {
            let len = usize::from(read_u8(bytes, pos)?);
            pos += 1;
            check_len(len, max_frame_bytes)?;
            let slice = read_bytes(bytes, pos, len)?;
            Ok((
                MsgPackValue::Str(String::from_utf8_lossy(slice).into_owned()),
                2 + len,
            ))
        }
        0xDA => {
            let len = usize::from(read_u16_be(bytes, pos)?);
            pos += 2;
            check_len(len, max_frame_bytes)?;
            let slice = read_bytes(bytes, pos, len)?;
            Ok((
                MsgPackValue::Str(String::from_utf8_lossy(slice).into_owned()),
                3 + len,
            ))
        }
        0xDB => {
            let len = read_u32_be(bytes, pos)? as usize;
            pos += 4;
            check_len(len, max_frame_bytes)?;
            let slice = read_bytes(bytes, pos, len)?;
            Ok((
                MsgPackValue::Str(String::from_utf8_lossy(slice).into_owned()),
                5 + len,
            ))
        }
        // Array 16/32
        0xDC => {
            let count = usize::from(read_u16_be(bytes, pos)?);
            pos += 2;
            decode_array_items(bytes, pos, count, depth + 1, max_frame_bytes)
                .map(|(a, end)| (a, end - offset))
        }
        0xDD => {
            let count = read_u32_be(bytes, pos)? as usize;
            pos += 4;
            decode_array_items(bytes, pos, count, depth + 1, max_frame_bytes)
                .map(|(a, end)| (a, end - offset))
        }
        // Map 16/32
        0xDE => {
            let count = usize::from(read_u16_be(bytes, pos)?);
            pos += 2;
            decode_map_entries(bytes, pos, count, depth + 1, max_frame_bytes)
                .map(|(m, end)| (m, end - offset))
        }
        0xDF => {
            let count = read_u32_be(bytes, pos)? as usize;
            pos += 4;
            decode_map_entries(bytes, pos, count, depth + 1, max_frame_bytes)
                .map(|(m, end)| (m, end - offset))
        }
        // Negative fixint (0xE0..=0xFF)
        0xE0..=0xFF => Ok((MsgPackValue::Int(i64::from(marker as i8)), 1)),
    }
}

fn check_len(len: usize, max_frame_bytes: usize) -> Result<(), MsgPackDecodeError> {
    if len > max_frame_bytes {
        return Err(MsgPackDecodeError::Invalid(format!(
            "MessagePack payload size {len} exceeds max_frame_size {max_frame_bytes}"
        )));
    }
    Ok(())
}

fn decode_array_items(
    bytes: &[u8],
    mut pos: usize,
    count: usize,
    depth: usize,
    max_frame_bytes: usize,
) -> Result<(MsgPackValue, usize), MsgPackDecodeError> {
    check_len(count, max_frame_bytes)?;
    let mut items = Vec::with_capacity(count.min(256));
    for _ in 0..count {
        let (val, consumed) = decode_at(bytes, pos, depth, max_frame_bytes)?;
        items.push(val);
        pos += consumed;
    }
    Ok((MsgPackValue::Array(items), pos))
}

fn decode_map_entries(
    bytes: &[u8],
    mut pos: usize,
    count: usize,
    depth: usize,
    max_frame_bytes: usize,
) -> Result<(MsgPackValue, usize), MsgPackDecodeError> {
    check_len(count, max_frame_bytes)?;
    let mut map = BTreeMap::new();
    for _ in 0..count {
        let (key_val, key_len) = decode_at(bytes, pos, depth, max_frame_bytes)?;
        pos += key_len;
        let (val, val_len) = decode_at(bytes, pos, depth, max_frame_bytes)?;
        pos += val_len;
        map.insert(decode_map_key(key_val), val);
    }
    Ok((MsgPackValue::Map(map), pos))
}

#[cfg(test)]
pub fn encode_msgpack_value(value: &MsgPackValue) -> Vec<u8> {
    let mut out = Vec::new();
    encode_into(value, &mut out);
    out
}

#[cfg(test)]
fn encode_into(value: &MsgPackValue, out: &mut Vec<u8>) {
    match value {
        MsgPackValue::Nil => out.push(0xC0),
        MsgPackValue::Bool(false) => out.push(0xC2),
        MsgPackValue::Bool(true) => out.push(0xC3),
        MsgPackValue::UInt(u) => {
            if *u <= 0x7F {
                out.push(*u as u8);
            } else if let Ok(v) = u8::try_from(*u) {
                out.push(0xCC);
                out.push(v);
            } else if let Ok(v) = u16::try_from(*u) {
                out.push(0xCD);
                out.extend_from_slice(&v.to_be_bytes());
            } else if let Ok(v) = u32::try_from(*u) {
                out.push(0xCE);
                out.extend_from_slice(&v.to_be_bytes());
            } else {
                out.push(0xCF);
                out.extend_from_slice(&u.to_be_bytes());
            }
        }
        MsgPackValue::Int(i) => {
            if (-32..=127).contains(i) {
                out.push(*i as i8 as u8);
            } else if let Ok(v) = i8::try_from(*i) {
                out.push(0xD0);
                out.push(v as u8);
            } else if let Ok(v) = i16::try_from(*i) {
                out.push(0xD1);
                out.extend_from_slice(&v.to_be_bytes());
            } else if let Ok(v) = i32::try_from(*i) {
                out.push(0xD2);
                out.extend_from_slice(&v.to_be_bytes());
            } else {
                out.push(0xD3);
                out.extend_from_slice(&i.to_be_bytes());
            }
        }
        MsgPackValue::Float(f) => {
            out.push(0xCB);
            out.extend_from_slice(&f.to_be_bytes());
        }
        MsgPackValue::Str(s) => {
            let bytes = s.as_bytes();
            if bytes.len() <= 31 {
                out.push(0xA0 | (bytes.len() as u8));
            } else if let Ok(len) = u8::try_from(bytes.len()) {
                out.push(0xD9);
                out.push(len);
            } else {
                out.push(0xDA);
                out.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
            }
            out.extend_from_slice(bytes);
        }
        MsgPackValue::Bin(b) => {
            if let Ok(len) = u8::try_from(b.len()) {
                out.push(0xC4);
                out.push(len);
            } else {
                out.push(0xC5);
                out.extend_from_slice(&(b.len() as u16).to_be_bytes());
            }
            out.extend_from_slice(b);
        }
        MsgPackValue::Array(items) => {
            if items.len() <= 15 {
                out.push(0x90 | (items.len() as u8));
            } else {
                out.push(0xDC);
                out.extend_from_slice(&(items.len() as u16).to_be_bytes());
            }
            for item in items {
                encode_into(item, out);
            }
        }
        MsgPackValue::Map(map) => {
            if map.len() <= 15 {
                out.push(0x80 | (map.len() as u8));
            } else {
                out.push(0xDE);
                out.extend_from_slice(&(map.len() as u16).to_be_bytes());
            }
            for (k, v) in map {
                encode_into(&MsgPackValue::Str(k.clone()), out);
                encode_into(v, out);
            }
        }
        MsgPackValue::Ext { type_id, data } => {
            out.push(0xC7);
            out.push(data.len() as u8);
            out.push(*type_id as u8);
            out.extend_from_slice(data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_msgpack_roundtrip_map_and_primitives() {
        let mut inner = BTreeMap::new();
        inner.insert("temp".to_string(), MsgPackValue::Float(24.5));
        inner.insert("ok".to_string(), MsgPackValue::Bool(true));
        inner.insert("delta".to_string(), MsgPackValue::Int(-12));
        inner.insert("seq".to_string(), MsgPackValue::UInt(300));
        inner.insert(
            "tags".to_string(),
            MsgPackValue::Array(vec![
                MsgPackValue::Str("sensor".into()),
                MsgPackValue::Bin(vec![0xAA, 0x55]),
            ]),
        );

        let value = MsgPackValue::Map(inner);
        let encoded = encode_msgpack_value(&value);
        let (decoded, consumed) = decode_msgpack_value(&encoded, 4096).unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded, value);
    }

    #[test]
    fn test_msgpack_incomplete_and_invalid_distinction() {
        // Incomplete fixmap with 1 pair expected
        assert_eq!(
            decode_msgpack_value(&[0x81, 0xA1, b'a'], 4096),
            Err(MsgPackDecodeError::Incomplete)
        );
        // Invalid reserved byte 0xC1
        assert!(matches!(
            decode_msgpack_value(&[0xC1], 4096),
            Err(MsgPackDecodeError::Invalid(_))
        ));
    }

    #[test]
    fn test_msgpack_all_primitive_and_ext_types() {
        let items = vec![
            MsgPackValue::Nil,
            MsgPackValue::Bool(false),
            MsgPackValue::Bool(true),
            MsgPackValue::Int(-1),
            MsgPackValue::Int(-1000),
            MsgPackValue::Int(100_000),
            MsgPackValue::UInt(42),
            MsgPackValue::UInt(65_535),
            MsgPackValue::UInt(1_000_000),
            MsgPackValue::Float(12.25),
            MsgPackValue::Str("hello".into()),
            MsgPackValue::Bin(vec![1, 2, 3, 4]),
            MsgPackValue::Ext {
                type_id: 7,
                data: vec![0xDE, 0xAD],
            },
        ];
        let arr = MsgPackValue::Array(items);
        let encoded = encode_msgpack_value(&arr);
        let (decoded, consumed) = decode_msgpack_value(&encoded, 4096).unwrap();
        assert_eq!(consumed, encoded.len());
        assert_eq!(decoded, arr);
    }

    #[test]
    fn test_msgpack_guards_depth_and_max_frame_size() {
        // Depth > MAX_RECURSION_DEPTH (34 nested 1-element arrays)
        let deep = vec![0x91; 35];
        assert!(matches!(
            decode_msgpack_value(&deep, 4096),
            Err(MsgPackDecodeError::Invalid(_))
        ));

        // Payload length exceeding max_frame_bytes
        let oversized_bin = vec![0xC4, 0x20]; // bin8 len=32
        assert!(matches!(
            decode_msgpack_value(&oversized_bin, 16),
            Err(MsgPackDecodeError::Invalid(_))
        ));
    }
}
