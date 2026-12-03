use crate::pin_sequence::PinSequencePreset;
use crate::types::{
    LineEnding,
    PreconfigCommand,
    ToolTab,
    ViewMode,
};
use serde::{
    Deserialize,
    Serialize,
};

pub const MAX_SYSTEM_LOG_ENTRIES: usize = 2000;
pub const MAX_SCRIPT_LOG_ENTRIES: usize = 2000;
pub const MAX_RX_BUFFER_SIZE: usize = 256 * 1024;
pub const MAX_TERMINAL_LINES: usize = 5000;
pub const DEFAULT_PIN_HOLD_MS: u64 = 100;
pub const DEFAULT_PIN_DELAY_MS: u64 = 50;

fn default_rx_buffer_cap_bytes() -> usize {
    MAX_RX_BUFFER_SIZE
}

fn default_terminal_line_cap() -> usize {
    MAX_TERMINAL_LINES
}

fn default_pin_hold_ms() -> u64 {
    DEFAULT_PIN_HOLD_MS
}

fn default_pin_delay_ms() -> u64 {
    DEFAULT_PIN_DELAY_MS
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub selected_port: String,
    pub baud_rate: u32,
    pub data_bits: u8,
    pub stop_bits: u8,
    pub parity: String,
    pub flow_control: String,
    pub auto_reconnect: bool,
    pub dark_mode: bool,
    pub view_mode: ViewMode,
    pub auto_scroll: bool,
    pub show_timestamps: bool,
    pub filter_text: String,
    pub filter_is_regex: bool,
    pub filter_invert: bool,
    pub active_tab: ToolTab,
    pub line_ending: LineEnding,
    pub preconfig_commands: Vec<PreconfigCommand>,
    pub chunk_size: usize,
    pub chunk_delay_ms: u64,
    #[serde(default)]
    pub pin_seq_preset: PinSequencePreset,
    #[serde(default = "default_pin_hold_ms")]
    pub pin_seq_hold_ms: u64,
    #[serde(default = "default_pin_delay_ms")]
    pub pin_seq_delay_ms: u64,
    #[serde(default)]
    pub pin_seq_on_connect: bool,
    #[serde(default = "default_rx_buffer_cap_bytes")]
    pub rx_buffer_cap_bytes: usize,
    #[serde(default = "default_terminal_line_cap")]
    pub terminal_line_cap: usize,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            selected_port: String::new(),
            baud_rate: 115_200,
            data_bits: 8,
            stop_bits: 1,
            parity: "None".to_string(),
            flow_control: "None".to_string(),
            auto_reconnect: false,
            dark_mode: false,
            view_mode: ViewMode::Ascii,
            auto_scroll: true,
            show_timestamps: false,
            filter_text: String::new(),
            filter_is_regex: false,
            filter_invert: false,
            active_tab: ToolTab::TransmitPresets,
            line_ending: LineEnding::Crlf,
            preconfig_commands: vec![
                PreconfigCommand {
                    name: "Ping AT".into(),
                    cmd: "AT".into(),
                    shortcut: Some("F1".into()),
                },
                PreconfigCommand {
                    name: "Device Info".into(),
                    cmd: "ATI".into(),
                    shortcut: Some("F2".into()),
                },
                PreconfigCommand {
                    name: "Reset Device".into(),
                    cmd: "AT+RST".into(),
                    shortcut: Some("F3".into()),
                },
            ],
            chunk_size: 256,
            chunk_delay_ms: 10,
            pin_seq_preset: PinSequencePreset::Esp32Bootloader,
            pin_seq_hold_ms: DEFAULT_PIN_HOLD_MS,
            pin_seq_delay_ms: DEFAULT_PIN_DELAY_MS,
            pin_seq_on_connect: false,
            rx_buffer_cap_bytes: MAX_RX_BUFFER_SIZE,
            terminal_line_cap: MAX_TERMINAL_LINES,
        }
    }
}
