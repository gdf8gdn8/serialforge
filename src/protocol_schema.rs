//! Declarative TOML Protocol Schema, stream framer, field dissector, MessagePack integration,
//! and optional sandboxed Rhai frame decoder hooks.

use crate::modbus::modbus_crc16;
use crate::msgpack::{
    MsgPackDecodeError,
    MsgPackValue,
    decode_msgpack_value,
};
use chrono::{
    DateTime,
    Local,
};
use rhai::{
    AST,
    Dynamic,
    Engine,
    Map,
    OptimizationLevel,
    Scope,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::collections::{
    BTreeMap,
    VecDeque,
};
use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Endianness {
    #[default]
    Little,
    Big,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SchemaFramingMode {
    #[default]
    HeaderLength,
    Delimiter,
    Fixed,
    Msgpack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumType {
    #[default]
    None,
    Xor8,
    Crc8Ccitt,
    Crc16Modbus,
    Crc16Ccitt,
    Crc32,
    Rhai,
}

impl ChecksumType {
    #[must_use]
    pub fn byte_len(self) -> usize {
        match self {
            Self::None => 0,
            Self::Xor8 | Self::Crc8Ccitt | Self::Rhai => 1,
            Self::Crc16Modbus | Self::Crc16Ccitt => 2,
            Self::Crc32 => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumPosition {
    #[default]
    Trailing,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChecksumRange {
    #[default]
    AllExceptCrc,
    AfterPreamble,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    F32,
    F64,
    Bool,
    Bytes,
    #[serde(alias = "string")]
    Utf8,
    Msgpack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolMeta {
    pub name: String,
    #[serde(default)]
    pub endianness: Endianness,
}

fn default_length_size() -> usize {
    1
}

fn default_max_frame_size() -> usize {
    4096
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FramingSpec {
    #[serde(default)]
    pub mode: SchemaFramingMode,
    #[serde(default)]
    pub preamble: Vec<u8>,
    #[serde(default)]
    pub delimiter: Vec<u8>,
    #[serde(default)]
    pub fixed_size: Option<usize>,
    #[serde(default)]
    pub length_offset: usize,
    #[serde(default = "default_length_size")]
    pub length_size: usize,
    #[serde(default)]
    pub length_endianness: Option<Endianness>,
    #[serde(default)]
    pub length_includes_header: bool,
    #[serde(default)]
    pub length_includes_crc: bool,
    #[serde(default = "default_max_frame_size")]
    pub max_frame_size: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChecksumSpec {
    #[serde(rename = "type", default)]
    pub kind: ChecksumType,
    #[serde(default)]
    pub position: ChecksumPosition,
    #[serde(default)]
    pub endianness: Option<Endianness>,
    #[serde(default)]
    pub range: ChecksumRange,
    #[serde(default)]
    pub rhai_fn: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BitFieldSpec {
    pub name: String,
    pub mask: u64,
    #[serde(default)]
    pub shift: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldSpec {
    pub name: String,
    pub offset: usize,
    #[serde(rename = "type")]
    pub field_type: FieldType,
    #[serde(default)]
    pub endianness: Option<Endianness>,
    #[serde(default)]
    pub length: Option<usize>,
    #[serde(default)]
    pub length_from: Option<String>,
    #[serde(rename = "enum", default)]
    pub enum_map: Option<BTreeMap<String, String>>,
    #[serde(default)]
    pub bits: Option<Vec<BitFieldSpec>>,
    #[serde(default)]
    pub scale: Option<f64>,
    #[serde(default)]
    pub bias: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HooksSpec {
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default)]
    pub inline_script: Option<String>,
    #[serde(default)]
    pub on_frame: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolSchema {
    pub protocol: ProtocolMeta,
    pub framing: FramingSpec,
    #[serde(default)]
    pub checksum: ChecksumSpec,
    #[serde(default)]
    pub fields: Vec<FieldSpec>,
    #[serde(default)]
    pub hooks: Option<HooksSpec>,
}

impl ProtocolSchema {
    pub fn from_toml_str(src: &str) -> Result<Self, String> {
        let schema: Self = toml::from_str(src).map_err(|e| format!("TOML parse error: {e}"))?;
        schema.validate()?;
        Ok(schema)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.protocol.name.trim().is_empty() {
            return Err("protocol.name cannot be empty".into());
        }
        if self.framing.max_frame_size == 0 {
            return Err("framing.max_frame_size must be > 0".into());
        }
        match self.framing.mode {
            SchemaFramingMode::HeaderLength => {
                if !matches!(self.framing.length_size, 1 | 2 | 4) {
                    return Err(format!(
                        "framing.length_size must be 1, 2, or 4 (got {})",
                        self.framing.length_size
                    ));
                }
                let header_end = self
                    .framing
                    .length_offset
                    .saturating_add(self.framing.length_size);
                if header_end > self.framing.max_frame_size {
                    return Err("framing length field exceeds max_frame_size".into());
                }
                if self.framing.length_offset < self.framing.preamble.len() {
                    return Err("framing.length_offset overlaps framing.preamble".into());
                }
            }
            SchemaFramingMode::Fixed => {
                let size = self
                    .framing
                    .fixed_size
                    .ok_or_else(|| "framing.fixed_size is required in fixed mode".to_string())?;
                if size == 0 || size > self.framing.max_frame_size {
                    return Err("framing.fixed_size must be between 1 and max_frame_size".into());
                }
            }
            SchemaFramingMode::Delimiter => {
                if self.framing.delimiter.is_empty() && self.framing.preamble.is_empty() {
                    return Err(
                        "framing.delimiter or framing.preamble is required in delimiter mode"
                            .into(),
                    );
                }
            }
            SchemaFramingMode::Msgpack => {}
        }

        for field in &self.fields {
            if let Some(scale) = field.scale
                && !scale.is_finite()
            {
                return Err(format!("field '{}' has non-finite scale", field.name));
            }
            if let Some(bias) = field.bias
                && !bias.is_finite()
            {
                return Err(format!("field '{}' has non-finite bias", field.name));
            }
            if let Some(ref bits) = field.bits {
                for bit in bits {
                    if bit.shift >= 64 {
                        return Err(format!(
                            "field '{}' bit '{}' shift must be < 64",
                            field.name, bit.name
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    #[must_use]
    pub fn effective_crc_len(&self) -> usize {
        match self.checksum.position {
            ChecksumPosition::None => 0,
            ChecksumPosition::Trailing => self.checksum.kind.byte_len(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldValue {
    Null,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    Array(Vec<Self>),
    Map(BTreeMap<String, Self>),
}

impl FieldValue {
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::UInt(u) => Some(*u),
            Self::Int(i) if *i >= 0 => Some(*i as u64),
            Self::Bool(b) => Some(u64::from(*b)),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(f) => Some(*f),
            Self::Int(i) => Some(*i as f64),
            Self::UInt(u) => Some(*u as f64),
            _ => None,
        }
    }

    fn from_msgpack(val: MsgPackValue) -> Self {
        match val {
            MsgPackValue::Nil => Self::Null,
            MsgPackValue::Bool(b) => Self::Bool(b),
            MsgPackValue::Int(i) => Self::Int(i),
            MsgPackValue::UInt(u) => Self::UInt(u),
            MsgPackValue::Float(f) => Self::Float(f),
            MsgPackValue::Str(s) => Self::Str(s),
            MsgPackValue::Bin(b) => Self::Bytes(b),
            MsgPackValue::Array(items) => {
                Self::Array(items.into_iter().map(Self::from_msgpack).collect())
            }
            MsgPackValue::Map(map) => Self::Map(
                map.into_iter()
                    .map(|(k, v)| (k, Self::from_msgpack(v)))
                    .collect(),
            ),
            MsgPackValue::Ext { data, .. } => Self::Bytes(data),
        }
    }

    fn to_rhai(&self) -> Dynamic {
        match self {
            Self::Null => Dynamic::UNIT,
            Self::Bool(b) => Dynamic::from(*b),
            Self::Int(i) => Dynamic::from(*i),
            Self::UInt(u) => i64::try_from(*u)
                .map(Dynamic::from)
                .unwrap_or_else(|_| Dynamic::from(*u as f64)),
            Self::Float(f) => Dynamic::from(*f),
            Self::Str(s) => Dynamic::from(s.clone()),
            Self::Bytes(b) => {
                let arr: rhai::Array = b
                    .iter()
                    .map(|&byte| Dynamic::from(i64::from(byte)))
                    .collect();
                Dynamic::from(arr)
            }
            Self::Array(items) => {
                let arr: rhai::Array = items.iter().map(Self::to_rhai).collect();
                Dynamic::from(arr)
            }
            Self::Map(map) => {
                let mut rhai_map = Map::new();
                for (k, v) in map {
                    rhai_map.insert(k.clone().into(), v.to_rhai());
                }
                Dynamic::from(rhai_map)
            }
        }
    }

    fn from_rhai(val: Dynamic) -> Self {
        if val.is_unit() {
            Self::Null
        } else if let Ok(b) = val.as_bool() {
            Self::Bool(b)
        } else if let Ok(i) = val.as_int() {
            Self::Int(i)
        } else if let Ok(f) = val.as_float() {
            Self::Float(f)
        } else if let Ok(s) = val.clone().into_string() {
            Self::Str(s)
        } else if let Some(arr) = val.clone().try_cast::<rhai::Array>() {
            Self::Array(arr.into_iter().map(Self::from_rhai).collect())
        } else if let Some(map) = val.try_cast::<Map>() {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                out.insert(k.to_string(), Self::from_rhai(v));
            }
            Self::Map(out)
        } else {
            Self::Null
        }
    }
}

impl fmt::Display for FieldValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Null => f.write_str("null"),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Int(i) => write!(f, "{i}"),
            Self::UInt(u) => write!(f, "{u}"),
            Self::Float(v) => {
                if (v.fract()).abs() < 1e-6 {
                    write!(f, "{v:.1}")
                } else {
                    write!(f, "{v:.3}")
                }
            }
            Self::Str(s) => write!(f, "{s}"),
            Self::Bytes(b) => {
                let hex: Vec<String> = b.iter().map(|byte| format!("{byte:02X}")).collect();
                write!(f, "{}", hex.join(" "))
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
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DecodedField {
    pub name: String,
    pub value: FieldValue,
    pub display: String,
    pub unit: Option<String>,
    pub byte_range: Option<(usize, usize)>,
}

struct ChecksumResult {
    valid: bool,
    expected: Option<u64>,
    actual: Option<u64>,
    range: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct DecodedFrame {
    pub timestamp: DateTime<Local>,
    pub raw_bytes: Vec<u8>,
    pub crc_valid: bool,
    pub crc_expected: Option<u64>,
    pub crc_actual: Option<u64>,
    pub header_range: Option<(usize, usize)>,
    pub crc_range: Option<(usize, usize)>,
    pub fields: Vec<DecodedField>,
    pub hook_output: BTreeMap<String, FieldValue>,
    pub hook_annotation: Option<String>,
}

impl DecodedFrame {
    /// Returns all numeric fields (including numeric Rhai hook outputs) as `(name, f64)` pairs
    /// for direct consumption by tables and `egui_plot` telemetry series without string re-parsing.
    #[allow(dead_code)]
    #[must_use]
    pub fn numeric_fields(&self) -> Vec<(&str, f64)> {
        let mut out = Vec::new();
        for field in &self.fields {
            if let Some(val) = field.value.as_f64() {
                out.push((field.name.as_str(), val));
            }
        }
        for (k, v) in &self.hook_output {
            if let Some(val) = v.as_f64() {
                out.push((k.as_str(), val));
            }
        }
        out
    }
}

pub struct CompiledProtocolHooks {
    engine: Engine,
    ast: AST,
    on_frame: Option<String>,
}

impl CompiledProtocolHooks {
    pub fn compile(
        schema: &ProtocolSchema,
        schema_dir: Option<&Path>,
    ) -> Result<Option<Self>, String> {
        let Some(ref hooks) = schema.hooks else {
            return Ok(None);
        };

        let script_src = if let Some(ref inline) = hooks.inline_script
            && !inline.trim().is_empty()
        {
            inline.clone()
        } else if let Some(ref rel_path) = hooks.script
            && !rel_path.trim().is_empty()
        {
            let full_path = match schema_dir {
                Some(dir) => dir.join(rel_path),
                None => Path::new(rel_path).to_path_buf(),
            };
            std::fs::read_to_string(&full_path)
                .map_err(|e| format!("Failed to read hook script '{}': {e}", full_path.display()))?
        } else {
            return Ok(None);
        };

        let mut engine = Engine::new();
        engine.set_optimization_level(OptimizationLevel::Simple);
        engine.set_max_operations(20_000);
        engine.set_max_call_levels(16);

        let ast = engine
            .compile(&script_src)
            .map_err(|e| format!("Rhai hook compile error: {e}"))?;

        Ok(Some(Self {
            engine,
            ast,
            on_frame: hooks.on_frame.clone(),
        }))
    }

    pub fn invoke_on_frame(
        &self,
        raw_bytes: &[u8],
        crc_ok: bool,
        fields: &[DecodedField],
    ) -> Result<(BTreeMap<String, FieldValue>, Option<String>), String> {
        let Some(ref fn_name) = self.on_frame else {
            return Ok((BTreeMap::new(), None));
        };

        let mut field_map = Map::new();
        for field in fields {
            field_map.insert(field.name.clone().into(), field.value.to_rhai());
        }

        let raw_arr: rhai::Array = raw_bytes
            .iter()
            .map(|&b| Dynamic::from(i64::from(b)))
            .collect();

        let mut frame_arg = Map::new();
        frame_arg.insert("raw".into(), Dynamic::from(raw_arr));
        frame_arg.insert("crc_ok".into(), Dynamic::from(crc_ok));
        frame_arg.insert("fields".into(), Dynamic::from(field_map));

        let mut scope = Scope::new();
        let res: Dynamic = self
            .engine
            .call_fn(&mut scope, &self.ast, fn_name, (frame_arg,))
            .map_err(|e| format!("Rhai hook '{fn_name}' error: {e}"))?;

        let mut hook_output = BTreeMap::new();
        let mut annotation = None;
        if let Some(map) = res.try_cast::<Map>() {
            for (k, v) in map {
                let key = k.to_string();
                let val = FieldValue::from_rhai(v);
                if key == "annotation"
                    && let FieldValue::Str(ref s) = val
                {
                    annotation = Some(s.clone());
                }
                hook_output.insert(key, val);
            }
        }
        Ok((hook_output, annotation))
    }

    pub fn invoke_checksum(&self, fn_name: &str, data: &[u8]) -> Result<u64, String> {
        let raw_arr: rhai::Array = data.iter().map(|&b| Dynamic::from(i64::from(b))).collect();
        let mut scope = Scope::new();
        let res: Dynamic = self
            .engine
            .call_fn(&mut scope, &self.ast, fn_name, (raw_arr,))
            .map_err(|e| format!("Rhai checksum '{fn_name}' error: {e}"))?;
        res.as_int()
            .map(|i| i as u64)
            .map_err(|_| "Rhai checksum function must return an integer".into())
    }
}

pub struct ProtocolFramer {
    schema: ProtocolSchema,
    hooks: Option<CompiledProtocolHooks>,
    buffer: VecDeque<u8>,
}

impl ProtocolFramer {
    pub fn new(schema: ProtocolSchema, schema_dir: Option<&Path>) -> Result<Self, String> {
        schema.validate()?;
        let hooks = CompiledProtocolHooks::compile(&schema, schema_dir)?;
        Ok(Self {
            schema,
            hooks,
            buffer: VecDeque::new(),
        })
    }

    #[must_use]
    pub fn schema(&self) -> &ProtocolSchema {
        &self.schema
    }

    /// Feeds incoming bytes into the stream buffer and returns all complete decoded frames.
    /// Automatically resynchronizes past noise bytes on bad preambles, oversized lengths, or bad CRCs.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<DecodedFrame> {
        self.buffer.extend(chunk);
        let mut frames = Vec::new();

        loop {
            if self.buffer.is_empty() {
                break;
            }
            match self.schema.framing.mode {
                SchemaFramingMode::HeaderLength => {
                    if !self.try_extract_header_length(&mut frames) {
                        break;
                    }
                }
                SchemaFramingMode::Fixed => {
                    let size = self.schema.framing.fixed_size.unwrap_or(1).max(1);
                    if self.buffer.len() < size {
                        break;
                    }
                    let packet: Vec<u8> = self.buffer.drain(0..size).collect();
                    frames.push(self.decode_packet(&packet));
                }
                SchemaFramingMode::Delimiter => {
                    if !self.try_extract_delimiter(&mut frames) {
                        break;
                    }
                }
                SchemaFramingMode::Msgpack => {
                    if !self.try_extract_msgpack(&mut frames) {
                        break;
                    }
                }
            }
        }

        // Prevent unbounded growth on endless garbage streams
        let max_keep = self.schema.framing.max_frame_size.saturating_mul(2);
        if self.buffer.len() > max_keep {
            let excess = self.buffer.len() - max_keep;
            self.buffer.drain(0..excess);
        }

        frames
    }

    fn try_extract_header_length(&mut self, out: &mut Vec<DecodedFrame>) -> bool {
        let preamble = &self.schema.framing.preamble;
        if !preamble.is_empty() {
            let pos_opt = self
                .buffer
                .make_contiguous()
                .windows(preamble.len())
                .position(|w| w == preamble.as_slice());
            let Some(pos) = pos_opt else {
                // Keep at most preamble.len() - 1 trailing bytes for split preamble boundary
                let keep = preamble.len().saturating_sub(1);
                if self.buffer.len() > keep {
                    let drop_n = self.buffer.len() - keep;
                    self.buffer.drain(0..drop_n);
                }
                return false;
            };
            if pos > 0 {
                self.buffer.drain(0..pos);
            }
        }

        let header_len = self
            .schema
            .framing
            .length_offset
            .saturating_add(self.schema.framing.length_size);
        if self.buffer.len() < header_len {
            return false;
        }

        let len_endian = self
            .schema
            .framing
            .length_endianness
            .unwrap_or(self.schema.protocol.endianness);
        let declared_len = read_uint(
            self.buffer.make_contiguous(),
            self.schema.framing.length_offset,
            self.schema.framing.length_size,
            len_endian,
        )
        .unwrap_or(0) as usize;

        let crc_len = self.schema.effective_crc_len();
        let mut total_len = declared_len;
        if !self.schema.framing.length_includes_header {
            total_len = total_len.saturating_add(header_len);
        }
        if !self.schema.framing.length_includes_crc {
            total_len = total_len.saturating_add(crc_len);
        }

        if total_len < header_len + crc_len || total_len > self.schema.framing.max_frame_size {
            // Invalid length header: advance past 1 byte to resync
            self.buffer.drain(0..1);
            return true;
        }

        if self.buffer.len() < total_len {
            return false;
        }

        let candidate: Vec<u8> = self.buffer.make_contiguous()[..total_len].to_vec();
        let decoded = self.decode_packet(&candidate);
        if !decoded.crc_valid && !preamble.is_empty() {
            // Check if a valid preamble appears inside the rejected slice to avoid losing a real frame
            self.buffer.drain(0..1);
            out.push(decoded);
            return true;
        }
        self.buffer.drain(0..total_len);
        out.push(decoded);
        true
    }

    fn try_extract_delimiter(&mut self, out: &mut Vec<DecodedFrame>) -> bool {
        let start_delim = &self.schema.framing.preamble;
        let end_delim = &self.schema.framing.delimiter;

        if !start_delim.is_empty() {
            let start_opt = self
                .buffer
                .make_contiguous()
                .windows(start_delim.len())
                .position(|w| w == start_delim.as_slice());
            let Some(start_pos) = start_opt else {
                let keep = start_delim.len().saturating_sub(1);
                if self.buffer.len() > keep {
                    let drop_n = self.buffer.len() - keep;
                    self.buffer.drain(0..drop_n);
                }
                return false;
            };
            if start_pos > 0 {
                self.buffer.drain(0..start_pos);
            }
        }

        let search_from = start_delim.len();
        if end_delim.is_empty() {
            return false;
        }
        if self.buffer.len() <= search_from {
            return false;
        }

        let rel_end_opt = self.buffer.make_contiguous()[search_from..]
            .windows(end_delim.len())
            .position(|w| w == end_delim.as_slice());
        let Some(rel_end) = rel_end_opt else {
            if self.buffer.len() > self.schema.framing.max_frame_size {
                self.buffer.drain(0..1);
                return true;
            }
            return false;
        };

        let end_idx = search_from + rel_end + end_delim.len();
        let packet: Vec<u8> = self.buffer.drain(0..end_idx).collect();
        if packet.len() <= self.schema.framing.max_frame_size {
            out.push(self.decode_packet(&packet));
        }
        true
    }

    fn try_extract_msgpack(&mut self, out: &mut Vec<DecodedFrame>) -> bool {
        let max_size = self.schema.framing.max_frame_size;
        match decode_msgpack_value(self.buffer.make_contiguous(), max_size) {
            Ok((_, consumed)) => {
                let packet: Vec<u8> = self.buffer.drain(0..consumed).collect();
                out.push(self.decode_packet(&packet));
                true
            }
            Err(MsgPackDecodeError::Incomplete) => false,
            Err(MsgPackDecodeError::Invalid(_)) => {
                self.buffer.drain(0..1);
                true
            }
        }
    }

    #[must_use]
    pub fn decode_packet(&self, packet: &[u8]) -> DecodedFrame {
        let crc_len = self.schema.effective_crc_len();
        let delim_tail = if self.schema.framing.mode == SchemaFramingMode::Delimiter {
            self.schema.framing.delimiter.len()
        } else {
            0
        };
        let crc_end = packet.len().saturating_sub(delim_tail);
        let body_end = crc_end.saturating_sub(crc_len);

        let crc = self.verify_checksum(packet, body_end, crc_end, crc_len);

        let header_end = match self.schema.framing.mode {
            SchemaFramingMode::HeaderLength => Some(
                self.schema
                    .framing
                    .length_offset
                    .saturating_add(self.schema.framing.length_size)
                    .min(body_end),
            ),
            SchemaFramingMode::Delimiter if !self.schema.framing.preamble.is_empty() => {
                Some(self.schema.framing.preamble.len().min(body_end))
            }
            _ => None,
        };
        let header_range = header_end.map(|end| (0, end));

        let mut fields = Vec::new();
        let mut decoded_by_name: BTreeMap<String, FieldValue> = BTreeMap::new();

        if self.schema.framing.mode == SchemaFramingMode::Msgpack && self.schema.fields.is_empty() {
            if let Ok((val, _)) =
                decode_msgpack_value(&packet[..body_end], self.schema.framing.max_frame_size)
            {
                let fval = FieldValue::from_msgpack(val);
                if let FieldValue::Map(ref map) = fval {
                    for (k, v) in map {
                        fields.push(DecodedField {
                            name: k.clone(),
                            display: v.to_string(),
                            value: v.clone(),
                            unit: None,
                            byte_range: Some((0, body_end)),
                        });
                    }
                } else {
                    fields.push(DecodedField {
                        name: "msgpack".into(),
                        display: fval.to_string(),
                        value: fval,
                        unit: None,
                        byte_range: Some((0, body_end)),
                    });
                }
            }
        } else {
            for spec in &self.schema.fields {
                if let Some(decoded) = self.decode_field(spec, packet, body_end, &decoded_by_name) {
                    decoded_by_name.insert(decoded.name.clone(), decoded.value.clone());
                    fields.push(decoded);
                }
            }
        }

        let (hook_output, hook_annotation) = if let Some(ref hooks) = self.hooks {
            hooks
                .invoke_on_frame(packet, crc.valid, &fields)
                .unwrap_or_else(|err| {
                    let mut m = BTreeMap::new();
                    m.insert("hook_error".into(), FieldValue::Str(err.clone()));
                    (m, Some(err))
                })
        } else {
            (BTreeMap::new(), None)
        };

        DecodedFrame {
            timestamp: Local::now(),
            raw_bytes: packet.to_vec(),
            crc_valid: crc.valid,
            crc_expected: crc.expected,
            crc_actual: crc.actual,
            header_range,
            crc_range: crc.range,
            fields,
            hook_output,
            hook_annotation,
        }
    }

    fn verify_checksum(
        &self,
        packet: &[u8],
        body_end: usize,
        crc_end: usize,
        crc_len: usize,
    ) -> ChecksumResult {
        if crc_len == 0 || self.schema.checksum.kind == ChecksumType::None {
            return ChecksumResult {
                valid: true,
                expected: None,
                actual: None,
                range: None,
            };
        }
        if crc_end < crc_len {
            return ChecksumResult {
                valid: false,
                expected: None,
                actual: None,
                range: None,
            };
        }

        let range_start = match self.schema.checksum.range {
            ChecksumRange::AllExceptCrc => 0,
            ChecksumRange::AfterPreamble => self.schema.framing.preamble.len().min(body_end),
        };
        let check_slice = &packet[range_start..body_end];
        let crc_endian = self
            .schema
            .checksum
            .endianness
            .unwrap_or(self.schema.protocol.endianness);
        let actual = read_uint(packet, body_end, crc_len, crc_endian);

        let expected = match self.schema.checksum.kind {
            ChecksumType::None => None,
            ChecksumType::Xor8 => Some(u64::from(check_slice.iter().fold(0u8, |acc, &b| acc ^ b))),
            ChecksumType::Crc8Ccitt => Some(u64::from(crc8_ccitt(check_slice))),
            ChecksumType::Crc16Modbus => Some(u64::from(modbus_crc16(check_slice))),
            ChecksumType::Crc16Ccitt => Some(u64::from(crc16_ccitt(check_slice))),
            ChecksumType::Crc32 => Some(u64::from(crc32_ieee(check_slice))),
            ChecksumType::Rhai => {
                if let Some(ref hooks) = self.hooks
                    && let Some(ref fn_name) = self.schema.checksum.rhai_fn
                {
                    hooks.invoke_checksum(fn_name, check_slice).ok()
                } else {
                    None
                }
            }
        };

        let valid = match (expected, actual) {
            (Some(exp), Some(act)) => exp == act,
            _ => false,
        };
        ChecksumResult {
            valid,
            expected,
            actual,
            range: Some((body_end, crc_end)),
        }
    }

    fn decode_field(
        &self,
        spec: &FieldSpec,
        packet: &[u8],
        body_end: usize,
        prior_fields: &BTreeMap<String, FieldValue>,
    ) -> Option<DecodedField> {
        if spec.offset >= body_end {
            return None;
        }
        let endian = spec.endianness.unwrap_or(self.schema.protocol.endianness);

        let resolve_var_len = || -> usize {
            if let Some(len) = spec.length {
                return len.min(body_end - spec.offset);
            }
            match spec.length_from.as_deref() {
                Some("dynamic_remaining") => body_end.saturating_sub(spec.offset),
                Some(field_name) => prior_fields
                    .get(field_name)
                    .and_then(FieldValue::as_u64)
                    .map(|v| (v as usize).min(body_end - spec.offset))
                    .unwrap_or(0),
                None => body_end.saturating_sub(spec.offset),
            }
        };

        let (raw_val, end_offset) = match spec.field_type {
            FieldType::U8 => (
                FieldValue::UInt(u64::from(*packet.get(spec.offset)?)),
                spec.offset + 1,
            ),
            FieldType::I8 => (
                FieldValue::Int(i64::from(*packet.get(spec.offset)? as i8)),
                spec.offset + 1,
            ),
            FieldType::Bool => (
                FieldValue::Bool(*packet.get(spec.offset)? != 0),
                spec.offset + 1,
            ),
            FieldType::U16 => {
                let v = read_uint(packet, spec.offset, 2, endian)?;
                (FieldValue::UInt(v), spec.offset + 2)
            }
            FieldType::I16 => {
                let bytes = packet.get(spec.offset..spec.offset + 2)?;
                let v = match endian {
                    Endianness::Little => i16::from_le_bytes([bytes[0], bytes[1]]),
                    Endianness::Big => i16::from_be_bytes([bytes[0], bytes[1]]),
                };
                (FieldValue::Int(i64::from(v)), spec.offset + 2)
            }
            FieldType::U32 => {
                let v = read_uint(packet, spec.offset, 4, endian)?;
                (FieldValue::UInt(v), spec.offset + 4)
            }
            FieldType::I32 => {
                let bytes = packet.get(spec.offset..spec.offset + 4)?;
                let v = match endian {
                    Endianness::Little => {
                        i32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                    }
                    Endianness::Big => i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                };
                (FieldValue::Int(i64::from(v)), spec.offset + 4)
            }
            FieldType::U64 => {
                let bytes = packet.get(spec.offset..spec.offset + 8)?;
                let arr: [u8; 8] = bytes.try_into().ok()?;
                let v = match endian {
                    Endianness::Little => u64::from_le_bytes(arr),
                    Endianness::Big => u64::from_be_bytes(arr),
                };
                (FieldValue::UInt(v), spec.offset + 8)
            }
            FieldType::I64 => {
                let bytes = packet.get(spec.offset..spec.offset + 8)?;
                let arr: [u8; 8] = bytes.try_into().ok()?;
                let v = match endian {
                    Endianness::Little => i64::from_le_bytes(arr),
                    Endianness::Big => i64::from_be_bytes(arr),
                };
                (FieldValue::Int(v), spec.offset + 8)
            }
            FieldType::F32 => {
                let bytes = packet.get(spec.offset..spec.offset + 4)?;
                let arr: [u8; 4] = bytes.try_into().ok()?;
                let v = match endian {
                    Endianness::Little => f32::from_le_bytes(arr),
                    Endianness::Big => f32::from_be_bytes(arr),
                };
                (FieldValue::Float(f64::from(v)), spec.offset + 4)
            }
            FieldType::F64 => {
                let bytes = packet.get(spec.offset..spec.offset + 8)?;
                let arr: [u8; 8] = bytes.try_into().ok()?;
                let v = match endian {
                    Endianness::Little => f64::from_le_bytes(arr),
                    Endianness::Big => f64::from_be_bytes(arr),
                };
                (FieldValue::Float(v), spec.offset + 8)
            }
            FieldType::Bytes => {
                let len = resolve_var_len();
                let end = (spec.offset + len).min(body_end);
                (FieldValue::Bytes(packet[spec.offset..end].to_vec()), end)
            }
            FieldType::Utf8 => {
                let len = resolve_var_len();
                let end = (spec.offset + len).min(body_end);
                let text = String::from_utf8_lossy(&packet[spec.offset..end])
                    .trim_end_matches('\0')
                    .to_string();
                (FieldValue::Str(text), end)
            }
            FieldType::Msgpack => {
                let len = resolve_var_len();
                let end = (spec.offset + len).min(body_end);
                match decode_msgpack_value(
                    &packet[spec.offset..end],
                    self.schema.framing.max_frame_size,
                ) {
                    Ok((mp_val, consumed)) => {
                        (FieldValue::from_msgpack(mp_val), spec.offset + consumed)
                    }
                    Err(_) => (FieldValue::Bytes(packet[spec.offset..end].to_vec()), end),
                }
            }
        };

        if end_offset > body_end {
            return None;
        }

        // Apply enum mapping -> bitfields -> scale/bias in order
        let (final_val, display) = if let Some(ref enum_map) = spec.enum_map
            && let Some(raw_int) = raw_val.as_u64()
        {
            let key = raw_int.to_string();
            if let Some(label) = enum_map.get(&key) {
                (
                    FieldValue::Str(label.clone()),
                    format!("{label} ({raw_int})"),
                )
            } else {
                (raw_val.clone(), format!("UNKNOWN({raw_int})"))
            }
        } else if let Some(ref bits) = spec.bits
            && let Some(raw_bits) = raw_val.as_u64()
        {
            let mut active_names = Vec::new();
            let mut bit_map = BTreeMap::new();
            for bit in bits {
                let flag_val = (raw_bits & bit.mask) >> bit.shift;
                let is_set = flag_val != 0;
                bit_map.insert(bit.name.clone(), FieldValue::Bool(is_set));
                if is_set {
                    active_names.push(bit.name.clone());
                }
            }
            let summary = if active_names.is_empty() {
                format!("none (0x{raw_bits:02X})")
            } else {
                format!("{} (0x{raw_bits:02X})", active_names.join("|"))
            };
            (FieldValue::Map(bit_map), summary)
        } else if (spec.scale.is_some() || spec.bias.is_some())
            && let Some(num) = raw_val.as_f64()
        {
            let scale = spec.scale.unwrap_or(1.0);
            let bias = spec.bias.unwrap_or(0.0);
            let scaled = num * scale + bias;
            let val = FieldValue::Float(scaled);
            let disp = match spec.unit {
                Some(ref unit) => format!("{val} {unit}"),
                None => val.to_string(),
            };
            (val, disp)
        } else {
            let disp = match spec.unit {
                Some(ref unit) => format!("{raw_val} {unit}"),
                None => raw_val.to_string(),
            };
            (raw_val, disp)
        };

        Some(DecodedField {
            name: spec.name.clone(),
            value: final_val,
            display,
            unit: spec.unit.clone(),
            byte_range: Some((spec.offset, end_offset)),
        })
    }
}

fn read_uint(bytes: &[u8], offset: usize, size: usize, endian: Endianness) -> Option<u64> {
    let slice = bytes.get(offset..offset + size)?;
    Some(match (size, endian) {
        (1, _) => u64::from(slice[0]),
        (2, Endianness::Little) => u64::from(u16::from_le_bytes([slice[0], slice[1]])),
        (2, Endianness::Big) => u64::from(u16::from_be_bytes([slice[0], slice[1]])),
        (4, Endianness::Little) => {
            u64::from(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
        }
        (4, Endianness::Big) => {
            u64::from(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
        }
        _ => return None,
    })
}

#[must_use]
pub fn crc8_ccitt(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            if (crc & 0x80) != 0 {
                crc = (crc << 1) ^ 0x07;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

#[must_use]
pub fn crc16_ccitt(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            if (crc & 0x8000) != 0 {
                crc = (crc << 1) ^ 0x1021;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

#[must_use]
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

pub const EXAMPLE_TELEMETRY_TOML: &str = r#"[protocol]
name = "sensor_telemetry_v1"
endianness = "little"

[framing]
mode = "header_length"
preamble = [0xAA, 0x55]
length_offset = 2
length_size = 1
length_includes_header = false
length_includes_crc = false
max_frame_size = 256

[checksum]
type = "crc16_modbus"
position = "trailing"
endianness = "little"
range = "after_preamble"

[[fields]]
name = "msg_type"
offset = 3
type = "u8"
enum = { 1 = "TELEMETRY", 2 = "ACK", 255 = "ERROR" }

[[fields]]
name = "flags"
offset = 4
type = "u8"
bits = [
  { name = "valid", mask = 0x01, shift = 0 },
  { name = "low_batt", mask = 0x02, shift = 1 },
]

[[fields]]
name = "temperature_c"
offset = 5
type = "i16"
scale = 0.01
bias = 0.0
unit = "C"

[[fields]]
name = "payload_hex"
offset = 7
length_from = "dynamic_remaining"
type = "bytes"

[hooks]
on_frame = "decode_frame"
inline_script = '''
fn decode_frame(frame) {
    let out = #{};
    let fields = frame.fields;
    if !frame.crc_ok {
        out.annotation = "CRC MISMATCH";
        return out;
    }
    if fields.msg_type == "TELEMETRY" {
        if fields.temperature_c > 85.0 {
            out.annotation = "OVERHEAT";
        }
        out.temp_f = fields.temperature_c * 1.8 + 32.0;
    }
    out
}
'''
"#;

pub const EXAMPLE_MSGPACK_TOML: &str = r#"[protocol]
name = "msgpack_telemetry"
endianness = "big"

[framing]
mode = "msgpack"
max_frame_size = 1024

[checksum]
type = "none"
position = "none"
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::msgpack::encode_msgpack_value;

    #[test]
    fn test_parse_example_toml_schemas() {
        let telemetry = ProtocolSchema::from_toml_str(EXAMPLE_TELEMETRY_TOML).unwrap();
        assert_eq!(telemetry.protocol.name, "sensor_telemetry_v1");
        assert_eq!(telemetry.fields.len(), 4);

        let mp = ProtocolSchema::from_toml_str(EXAMPLE_MSGPACK_TOML).unwrap();
        assert_eq!(mp.framing.mode, SchemaFramingMode::Msgpack);
    }

    #[test]
    fn test_header_length_stream_framer_crc_and_rhai_hook() {
        let schema = ProtocolSchema::from_toml_str(EXAMPLE_TELEMETRY_TOML).unwrap();
        let mut framer = ProtocolFramer::new(schema, None).unwrap();

        // Build frame:
        // [0xAA, 0x55] preamble
        // [0x06] length (msg_type + flags + temp(2) + payload(2) = 6)
        // [0x01] msg_type = TELEMETRY
        // [0x03] flags = valid | low_batt
        // [0x2A, 0x09] temp_raw = 2346 -> 23.46 C
        // [0xDE, 0xAD] payload_hex
        // CRC16 modbus over bytes[2..9]
        let mut frame = vec![0xAA, 0x55, 0x06, 0x01, 0x03, 0x2A, 0x09, 0xDE, 0xAD];
        let crc = modbus_crc16(&frame[2..]);
        frame.extend_from_slice(&crc.to_le_bytes());

        // Prepend noise bytes and feed in two split chunks
        let mut stream = vec![0x00, 0xFF, 0x12];
        stream.extend_from_slice(&frame);

        let first = framer.feed(&stream[..6]);
        assert!(first.is_empty());

        let decoded = framer.feed(&stream[6..]);
        assert_eq!(decoded.len(), 1);
        let pkt = &decoded[0];
        assert!(pkt.crc_valid);
        assert_eq!(pkt.fields[0].value, FieldValue::Str("TELEMETRY".into()));
        assert_eq!(pkt.fields[0].display, "TELEMETRY (1)");
        assert_eq!(
            pkt.fields[1].value,
            FieldValue::Map(BTreeMap::from([
                ("low_batt".into(), FieldValue::Bool(true)),
                ("valid".into(), FieldValue::Bool(true)),
            ]))
        );
        let temp = pkt.fields[2].value.as_f64().unwrap();
        assert!((temp - 23.46).abs() < 1e-6);
        assert_eq!(pkt.fields[3].value, FieldValue::Bytes(vec![0xDE, 0xAD]));

        let temp_f = pkt
            .hook_output
            .get("temp_f")
            .and_then(FieldValue::as_f64)
            .unwrap();
        assert!((temp_f - (23.46 * 1.8 + 32.0)).abs() < 1e-4);
    }

    #[test]
    fn test_msgpack_framed_stream_and_embedded_msgpack_field() {
        // 1. Standalone MessagePack framing mode
        let mp_schema = ProtocolSchema::from_toml_str(EXAMPLE_MSGPACK_TOML).unwrap();
        let mut framer = ProtocolFramer::new(mp_schema, None).unwrap();

        let mut payload_map = BTreeMap::new();
        payload_map.insert("node".into(), MsgPackValue::UInt(7));
        payload_map.insert("rssi".into(), MsgPackValue::Int(-62));
        let encoded = encode_msgpack_value(&MsgPackValue::Map(payload_map));

        // Prefix invalid 0xC1 byte to verify resync
        let mut stream = vec![0xC1];
        stream.extend_from_slice(&encoded);
        let frames = framer.feed(&stream);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].crc_valid);
        assert_eq!(frames[0].fields.len(), 2);
        assert_eq!(frames[0].fields[0].name, "node");
        assert_eq!(frames[0].fields[0].value, FieldValue::UInt(7));
        assert_eq!(frames[0].fields[1].name, "rssi");
        assert_eq!(frames[0].fields[1].value, FieldValue::Int(-62));

        // 2. Embedded msgpack field inside header_length + CRC8 frame
        let hybrid_toml = r#"
[protocol]
name = "hybrid_msgpack"
endianness = "big"

[framing]
mode = "header_length"
preamble = [0xAA]
length_offset = 1
length_size = 1
length_includes_header = false
length_includes_crc = false
max_frame_size = 256

[checksum]
type = "crc8_ccitt"
position = "trailing"
range = "all_except_crc"

[[fields]]
name = "body"
offset = 2
length_from = "dynamic_remaining"
type = "msgpack"
"#;
        let hybrid = ProtocolSchema::from_toml_str(hybrid_toml).unwrap();
        let mut hybrid_framer = ProtocolFramer::new(hybrid, None).unwrap();
        let mut pkt = vec![0xAA, encoded.len() as u8];
        pkt.extend_from_slice(&encoded);
        let crc = crc8_ccitt(&pkt);
        pkt.push(crc);

        let out = hybrid_framer.feed(&pkt);
        assert_eq!(out.len(), 1);
        assert!(out[0].crc_valid);
        assert_eq!(out[0].fields[0].name, "body");
        assert!(matches!(out[0].fields[0].value, FieldValue::Map(_)));
    }

    #[test]
    fn test_fixed_big_endian_utf8_and_f32_with_xor8() {
        let toml = r#"
[protocol]
name = "fixed_be_sensor"
endianness = "big"

[framing]
mode = "fixed"
fixed_size = 11
max_frame_size = 64

[checksum]
type = "xor8"
position = "trailing"
range = "all_except_crc"

[[fields]]
name = "tag"
offset = 0
length = 4
type = "utf8"

[[fields]]
name = "seq"
offset = 4
type = "u16"

[[fields]]
name = "voltage"
offset = 6
type = "f32"
unit = "V"
"#;
        let schema = ProtocolSchema::from_toml_str(toml).unwrap();
        let mut framer = ProtocolFramer::new(schema, None).unwrap();

        let mut pkt = Vec::new();
        pkt.extend_from_slice(b"OK\0\0");
        pkt.extend_from_slice(&0x1234u16.to_be_bytes());
        pkt.extend_from_slice(&3.3f32.to_be_bytes());
        let xor = pkt.iter().fold(0u8, |acc, &b| acc ^ b);
        pkt.push(xor);

        let frames = framer.feed(&pkt);
        assert_eq!(frames.len(), 1);
        let f = &frames[0];
        assert!(f.crc_valid);
        assert_eq!(f.fields[0].value, FieldValue::Str("OK".into()));
        assert_eq!(f.fields[1].value, FieldValue::UInt(0x1234));
        let v = f.fields[2].value.as_f64().unwrap();
        assert!((v - 3.3).abs() < 1e-5);
    }

    #[test]
    fn test_delimiter_framing_crc16_ccitt_and_length_from_field() {
        let toml = r#"
[protocol]
name = "delim_ccitt"
endianness = "big"

[framing]
mode = "delimiter"
preamble = [0x02]
delimiter = [0x03]
max_frame_size = 128

[checksum]
type = "crc16_ccitt"
position = "trailing"
endianness = "big"
range = "after_preamble"

[[fields]]
name = "plen"
offset = 1
type = "u8"

[[fields]]
name = "data"
offset = 2
length_from = "plen"
type = "bytes"
"#;
        let schema = ProtocolSchema::from_toml_str(toml).unwrap();
        let mut framer = ProtocolFramer::new(schema, None).unwrap();

        let mut pkt = vec![0x02, 0x02, 0xAA, 0xBB];
        let crc = crc16_ccitt(&pkt[1..]);
        pkt.extend_from_slice(&crc.to_be_bytes());
        pkt.push(0x03);

        // Include leading noise before STX (0x02)
        let mut stream = vec![0x99, 0x88];
        stream.extend_from_slice(&pkt);

        let frames = framer.feed(&stream);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].crc_valid);
        assert_eq!(frames[0].fields[0].value, FieldValue::UInt(2));
        assert_eq!(
            frames[0].fields[1].value,
            FieldValue::Bytes(vec![0xAA, 0xBB])
        );
    }

    #[test]
    fn test_corrupted_crc_and_rhai_annotation() {
        let schema = ProtocolSchema::from_toml_str(EXAMPLE_TELEMETRY_TOML).unwrap();
        let mut framer = ProtocolFramer::new(schema, None).unwrap();

        // Corrupt CRC on a valid frame
        let mut frame = vec![0xAA, 0x55, 0x06, 0x01, 0x01, 0x2A, 0x09, 0xDE, 0xAD];
        let crc = modbus_crc16(&frame[2..]) ^ 0xFFFF;
        frame.extend_from_slice(&crc.to_le_bytes());

        let frames = framer.feed(&frame);
        assert_eq!(frames.len(), 1);
        assert!(!frames[0].crc_valid);
        assert_eq!(frames[0].hook_annotation.as_deref(), Some("CRC MISMATCH"));
    }

    #[test]
    fn test_rhai_custom_checksum_and_crc32_helper() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);

        let toml = r#"
[protocol]
name = "rhai_csum_proto"
endianness = "little"

[framing]
mode = "fixed"
fixed_size = 4
max_frame_size = 32

[checksum]
type = "rhai"
position = "trailing"
range = "all_except_crc"
rhai_fn = "sum8"

[[fields]]
name = "a"
offset = 0
type = "u8"

[hooks]
inline_script = '''
fn sum8(bytes) {
    let s = 0;
    for b in bytes {
        s = (s + b) % 256;
    }
    s
}
'''
"#;
        let schema = ProtocolSchema::from_toml_str(toml).unwrap();
        let mut framer = ProtocolFramer::new(schema, None).unwrap();
        let frames = framer.feed(&[10, 20, 30, 60]);
        assert_eq!(frames.len(), 1);
        assert!(frames[0].crc_valid);
        assert_eq!(frames[0].crc_expected, Some(60));
    }

    #[test]
    fn test_schema_validation_errors() {
        // Empty protocol name
        let empty_name = r#"
[protocol]
name = "  "
[framing]
mode = "fixed"
fixed_size = 4
"#;
        assert!(ProtocolSchema::from_toml_str(empty_name).is_err());

        // Invalid length_size
        let bad_len_size = r#"
[protocol]
name = "bad"
[framing]
mode = "header_length"
length_offset = 0
length_size = 3
"#;
        assert!(ProtocolSchema::from_toml_str(bad_len_size).is_err());

        // Fixed mode without fixed_size
        let missing_fixed = r#"
[protocol]
name = "bad"
[framing]
mode = "fixed"
"#;
        assert!(ProtocolSchema::from_toml_str(missing_fixed).is_err());

        // Bit shift >= 64
        let bad_shift = r#"
[protocol]
name = "bad"
[framing]
mode = "fixed"
fixed_size = 4
[[fields]]
name = "flags"
offset = 0
type = "u8"
bits = [{ name = "x", mask = 1, shift = 64 }]
"#;
        assert!(ProtocolSchema::from_toml_str(bad_shift).is_err());
    }

    #[test]
    fn test_external_rhai_decoder_hook_overheat_and_error() {
        let toml_path = Path::new("scripts/sensor_telemetry.toml");
        let toml_src = std::fs::read_to_string(toml_path).unwrap();
        let schema = ProtocolSchema::from_toml_str(&toml_src).unwrap();
        let mut framer = ProtocolFramer::new(schema, toml_path.parent()).unwrap();

        // 1. Overheat TELEMETRY frame (90.00 C = 9000 = 0x2328)
        let mut hot_frame = vec![0xAA, 0x55, 0x05, 0x01, 0x01, 0x28, 0x23, 0x00];
        let crc = modbus_crc16(&hot_frame[2..]);
        hot_frame.extend_from_slice(&crc.to_le_bytes());

        let hot_out = framer.feed(&hot_frame);
        assert_eq!(hot_out.len(), 1);
        assert!(hot_out[0].crc_valid);
        assert_eq!(hot_out[0].hook_annotation.as_deref(), Some("OVERHEAT"));

        // 2. ERROR frame with error code at raw[8] == 42
        let mut err_frame = vec![0xAA, 0x55, 0x06, 0xFF, 0x00, 0x00, 0x00, 0x00, 42];
        let err_crc = modbus_crc16(&err_frame[2..]);
        err_frame.extend_from_slice(&err_crc.to_le_bytes());

        let err_out = framer.feed(&err_frame);
        assert_eq!(err_out.len(), 1);
        assert!(err_out[0].crc_valid);
        assert_eq!(
            err_out[0].hook_annotation.as_deref(),
            Some("Device error code: 42")
        );

        // 3. Short ERROR frame (raw.len() <= 8) -> error code -1
        let mut short_err = vec![0xAA, 0x55, 0x03, 0xFF, 0x00, 0x00];
        let short_crc = modbus_crc16(&short_err[2..]);
        short_err.extend_from_slice(&short_crc.to_le_bytes());

        let short_out = framer.feed(&short_err);
        assert_eq!(short_out.len(), 1);
        assert_eq!(
            short_out[0].hook_annotation.as_deref(),
            Some("Device error code: -1")
        );

        // 4. Normal TELEMETRY frame (20.00 C <= 85.0) -> no annotation, temp_f == 68.0
        let mut ok_frame = vec![0xAA, 0x55, 0x05, 0x01, 0x01, 0xD0, 0x07, 0x00];
        let ok_crc = modbus_crc16(&ok_frame[2..]);
        ok_frame.extend_from_slice(&ok_crc.to_le_bytes());

        let ok_out = framer.feed(&ok_frame);
        assert_eq!(ok_out.len(), 1);
        assert!(ok_out[0].crc_valid);
        assert_eq!(ok_out[0].hook_annotation, None);
        let temp_f = ok_out[0]
            .hook_output
            .get("temp_f")
            .and_then(FieldValue::as_f64)
            .unwrap();
        assert!((temp_f - 68.0).abs() < 1e-6);

        // 5. Corrupted CRC on external hook -> "CRC MISMATCH"
        let mut bad_frame = vec![0xAA, 0x55, 0x05, 0x01, 0x01, 0xD0, 0x07, 0x00, 0x00, 0x00];
        let bad_out = framer.feed(&bad_frame);
        assert_eq!(bad_out.len(), 1);
        assert!(!bad_out[0].crc_valid);
        assert_eq!(bad_out[0].hook_annotation.as_deref(), Some("CRC MISMATCH"));
        bad_frame.clear();
    }

    #[test]
    fn test_missing_external_rhai_hook_script_returns_error() {
        let toml = r#"
[protocol]
name = "missing_hook"
[framing]
mode = "fixed"
fixed_size = 4
[hooks]
script = "decoders/does_not_exist.rhai"
on_frame = "decode_frame"
"#;
        let schema = ProtocolSchema::from_toml_str(toml).unwrap();
        assert!(ProtocolFramer::new(schema, Some(Path::new("scripts"))).is_err());
    }

    #[test]
    fn test_decoded_frame_numeric_fields_for_plotter() {
        let schema = ProtocolSchema::from_toml_str(EXAMPLE_TELEMETRY_TOML).unwrap();
        let mut framer = ProtocolFramer::new(schema, None).unwrap();
        let mut frame = vec![0xAA, 0x55, 0x06, 0x01, 0x03, 0xE8, 0x03, 0x00, 0x00];
        let crc = modbus_crc16(&frame[2..]);
        frame.extend_from_slice(&crc.to_le_bytes());

        let decoded = framer.feed(&frame);
        assert_eq!(decoded.len(), 1);
        let nums = decoded[0].numeric_fields();
        assert!(
            nums.iter()
                .any(|&(k, v)| k == "temperature_c" && (v - 10.0).abs() < 1e-6)
        );
        assert!(
            nums.iter()
                .any(|&(k, v)| k == "temp_f" && (v - 50.0).abs() < 1e-6)
        );
        assert!(decoded[0].timestamp.timestamp() > 0);
    }
}
