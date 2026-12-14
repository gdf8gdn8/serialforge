//! Real-time telemetry parser and bounded multi-channel time-series store.

use eframe::egui::Color32;
use std::collections::{
    BTreeMap,
    VecDeque,
};

pub const DEFAULT_MAX_TELEMETRY_SAMPLES: usize = 2000;

const DEFAULT_PALETTE: [Color32; 8] = [
    Color32::from_rgb(59, 130, 246), // Blue
    Color32::from_rgb(16, 185, 129), // Emerald
    Color32::from_rgb(245, 158, 11), // Amber
    Color32::from_rgb(239, 68, 68),  // Red
    Color32::from_rgb(168, 85, 247), // Purple
    Color32::from_rgb(6, 182, 212),  // Cyan
    Color32::from_rgb(236, 72, 153), // Pink
    Color32::from_rgb(132, 204, 22), // Lime
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TelemetryParseMode {
    #[default]
    Auto,
    KeyValue,
    Csv,
}

impl TelemetryParseMode {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (KV / CSV)",
            Self::KeyValue => "Key=Value",
            Self::Csv => "CSV",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TelemetryChannel {
    pub name: String,
    pub visible: bool,
    pub color: Color32,
    pub samples: VecDeque<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TelemetryEol {
    #[default]
    Auto,
    Cr,
    Crlf,
    Lf,
}

impl TelemetryEol {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Cr => "CR (\\r)",
            Self::Crlf => "CRLF (\\r\\n)",
            Self::Lf => "LF (\\n)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ThresholdRule {
    pub channel: String,
    pub above: Option<f64>,
    pub below: Option<f64>,
    pub enabled: bool,
}

#[derive(Debug, Clone)]
pub struct ThresholdEvent {
    pub sample_index: usize,
    pub channel: String,
    pub value: f64,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct TelemetryStore {
    pub channels: BTreeMap<String, TelemetryChannel>,
    pub max_samples: usize,
    pub downsample_stride: usize,
    pub auto_scale: bool,
    pub manual_y_min: f64,
    pub manual_y_max: f64,
    pub eol_mode: TelemetryEol,
    pub thresholds: Vec<ThresholdRule>,
    pub threshold_events: VecDeque<ThresholdEvent>,
    line_buf: String,
    sample_counter: usize,
}

impl Default for TelemetryStore {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_TELEMETRY_SAMPLES)
    }
}

impl TelemetryStore {
    #[must_use]
    pub fn new(max_samples: usize) -> Self {
        Self {
            channels: BTreeMap::new(),
            max_samples: max_samples.max(10),
            downsample_stride: 1,
            auto_scale: true,
            manual_y_min: 0.0,
            manual_y_max: 100.0,
            eol_mode: TelemetryEol::Auto,
            thresholds: Vec::new(),
            threshold_events: VecDeque::new(),
            line_buf: String::new(),
            sample_counter: 0,
        }
    }

    pub fn clear(&mut self) {
        self.channels.clear();
        self.threshold_events.clear();
        self.line_buf.clear();
        self.sample_counter = 0;
    }

    pub fn feed_bytes(&mut self, bytes: &[u8], mode: TelemetryParseMode) {
        let text = String::from_utf8_lossy(bytes);
        self.line_buf.push_str(&text);

        loop {
            let next_split = match self.eol_mode {
                TelemetryEol::Lf => self.line_buf.find('\n').map(|pos| (pos, pos + 1)),
                TelemetryEol::Cr => self.line_buf.find('\r').map(|pos| (pos, pos + 1)),
                TelemetryEol::Crlf => self.line_buf.find("\r\n").map(|pos| (pos, pos + 2)),
                TelemetryEol::Auto => self.line_buf.find(['\r', '\n']).map(|pos| {
                    let end = if self.line_buf.as_bytes()[pos] == b'\r'
                        && self.line_buf.as_bytes().get(pos + 1) == Some(&b'\n')
                    {
                        pos + 2
                    } else {
                        pos + 1
                    };
                    (pos, end)
                }),
            };

            let Some((pos, drain_end)) = next_split else {
                break;
            };
            let line = self.line_buf[..pos].trim().to_string();
            self.line_buf.drain(..drain_end);
            if !line.is_empty() {
                let pairs = parse_telemetry_line(&line, mode);
                if !pairs.is_empty() {
                    self.push_sample_pairs(&pairs);
                }
            }
        }

        // Guard against unbounded line buffer on binary streams without newlines
        if self.line_buf.len() > 8192 {
            self.line_buf.clear();
        }
    }

    /// Extract all numeric fields (and numeric hook outputs) from a decoded protocol frame
    /// and record them as telemetry samples.
    pub fn push_decoded_frame(&mut self, frame: &crate::protocol_schema::DecodedFrame) {
        let pairs: Vec<(String, f64)> = frame
            .numeric_fields()
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        self.push_sample_pairs(&pairs);
    }

    pub fn push_sample_pairs(&mut self, pairs: &[(String, f64)]) {
        if pairs.is_empty() {
            return;
        }
        let stride = self.downsample_stride.max(1);
        let should_record = self.sample_counter.is_multiple_of(stride);
        self.sample_counter = self.sample_counter.wrapping_add(1);
        if !should_record {
            return;
        }

        for (name, val) in pairs {
            if !val.is_finite() {
                continue;
            }
            let next_color_idx = self.channels.len();
            let ch = self
                .channels
                .entry(name.clone())
                .or_insert_with(|| TelemetryChannel {
                    name: name.clone(),
                    visible: true,
                    color: DEFAULT_PALETTE[next_color_idx % DEFAULT_PALETTE.len()],
                    samples: VecDeque::with_capacity(self.max_samples.min(512)),
                });
            ch.samples.push_back(*val);
            while ch.samples.len() > self.max_samples {
                ch.samples.pop_front();
            }

            let sample_index = ch.samples.len().saturating_sub(1);
            for rule in &self.thresholds {
                if !rule.enabled || rule.channel != *name {
                    continue;
                }
                let triggered = rule.above.is_some_and(|max| *val > max)
                    || rule.below.is_some_and(|min| *val < min);
                if triggered {
                    let msg = format!("{name} = {val:.3} crossed threshold");
                    self.threshold_events.push_back(ThresholdEvent {
                        sample_index,
                        channel: name.clone(),
                        value: *val,
                        message: msg,
                    });
                    while self.threshold_events.len() > 200 {
                        self.threshold_events.pop_front();
                    }
                }
            }
        }
    }

    #[must_use]
    pub fn y_bounds(&self) -> (f64, f64) {
        if !self.auto_scale {
            let min = self.manual_y_min;
            let max = if self.manual_y_max > min {
                self.manual_y_max
            } else {
                min + 1.0
            };
            return (min, max);
        }

        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        for ch in self.channels.values() {
            if !ch.visible {
                continue;
            }
            for &v in &ch.samples {
                if v < min_v {
                    min_v = v;
                }
                if v > max_v {
                    max_v = v;
                }
            }
        }

        if !min_v.is_finite() || !max_v.is_finite() {
            return (0.0, 100.0);
        }
        if (max_v - min_v).abs() < 1e-9 {
            return (min_v - 1.0, max_v + 1.0);
        }
        let pad = (max_v - min_v) * 0.08;
        (min_v - pad, max_v + pad)
    }
}

#[must_use]
pub fn parse_telemetry_line(line: &str, mode: TelemetryParseMode) -> Vec<(String, f64)> {
    match mode {
        TelemetryParseMode::KeyValue => parse_key_value_pairs(line),
        TelemetryParseMode::Csv => parse_csv_values(line),
        TelemetryParseMode::Auto => {
            let kv = parse_key_value_pairs(line);
            if !kv.is_empty() {
                kv
            } else {
                parse_csv_values(line)
            }
        }
    }
}

fn parse_key_value_pairs(line: &str) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for token in line.split([',', ';', ' ', '\t']) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let sep = token.find(['=', ':']);
        if let Some(idx) = sep {
            let key = token[..idx].trim();
            let raw_val = token[idx + 1..].trim();
            if !key.is_empty()
                && let Ok(val) = raw_val.parse::<f64>()
                && val.is_finite()
            {
                out.push((key.to_string(), val));
            }
        }
    }
    out
}

fn parse_csv_values(line: &str) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    let mut idx = 0usize;
    for part in line.split(',') {
        let trimmed = part.trim();
        if let Ok(val) = trimmed.parse::<f64>()
            && val.is_finite()
        {
            out.push((format!("ch{idx}"), val));
            idx += 1;
        } else {
            return Vec::new();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_key_value_and_csv_lines() {
        let kv = parse_telemetry_line(
            "temp=24.5, humidity=51.2 vbat:3.31",
            TelemetryParseMode::Auto,
        );
        assert_eq!(
            kv,
            vec![
                ("temp".into(), 24.5),
                ("humidity".into(), 51.2),
                ("vbat".into(), 3.31),
            ]
        );

        let csv = parse_telemetry_line("10.0, 20.5, -3.25", TelemetryParseMode::Auto);
        assert_eq!(
            csv,
            vec![
                ("ch0".into(), 10.0),
                ("ch1".into(), 20.5),
                ("ch2".into(), -3.25),
            ]
        );
    }

    #[test]
    fn test_telemetry_store_downsampling_and_bounds() {
        let mut store = TelemetryStore::new(50);
        store.downsample_stride = 2;
        store.feed_bytes(b"a=1.0\na=2.0\na=3.0\na=4.0\n", TelemetryParseMode::Auto);

        let ch = store.channels.get("a").unwrap();
        assert_eq!(ch.samples.len(), 2);
        assert_eq!(ch.samples[0], 1.0);
        assert_eq!(ch.samples[1], 3.0);

        let (ymin, ymax) = store.y_bounds();
        assert!(ymin < 1.0 && ymax > 3.0);
    }
}
