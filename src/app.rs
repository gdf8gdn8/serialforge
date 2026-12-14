use crate::config::{
    AppConfig,
    MAX_SCRIPT_LOG_ENTRIES,
    MAX_SYSTEM_LOG_ENTRIES,
};
use crate::pin_sequence::{
    PinSequencePreset,
    PinStep,
};
use crate::ring_buffer::{
    TerminalByteRing,
    TerminalEntryRing,
};
use crate::types::{
    LineEnding,
    PreconfigCommand,
    RxEvent,
    ToolTab,
    TxCmd,
    ViewMode,
};
use crate::ui;
use crate::worker::spawn_serial_worker;
use chrono::Local;
use crossbeam_channel::{
    Receiver,
    Sender,
    unbounded,
};
use eframe::egui;
use rhai::Engine;
use serialport::{
    DataBits,
    FlowControl,
    Parity,
    StopBits,
};
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{
    AtomicBool,
    Ordering,
};
use std::sync::{
    Arc,
    Mutex,
};
use std::thread;
use std::time::{
    Duration,
    Instant,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModbusSubTab {
    #[default]
    FrameBuilder,
    CalculatorDecoder,
}

#[derive(Debug, Clone)]
pub struct FormatRequest {
    pub req_id: u64,
    pub rx_buffer: Vec<u8>,
    pub rx_entries: Vec<crate::types::TerminalEntry>,
    pub view_mode: ViewMode,
    pub show_timestamps: bool,
    pub interleaved_view: bool,
    pub filter_text: String,
    pub filter_is_regex: bool,
    pub filter_invert: bool,
}

#[derive(Debug, Clone)]
pub struct FormatResponse {
    pub req_id: u64,
    pub formatted_text: String,
}

pub struct SerialForgeApp {
    pub available_ports: Vec<String>,
    pub selected_port: String,
    pub baud_rate: u32,
    pub data_bits: DataBits,
    pub stop_bits: StopBits,
    pub parity: Parity,
    pub flow_control: FlowControl,

    pub baud_input: String,
    pub auto_reconnect: bool,
    pub reconnect_timer: Option<Instant>,

    pub rts: bool,
    pub dtr: bool,
    pub pin_seq_preset: PinSequencePreset,
    pub pin_seq_hold_ms: u64,
    pub pin_seq_delay_ms: u64,
    pub pin_seq_on_connect: bool,
    pub is_connected: bool,
    pub dark_mode: bool,

    pub cmd_tx: Sender<TxCmd>,
    pub evt_rx: Receiver<RxEvent>,
    pub script_rx_rx: Receiver<Vec<u8>>,

    pub rx_buffer: TerminalByteRing,
    pub rx_entries: TerminalEntryRing,
    pub rx_buffer_cap_bytes: usize,
    pub terminal_line_cap: usize,
    pub view_mode: ViewMode,
    pub show_timestamps: bool,
    pub formatted_text: String,
    pub format_dirty: bool,
    pub is_formatting_async: bool,
    pub last_format_request_at: Option<Instant>,
    pub formatting_req_tx: Sender<FormatRequest>,
    pub formatting_res_rx: Receiver<FormatResponse>,
    pub current_format_req_id: u64,
    pub auto_scroll: bool,
    pub rx_bytes: usize,
    pub tx_bytes: usize,

    // Search & Filter
    pub search_query: String,
    pub search_is_regex: bool,
    pub search_case_sensitive: bool,
    pub search_match_count: usize,
    pub current_search_idx: usize,
    pub scroll_to_search_idx: Option<usize>,
    pub show_search_bar: bool,

    pub filter_text: String,
    pub filter_is_regex: bool,
    pub filter_invert: bool,

    // Session Logging (Log to File)
    pub log_file: Option<File>,
    pub log_file_path: Option<PathBuf>,
    pub log_file_bytes: usize,

    // Tools Tab Selection
    pub active_tab: ToolTab,

    // Sending & History
    pub send_text: String,
    pub send_as_hex: bool,
    pub line_ending: LineEnding,
    pub cmd_history: Vec<String>,
    pub cmd_history_idx: Option<usize>,

    // Periodic / Repeat Transmit
    pub repeat_send_enabled: bool,
    pub repeat_send_interval_ms: u64,
    pub last_repeat_send: Option<Instant>,

    // Preconfigured Commands
    pub preconfig_commands: Vec<PreconfigCommand>,
    pub new_preconfig_name: String,
    pub new_preconfig_cmd: String,

    // Modbus RTU Helper State
    pub modbus_subtab: ModbusSubTab,
    pub modbus_slave_id: u8,
    pub modbus_function: crate::modbus::ModbusFunction,
    pub modbus_address: u16,
    pub modbus_value_or_count: u16,
    pub modbus_hex_input: String,

    // Protocol Framing Inspector State
    pub framing_mode: crate::protocol::FramingMode,
    pub custom_frame_start: String,
    pub custom_frame_end: String,
    pub fixed_frame_len: usize,
    pub interleaved_view: bool,
    pub last_entry_instant: Option<Instant>,
    pub schema_toml_text: String,
    pub schema_dir: Option<PathBuf>,
    pub schema_error: Option<String>,
    pub show_schema_editor: bool,
    pub inspected_frame: Option<crate::protocol_schema::DecodedFrame>,
    pub schema_framer: Option<crate::protocol_schema::ProtocolFramer>,

    // Real-time Telemetry Plotter
    pub telemetry: crate::telemetry::TelemetryStore,
    pub telemetry_parse_mode: crate::telemetry::TelemetryParseMode,
    pub script_telemetry_tx: std::sync::mpsc::Sender<(String, f64)>,
    pub script_telemetry_rx: std::sync::mpsc::Receiver<(String, f64)>,

    // File Transfer
    pub file_path: Option<PathBuf>,
    pub chunk_size: usize,
    pub chunk_delay_ms: u64,
    pub file_progress: Option<(usize, usize)>,

    // Scripting Engine
    pub script_text: String,
    pub script_running: Arc<AtomicBool>,
    pub script_log: Arc<Mutex<Vec<String>>>,

    // System Logs
    pub system_log: Vec<String>,
    pub status_msg: String,
}

impl SerialForgeApp {
    #[must_use]
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self::setup_custom_fonts(&cc.egui_ctx);

        let (cmd_tx, cmd_rx) = unbounded();
        let (evt_tx, evt_rx) = unbounded();
        let (script_rx_tx, script_rx_rx) = unbounded();

        let script_running = Arc::new(AtomicBool::new(false));

        spawn_serial_worker(
            cmd_rx,
            evt_tx,
            cc.egui_ctx.clone(),
            script_rx_tx,
            script_running.clone(),
        );

        let (format_req_tx, format_req_rx) = unbounded::<FormatRequest>();
        let (format_res_tx, format_res_rx) = unbounded::<FormatResponse>();
        let ctx_clone = cc.egui_ctx.clone();

        thread::spawn(move || {
            while let Ok(req) = format_req_rx.recv() {
                // Drain newer requests if user typed rapidly, keeping only the latest
                let mut latest_req = req;
                while let Ok(newer_req) = format_req_rx.try_recv() {
                    latest_req = newer_req;
                }

                let text = Self::compute_formatted_text_worker(&latest_req);
                let _ = format_res_tx.send(FormatResponse {
                    req_id: latest_req.req_id,
                    formatted_text: text,
                });
                ctx_clone.request_repaint();
            }
        });

        let ports = serialport::available_ports()
            .unwrap_or_default()
            .into_iter()
            .map(|p| p.port_name)
            .collect::<Vec<_>>();

        // Restore persisted state if available
        let config: AppConfig = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();

        let selected_port =
            if !config.selected_port.is_empty() && ports.contains(&config.selected_port) {
                config.selected_port
            } else {
                ports.first().cloned().unwrap_or_default()
            };

        let data_bits = match config.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            _ => DataBits::Eight,
        };

        let stop_bits = match config.stop_bits {
            2 => StopBits::Two,
            _ => StopBits::One,
        };

        let parity = match config.parity.as_str() {
            "Odd" => Parity::Odd,
            "Even" => Parity::Even,
            _ => Parity::None,
        };

        let flow_control = match config.flow_control.as_str() {
            "Software" => FlowControl::Software,
            "Hardware" => FlowControl::Hardware,
            _ => FlowControl::None,
        };

        let (script_telemetry_tx, script_telemetry_rx) = std::sync::mpsc::channel();
        let mut app = Self {
            available_ports: ports,
            selected_port,
            baud_rate: config.baud_rate,
            data_bits,
            stop_bits,
            parity,
            flow_control,
            baud_input: config.baud_rate.to_string(),
            auto_reconnect: config.auto_reconnect,
            reconnect_timer: None,
            rts: false,
            dtr: false,
            pin_seq_preset: config.pin_seq_preset,
            pin_seq_hold_ms: config.pin_seq_hold_ms.clamp(1, 5000),
            pin_seq_delay_ms: config.pin_seq_delay_ms.min(5000),
            pin_seq_on_connect: config.pin_seq_on_connect,
            is_connected: false,
            dark_mode: config.dark_mode,
            cmd_tx,
            evt_rx,
            script_rx_rx,
            rx_buffer: TerminalByteRing::new(config.rx_buffer_cap_bytes, config.terminal_line_cap),
            rx_entries: TerminalEntryRing::new(
                config.terminal_line_cap,
                config.rx_buffer_cap_bytes,
            ),
            rx_buffer_cap_bytes: config.rx_buffer_cap_bytes,
            terminal_line_cap: config.terminal_line_cap,
            view_mode: config.view_mode,
            show_timestamps: config.show_timestamps,
            formatted_text: String::new(),
            format_dirty: false,
            is_formatting_async: false,
            last_format_request_at: None,
            formatting_req_tx: format_req_tx,
            formatting_res_rx: format_res_rx,
            current_format_req_id: 0,
            auto_scroll: config.auto_scroll,
            rx_bytes: 0,
            tx_bytes: 0,
            search_query: String::new(),
            search_is_regex: false,
            search_case_sensitive: false,
            search_match_count: 0,
            current_search_idx: 0,
            scroll_to_search_idx: None,
            show_search_bar: false,
            filter_text: String::new(),
            filter_is_regex: false,
            filter_invert: false,
            log_file: None,
            log_file_path: None,
            log_file_bytes: 0,
            active_tab: config.active_tab,
            send_text: String::new(),
            send_as_hex: false,
            line_ending: config.line_ending,
            cmd_history: Vec::new(),
            cmd_history_idx: None,
            repeat_send_enabled: false,
            repeat_send_interval_ms: 1000,
            last_repeat_send: None,
            preconfig_commands: config.preconfig_commands,
            new_preconfig_name: String::new(),
            new_preconfig_cmd: String::new(),
            modbus_subtab: ModbusSubTab::default(),
            modbus_slave_id: 1,
            modbus_function: crate::modbus::ModbusFunction::ReadHoldingRegisters,
            modbus_address: 0,
            modbus_value_or_count: 10,
            modbus_hex_input: String::new(),
            framing_mode: crate::protocol::FramingMode::None,
            custom_frame_start: String::new(),
            custom_frame_end: String::new(),
            fixed_frame_len: 16,
            interleaved_view: false,
            last_entry_instant: None,
            schema_toml_text: crate::protocol_schema::EXAMPLE_TELEMETRY_TOML.to_string(),
            schema_dir: None,
            schema_error: None,
            show_schema_editor: false,
            inspected_frame: None,
            schema_framer: None,
            telemetry: crate::telemetry::TelemetryStore::default(),
            telemetry_parse_mode: crate::telemetry::TelemetryParseMode::Auto,
            script_telemetry_tx,
            script_telemetry_rx,
            file_path: None,
            chunk_size: config.chunk_size,
            chunk_delay_ms: config.chunk_delay_ms,
            file_progress: None,
            script_text: r#"// serialforge Rhai Script Automation Example
let counter = 0;
while counter < 5 {
    print(`Executing Step ${counter + 1}...`);
    serial_write(`STATUS_QUERY_${counter}`);
    sleep_ms(300);
    let resp = serial_read_line(500);
    print(`Got response: ${resp}`);
    counter += 1;
}
print("Automation sequence completed.");
"#
            .into(),
            script_running,
            script_log: Arc::new(Mutex::new(Vec::new())),
            system_log: Vec::new(),
            status_msg: "Disconnected".to_string(),
        };

        app.log_system("Application initialized.");
        app
    }

    pub fn setup_custom_fonts(ctx: &egui::Context) {
        let mut fonts = egui::FontDefinitions::default();

        // 1. Install Inter fonts
        fonts.font_data.insert(
            "Inter-Regular".to_owned(),
            Arc::new(egui::FontData::from_static(include_bytes!(
                "../assets/fonts/Inter-Regular.ttf"
            ))),
        );
        fonts.font_data.insert(
            "Inter-Medium".to_owned(),
            Arc::new(egui::FontData::from_static(include_bytes!(
                "../assets/fonts/Inter-Medium.ttf"
            ))),
        );
        fonts.font_data.insert(
            "Inter-SemiBold".to_owned(),
            Arc::new(egui::FontData::from_static(include_bytes!(
                "../assets/fonts/Inter-SemiBold.ttf"
            ))),
        );

        // 2. Install JetBrainsMono font
        fonts.font_data.insert(
            "JetBrainsMono-Regular".to_owned(),
            Arc::new(egui::FontData::from_static(include_bytes!(
                "../assets/fonts/JetBrainsMono-Regular.ttf"
            ))),
        );

        // 3. Configure Proportional (Default UI) Font Family
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "Inter-Regular".to_owned());
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(1, "Inter-Medium".to_owned());
        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(2, "Inter-SemiBold".to_owned());

        // 4. Configure Monospace (Terminal, Code, Logs) Font Family
        fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default()
            .insert(0, "JetBrainsMono-Regular".to_owned());

        ctx.set_fonts(fonts);
    }

    pub fn log_system(&mut self, msg: &str) {
        let time = Local::now().format("%H:%M:%S%.3f").to_string();
        self.system_log.push(format!("[{time}] {msg}"));
        if self.system_log.len() > MAX_SYSTEM_LOG_ENTRIES {
            let excess = self.system_log.len() - MAX_SYSTEM_LOG_ENTRIES;
            self.system_log.drain(0..excess);
        }
    }

    pub fn refresh_ports(&mut self) {
        if let Ok(ports) = serialport::available_ports() {
            self.available_ports = ports.into_iter().map(|p| p.port_name).collect();
            if !self.available_ports.contains(&self.selected_port)
                && !self.available_ports.is_empty()
            {
                self.selected_port = self.available_ports[0].clone();
            }
            self.log_system("Refreshed serial ports list.");
        }
    }

    pub fn invalidate_format_cache(&mut self) {
        self.format_dirty = true;
    }

    pub fn clear_terminal_buffers(&mut self) {
        self.rx_buffer.clear();
        self.rx_entries.clear();
        self.formatted_text.clear();
        self.format_dirty = false;
    }

    pub fn update_buffer_limits(&mut self, max_bytes: usize, max_lines: usize) {
        self.rx_buffer_cap_bytes = max_bytes;
        self.terminal_line_cap = max_lines;
        self.rx_buffer.set_limits(max_bytes, max_lines);
        self.rx_entries.set_limits(max_lines, max_bytes);
        self.format_dirty = true;
    }

    pub fn trigger_pin_sequence(&mut self, preset: PinSequencePreset, hold_ms: u64, delay_ms: u64) {
        let steps = preset.build_steps(hold_ms, delay_ms);
        let name = preset.label().to_string();
        self.log_system(&format!(
            "Running pin sequence '{name}' (hold {hold_ms}ms, delay {delay_ms}ms)..."
        ));
        let _ = self.cmd_tx.send(TxCmd::RunPinSequence {
            name,
            steps,
            notify: None,
        });
    }

    fn handle_events(&mut self) {
        // Drain any completed background formatting responses
        while let Ok(res) = self.formatting_res_rx.try_recv() {
            if res.req_id == self.current_format_req_id {
                self.formatted_text = res.formatted_text;
                self.is_formatting_async = false;
            }
        }

        while let Ok((name, val)) = self.script_telemetry_rx.try_recv() {
            self.telemetry.push_sample_pairs(&[(name, val)]);
        }

        while let Ok(evt) = self.evt_rx.try_recv() {
            match evt {
                RxEvent::Connected(port) => {
                    self.is_connected = true;
                    self.reconnect_timer = None;
                    self.status_msg = format!("Connected to {port}");
                    self.log_system(&format!("Successfully connected to {port}"));
                    if self.pin_seq_on_connect {
                        self.trigger_pin_sequence(
                            self.pin_seq_preset,
                            self.pin_seq_hold_ms,
                            self.pin_seq_delay_ms,
                        );
                    }
                }
                RxEvent::Disconnected => {
                    self.is_connected = false;
                    self.status_msg = "Disconnected".to_string();
                    self.log_system("Port disconnected.");
                    if self.auto_reconnect && !self.selected_port.is_empty() {
                        self.reconnect_timer = Some(Instant::now() + Duration::from_millis(1500));
                        self.log_system("Auto-reconnect scheduled in 1.5s...");
                    }
                }
                RxEvent::DataReceived(bytes) => {
                    self.rx_bytes += bytes.len();
                    if let Some(ref mut f) = self.log_file
                        && f.write_all(&bytes).is_ok()
                    {
                        self.log_file_bytes += bytes.len();
                        let _ = f.flush();
                    }
                    let now = Instant::now();
                    let elapsed = self
                        .last_entry_instant
                        .map(|last| now.duration_since(last).as_millis() as u64);
                    self.last_entry_instant = Some(now);

                    self.rx_buffer.push_slice(&bytes);
                    self.telemetry.feed_bytes(&bytes, self.telemetry_parse_mode);
                    if let Some(ref mut framer) = self.schema_framer {
                        for frame in framer.feed(&bytes) {
                            self.telemetry.push_decoded_frame(&frame);
                        }
                    }
                    self.rx_entries.push(crate::types::TerminalEntry {
                        timestamp: chrono::Local::now(),
                        data: bytes,
                        direction: crate::types::EntryDirection::Rx,
                        elapsed_since_prev_ms: elapsed,
                    });
                    self.format_dirty = true;
                }
                RxEvent::FileSendProgress { sent, total } => {
                    self.file_progress = Some((sent, total));
                    self.status_msg = format!("Sending file: {sent}/{total} bytes");
                }
                RxEvent::FileSendComplete => {
                    self.file_progress = None;
                    self.status_msg = "File transfer complete!".to_string();
                    self.log_system("Binary file transfer finished.");
                }
                RxEvent::PinSequenceComplete { name, rts, dtr } => {
                    if let Some(val) = rts {
                        self.rts = val;
                    }
                    if let Some(val) = dtr {
                        self.dtr = val;
                    }
                    self.status_msg = format!("Pin sequence complete: {name}");
                    self.log_system(&format!("Completed pin sequence: {name}"));
                }
                RxEvent::Error(e) => {
                    self.file_progress = None;
                    self.status_msg = format!("Error: {e}");
                    self.log_system(&format!("ERROR: {e}"));
                    if self.auto_reconnect
                        && !self.is_connected
                        && !self.selected_port.is_empty()
                        && self.reconnect_timer.is_none()
                    {
                        self.reconnect_timer = Some(Instant::now() + Duration::from_millis(2000));
                    }
                }
            }
        }

        if let Some(deadline) = self.reconnect_timer
            && Instant::now() >= deadline
        {
            self.reconnect_timer = None;
            if !self.is_connected && !self.selected_port.is_empty() {
                // Check if port is present in available ports or refresh
                if let Ok(ports) = serialport::available_ports() {
                    self.available_ports = ports.into_iter().map(|p| p.port_name).collect();
                }
                if self.available_ports.contains(&self.selected_port) {
                    self.log_system(&format!("Auto-reconnecting to {}...", self.selected_port));
                    let _ = self.cmd_tx.send(TxCmd::Connect {
                        port_name: self.selected_port.clone(),
                        baud_rate: self.baud_rate,
                        data_bits: self.data_bits,
                        stop_bits: self.stop_bits,
                        parity: self.parity,
                        flow_control: self.flow_control,
                    });
                } else {
                    // Retry again in 1.5s
                    self.reconnect_timer = Some(Instant::now() + Duration::from_millis(1500));
                }
            }
        }
    }

    pub fn send_string_command(&mut self, text: String) {
        if text.is_empty() {
            return;
        }

        if self.cmd_history.last() != Some(&text) {
            self.cmd_history.push(text.clone());
        }
        self.cmd_history_idx = None;

        let payload = if self.send_as_hex {
            let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            match hex::decode(&cleaned) {
                Ok(bytes) => bytes,
                Err(e) => {
                    self.log_system(&format!("HEX decode error: {e}. Payload not sent."));
                    return;
                }
            }
        } else {
            let mut p = text.into_bytes();
            p.extend_from_slice(self.line_ending.as_bytes());
            p
        };

        self.tx_bytes += payload.len();
        let now = Instant::now();
        let elapsed = self
            .last_entry_instant
            .map(|last| now.duration_since(last).as_millis() as u64);
        self.last_entry_instant = Some(now);

        // Record TX packet in rx_entries for interleaved inspection view
        self.rx_entries.push(crate::types::TerminalEntry {
            timestamp: chrono::Local::now(),
            data: payload.clone(),
            direction: crate::types::EntryDirection::Tx,
            elapsed_since_prev_ms: elapsed,
        });

        if self.interleaved_view {
            self.format_dirty = true;
        }

        let _ = self.cmd_tx.send(TxCmd::SendData(payload));
    }

    pub fn insert_script_text(&mut self, ctx: &egui::Context, editor_id: egui::Id, text: &str) {
        let byte_offset = |value: &str, char_index: usize| {
            value
                .char_indices()
                .nth(char_index)
                .map_or(value.len(), |(byte_index, _)| byte_index)
        };

        if let Some(mut state) = egui::TextEdit::load_state(ctx, editor_id)
            && let Some(range) = state.cursor.char_range()
        {
            let min_char = range.primary.index.0.min(range.secondary.index.0);
            let max_char = range.primary.index.0.max(range.secondary.index.0);
            let start = byte_offset(&self.script_text, min_char);
            let end = byte_offset(&self.script_text, max_char);
            self.script_text.replace_range(start..end, text);

            let new_char_pos = min_char + text.chars().count();
            state
                .cursor
                .set_char_range(Some(egui::text_selection::CCursorRange::one(
                    egui::text::CCursor::new(new_char_pos),
                )));
            state.store(ctx, editor_id);
        } else {
            self.script_text.push_str(text);
        }
    }

    pub fn run_script(&mut self, ctx: &egui::Context) {
        if self.script_running.load(Ordering::Relaxed) {
            return;
        }

        // Drain any stale messages from the script channel
        while self.script_rx_rx.try_recv().is_ok() {}

        let script = self.script_text.clone();
        let cmd_tx = self.cmd_tx.clone();
        let script_rx_rx = self.script_rx_rx.clone();
        let is_running = self.script_running.clone();
        let script_tel_tx = self.script_telemetry_tx.clone();
        let log = self.script_log.clone();
        let ctx_clone = ctx.clone();

        is_running.store(true, Ordering::Relaxed);
        log.lock().unwrap().clear();
        self.log_system("Started executing Rhai script...");

        thread::spawn(move || {
            let mut engine = Engine::new();

            let log_clone = log.clone();
            let ctx_print = ctx_clone.clone();
            engine.on_print(move |s| {
                let mut guard = log_clone.lock().unwrap();
                guard.push(s.to_string());
                if guard.len() > MAX_SCRIPT_LOG_ENTRIES {
                    let excess = guard.len() - MAX_SCRIPT_LOG_ENTRIES;
                    guard.drain(0..excess);
                }
                ctx_print.request_repaint();
            });

            let is_running_engine = is_running.clone();
            engine.on_progress(move |_| {
                if is_running_engine.load(Ordering::Relaxed) {
                    None
                } else {
                    Some(rhai::Dynamic::UNIT)
                }
            });

            let cmd_tx_send = cmd_tx.clone();
            engine.register_fn("serial_send", move |s: &str| {
                let _ = cmd_tx_send.send(TxCmd::SendData(s.as_bytes().to_vec()));
            });

            let tel_tx_f64 = script_tel_tx.clone();
            let ctx_tel_f64 = ctx_clone.clone();
            engine.register_fn("plot_push", move |name: &str, value: f64| {
                let _ = tel_tx_f64.send((name.to_string(), value));
                ctx_tel_f64.request_repaint();
            });

            let tel_tx_i64 = script_tel_tx.clone();
            let ctx_tel_i64 = ctx_clone.clone();
            engine.register_fn("plot_push", move |name: &str, value: i64| {
                let _ = tel_tx_i64.send((name.to_string(), value as f64));
                ctx_tel_i64.request_repaint();
            });

            let cmd_tx_hex = cmd_tx.clone();
            engine.register_fn("serial_write_hex", move |hex_str: &str| {
                let cleaned: String = hex_str.chars().filter(|c| !c.is_whitespace()).collect();
                if let Ok(bytes) = hex::decode(&cleaned) {
                    let _ = cmd_tx_hex.send(TxCmd::SendData(bytes));
                }
            });

            // Write raw array of integers/bytes
            let cmd_tx_bytes = cmd_tx.clone();
            engine.register_fn("serial_write_bytes", move |bytes_arr: rhai::Array| {
                let mut data = Vec::with_capacity(bytes_arr.len());
                for item in bytes_arr {
                    if let Ok(val) = item.as_int() {
                        data.push(val as u8);
                    }
                }
                let _ = cmd_tx_bytes.send(TxCmd::SendData(data));
            });

            // File export / append report helper
            engine.register_fn(
                "export_report",
                move |filename: &str, content: &str| -> bool {
                    use std::fs::OpenOptions;
                    OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(filename)
                        .and_then(|mut f| f.write_all(content.as_bytes()))
                        .is_ok()
                },
            );

            let rx = script_rx_rx.clone();
            let is_running_read = is_running.clone();
            engine.register_fn("serial_read_line", move |timeout_ms: i64| -> String {
                let timeout = Duration::from_millis(u64::try_from(timeout_ms.max(0)).unwrap_or(0));
                let start = Instant::now();
                let mut accumulated = String::new();
                loop {
                    if !is_running_read.load(Ordering::Relaxed) {
                        break;
                    }
                    if start.elapsed() > timeout {
                        break;
                    }
                    if let Ok(bytes) = rx.try_recv() {
                        let text = String::from_utf8_lossy(&bytes);
                        accumulated.push_str(&text);
                        if accumulated.contains('\r') || accumulated.contains('\n') {
                            break;
                        }
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                accumulated
            });

            let rx_wait = script_rx_rx.clone();
            let is_running_wait = is_running.clone();
            engine.register_fn(
                "serial_wait_for",
                move |pattern: &str, timeout_ms: i64| -> bool {
                    let timeout =
                        Duration::from_millis(u64::try_from(timeout_ms.max(0)).unwrap_or(0));
                    let start = Instant::now();
                    let mut accumulated = String::new();
                    while is_running_wait.load(Ordering::Relaxed) && start.elapsed() <= timeout {
                        if let Ok(bytes) = rx_wait.try_recv() {
                            let text = String::from_utf8_lossy(&bytes);
                            accumulated.push_str(&text);
                            if accumulated.contains(pattern) {
                                return true;
                            }
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                    false
                },
            );

            engine.register_fn("sleep_ms", move |ms: i64| {
                let duration = Duration::from_millis(u64::try_from(ms.max(0)).unwrap_or(0));
                thread::sleep(duration);
            });

            // Hardware pin (RTS/DTR) control & sequence helpers for Rhai scripting
            fn execute_pin_sequence_sync(
                cmd_tx: &Sender<TxCmd>,
                is_running: &AtomicBool,
                name: String,
                steps: Vec<PinStep>,
            ) {
                let total_ms: u64 = steps.iter().map(|s| s.delay_ms).sum();
                let (done_tx, done_rx) = crossbeam_channel::bounded(1);
                if cmd_tx
                    .send(TxCmd::RunPinSequence {
                        name,
                        steps,
                        notify: Some(done_tx),
                    })
                    .is_err()
                {
                    return;
                }
                let timeout = Duration::from_millis(total_ms.saturating_add(2000));
                let start = Instant::now();
                while is_running.load(Ordering::Relaxed) && start.elapsed() < timeout {
                    if done_rx.recv_timeout(Duration::from_millis(10)).is_ok() {
                        break;
                    }
                }
            }

            let cmd_tx_rts = cmd_tx.clone();
            let is_running_rts = is_running.clone();
            engine.register_fn("serial_set_rts", move |val: bool| {
                execute_pin_sequence_sync(
                    &cmd_tx_rts,
                    &is_running_rts,
                    format!("Set RTS={val}"),
                    vec![PinStep {
                        dtr: None,
                        rts: Some(val),
                        delay_ms: 0,
                    }],
                );
            });

            let cmd_tx_dtr = cmd_tx.clone();
            let is_running_dtr = is_running.clone();
            engine.register_fn("serial_set_dtr", move |val: bool| {
                execute_pin_sequence_sync(
                    &cmd_tx_dtr,
                    &is_running_dtr,
                    format!("Set DTR={val}"),
                    vec![PinStep {
                        dtr: Some(val),
                        rts: None,
                        delay_ms: 0,
                    }],
                );
            });

            let cmd_tx_pulse_rts = cmd_tx.clone();
            let is_running_pulse_rts = is_running.clone();
            engine.register_fn("serial_pulse_rts", move |hold_ms: i64| {
                let hold = u64::try_from(hold_ms.max(0)).unwrap_or(0);
                let steps = PinSequencePreset::PulseRts.build_steps(hold, 0);
                execute_pin_sequence_sync(
                    &cmd_tx_pulse_rts,
                    &is_running_pulse_rts,
                    format!("Pulse RTS ({hold}ms)"),
                    steps,
                );
            });

            let cmd_tx_pulse_dtr = cmd_tx.clone();
            let is_running_pulse_dtr = is_running.clone();
            engine.register_fn("serial_pulse_dtr", move |hold_ms: i64| {
                let hold = u64::try_from(hold_ms.max(0)).unwrap_or(0);
                let steps = PinSequencePreset::PulseDtr.build_steps(hold, 0);
                execute_pin_sequence_sync(
                    &cmd_tx_pulse_dtr,
                    &is_running_pulse_dtr,
                    format!("Pulse DTR ({hold}ms)"),
                    steps,
                );
            });

            let cmd_tx_seq1 = cmd_tx.clone();
            let is_running_seq1 = is_running.clone();
            engine.register_fn(
                "serial_run_pin_sequence",
                move |preset_name: &str| -> bool {
                    let Some(preset) = PinSequencePreset::from_name(preset_name) else {
                        return false;
                    };
                    let steps = preset.build_steps(
                        crate::config::DEFAULT_PIN_HOLD_MS,
                        crate::config::DEFAULT_PIN_DELAY_MS,
                    );
                    execute_pin_sequence_sync(
                        &cmd_tx_seq1,
                        &is_running_seq1,
                        preset.label().to_string(),
                        steps,
                    );
                    true
                },
            );

            let cmd_tx_seq2 = cmd_tx.clone();
            let is_running_seq2 = is_running.clone();
            engine.register_fn(
                "serial_run_pin_sequence",
                move |preset_name: &str, hold_ms: i64, delay_ms: i64| -> bool {
                    let Some(preset) = PinSequencePreset::from_name(preset_name) else {
                        return false;
                    };
                    let hold = u64::try_from(hold_ms.max(0)).unwrap_or(0);
                    let delay = u64::try_from(delay_ms.max(0)).unwrap_or(0);
                    let steps = preset.build_steps(hold, delay);
                    execute_pin_sequence_sync(
                        &cmd_tx_seq2,
                        &is_running_seq2,
                        preset.label().to_string(),
                        steps,
                    );
                    true
                },
            );

            // Modbus RTU helpers for Rhai scripting
            engine.register_fn("modbus_crc16", move |bytes_arr: rhai::Array| -> i64 {
                let mut data = Vec::with_capacity(bytes_arr.len());
                for item in bytes_arr {
                    if let Ok(val) = item.as_int() {
                        data.push(val as u8);
                    }
                }
                i64::from(crate::modbus::modbus_crc16(&data))
            });

            engine.register_fn(
                "modbus_build_read_holding",
                move |slave: i64, addr: i64, count: i64| -> rhai::Array {
                    let frame = crate::modbus::build_modbus_frame(
                        slave as u8,
                        crate::modbus::ModbusFunction::ReadHoldingRegisters,
                        addr as u16,
                        count as u16,
                    );
                    frame
                        .into_iter()
                        .map(|b| rhai::Dynamic::from(b as i64))
                        .collect()
                },
            );

            engine.register_fn(
                "modbus_build_write_register",
                move |slave: i64, addr: i64, value: i64| -> rhai::Array {
                    let frame = crate::modbus::build_modbus_frame(
                        slave as u8,
                        crate::modbus::ModbusFunction::WriteSingleRegister,
                        addr as u16,
                        value as u16,
                    );
                    frame
                        .into_iter()
                        .map(|b| rhai::Dynamic::from(b as i64))
                        .collect()
                },
            );

            engine.register_fn(
                "modbus_decode_response",
                move |bytes_arr: rhai::Array| -> String {
                    let mut data = Vec::with_capacity(bytes_arr.len());
                    for item in bytes_arr {
                        if let Ok(val) = item.as_int() {
                            data.push(val as u8);
                        }
                    }
                    crate::modbus::decode_modbus_response(&data)
                },
            );

            if let Err(e) = engine.run(&script) {
                if !is_running.load(Ordering::Relaxed) {
                    log.lock()
                        .unwrap()
                        .push("[INFO] Script execution stopped by user.".into());
                } else {
                    log.lock()
                        .unwrap()
                        .push(format!("[ERROR] Script error: {e}"));
                }
            }

            is_running.store(false, Ordering::Relaxed);
            ctx_clone.request_repaint();
        });
    }

    fn build_format_request(&self, req_id: u64) -> FormatRequest {
        let needs_entries = self.show_timestamps || self.interleaved_view;
        FormatRequest {
            req_id,
            rx_buffer: if needs_entries {
                Vec::new()
            } else {
                self.rx_buffer.to_vec()
            },
            rx_entries: if needs_entries {
                self.rx_entries.to_vec()
            } else {
                Vec::new()
            },
            view_mode: self.view_mode,
            show_timestamps: self.show_timestamps,
            interleaved_view: self.interleaved_view,
            filter_text: self.filter_text.clone(),
            filter_is_regex: self.filter_is_regex,
            filter_invert: self.filter_invert,
        }
    }

    pub fn trigger_async_format(&mut self) {
        self.current_format_req_id = self.current_format_req_id.wrapping_add(1);
        self.is_formatting_async = true;
        self.last_format_request_at = Some(Instant::now());
        let req = self.build_format_request(self.current_format_req_id);
        let _ = self.formatting_req_tx.send(req);
    }

    pub fn compute_formatted_text(&self) -> String {
        let req = self.build_format_request(0);
        Self::compute_formatted_text_worker(&req)
    }

    pub fn compute_formatted_text_worker(req: &FormatRequest) -> String {
        use std::fmt::Write;

        // Compile filter matcher if filter is set
        let filter_regex = if !req.filter_text.is_empty() && req.filter_is_regex {
            regex::Regex::new(&req.filter_text).ok()
        } else {
            None
        };

        let line_matches_filter = |line: &str| -> bool {
            if req.filter_text.is_empty() {
                return true;
            }
            let is_match = if let Some(ref re) = filter_regex {
                re.is_match(line)
            } else {
                line.to_lowercase()
                    .contains(&req.filter_text.to_lowercase())
            };
            if req.filter_invert {
                !is_match
            } else {
                is_match
            }
        };

        if req.show_timestamps || req.interleaved_view {
            let mut out = String::new();
            for entry in &req.rx_entries {
                if !req.interleaved_view && entry.direction == crate::types::EntryDirection::Tx {
                    continue;
                }
                let prefix = match (req.show_timestamps, req.interleaved_view) {
                    (true, true) => {
                        let dir_tag = match entry.direction {
                            crate::types::EntryDirection::Tx => "TX: ",
                            crate::types::EntryDirection::Rx => "RX: ",
                        };
                        let delta = entry
                            .elapsed_since_prev_ms
                            .map_or(String::new(), |ms| format!("(+{ms}ms) "));
                        format!(
                            "{} {dir_tag}{delta}",
                            entry.timestamp.format("[%H:%M:%S%.3f]")
                        )
                    }
                    (true, false) => entry.timestamp.format("[%H:%M:%S%.3f] ").to_string(),
                    (false, true) => match entry.direction {
                        crate::types::EntryDirection::Tx => "TX: ".to_string(),
                        crate::types::EntryDirection::Rx => "RX: ".to_string(),
                    },
                    (false, false) => String::new(),
                };
                match req.view_mode {
                    ViewMode::Ascii => {
                        let text = String::from_utf8_lossy(&entry.data);
                        for line in text.split('\n') {
                            let clean_line = line.trim_end_matches('\r');
                            if !clean_line.is_empty() && line_matches_filter(clean_line) {
                                out.push_str(&prefix);
                                out.push_str(clean_line);
                                out.push('\n');
                            }
                        }
                    }
                    ViewMode::Hex => {
                        for chunk in entry.data.chunks(16) {
                            let mut hex_part = String::with_capacity(48);
                            for (j, &b) in chunk.iter().enumerate() {
                                if j > 0 {
                                    hex_part.push(' ');
                                }
                                let _ = write!(hex_part, "{b:02X}");
                            }
                            if line_matches_filter(&hex_part) {
                                out.push_str(&prefix);
                                out.push_str(&hex_part);
                                out.push('\n');
                            }
                        }
                    }
                    ViewMode::Mixed => {
                        for chunk in entry.data.chunks(16) {
                            let mut hex_part = String::with_capacity(48);
                            for (j, &b) in chunk.iter().enumerate() {
                                if j > 0 {
                                    hex_part.push(' ');
                                }
                                let _ = write!(hex_part, "{b:02X}");
                            }
                            let mut ascii_part = String::with_capacity(16);
                            for &b in chunk {
                                if b.is_ascii_graphic() || b == b' ' {
                                    ascii_part.push(b as char);
                                } else {
                                    ascii_part.push('.');
                                }
                            }
                            let line_repr = format!("{hex_part:<48} | {ascii_part}");
                            if line_matches_filter(&line_repr) {
                                out.push_str(&prefix);
                                out.push_str(&line_repr);
                                out.push('\n');
                            }
                        }
                    }
                }
            }
            return out;
        }

        match req.view_mode {
            ViewMode::Ascii => {
                if req.filter_text.is_empty() {
                    String::from_utf8_lossy(&req.rx_buffer).to_string()
                } else {
                    let mut out = String::new();
                    let text = String::from_utf8_lossy(&req.rx_buffer);
                    for line in text.split('\n') {
                        let clean = line.trim_end_matches('\r');
                        if !clean.is_empty() && line_matches_filter(clean) {
                            out.push_str(clean);
                            out.push('\n');
                        }
                    }
                    out
                }
            }
            ViewMode::Hex => {
                let mut out = String::with_capacity(
                    req.rx_buffer.len().saturating_mul(3)
                        + req.rx_buffer.len().checked_div(16).unwrap_or(0),
                );
                for chunk in req.rx_buffer.chunks(16) {
                    let mut line = String::with_capacity(48);
                    for (j, &b) in chunk.iter().enumerate() {
                        if j > 0 {
                            line.push(' ');
                        }
                        let _ = write!(line, "{b:02X}");
                    }
                    if line_matches_filter(&line) {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(&line);
                    }
                }
                out
            }
            ViewMode::Mixed => {
                let mut out = String::with_capacity(req.rx_buffer.len().saturating_mul(5));
                for chunk in req.rx_buffer.chunks(16) {
                    let mut hex_part = String::with_capacity(48);
                    for (j, &b) in chunk.iter().enumerate() {
                        if j > 0 {
                            hex_part.push(' ');
                        }
                        let _ = write!(hex_part, "{b:02X}");
                    }
                    let mut ascii_part = String::with_capacity(16);
                    for &b in chunk {
                        if b.is_ascii_graphic() || b == b' ' {
                            ascii_part.push(b as char);
                        } else {
                            ascii_part.push('.');
                        }
                    }
                    let line = format!("{hex_part:<48} | {ascii_part}");
                    if line_matches_filter(&line) {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(&line);
                    }
                }
                out
            }
        }
    }

    pub fn handle_macro_shortcuts(&mut self, ui: &mut egui::Ui) {
        // Global Script run / stop shortcuts
        let f5_shortcut = egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::F5);
        if ui.input_mut(|i| i.consume_shortcut(&f5_shortcut))
            && !self.script_running.load(Ordering::Relaxed)
            && self.is_connected
        {
            let ctx = ui.ctx().clone();
            self.run_script(&ctx);
        }

        let shift_f5 = egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::F5);
        if ui.input_mut(|i| i.consume_shortcut(&shift_f5))
            && self.script_running.load(Ordering::Relaxed)
        {
            self.script_running.store(false, Ordering::Relaxed);
            self.log_system("Stopping Rhai script via shortcut (Shift+F5)...");
        }

        // Iterate through preconfigured command macros
        let mut triggered_cmd = None;
        let mut triggered_name = None;

        for item in &self.preconfig_commands {
            if let Some(ref sc) = item.shortcut {
                let shortcut = match sc.as_str() {
                    "F1" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F1,
                    )),
                    "F2" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F2,
                    )),
                    "F3" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F3,
                    )),
                    "F4" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F4,
                    )),
                    "F5" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F5,
                    )),
                    "F6" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F6,
                    )),
                    "F7" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F7,
                    )),
                    "F8" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F8,
                    )),
                    "F9" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F9,
                    )),
                    "F10" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F10,
                    )),
                    "F11" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F11,
                    )),
                    "F12" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::NONE,
                        egui::Key::F12,
                    )),
                    "Ctrl+1" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num1,
                    )),
                    "Ctrl+2" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num2,
                    )),
                    "Ctrl+3" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num3,
                    )),
                    "Ctrl+4" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num4,
                    )),
                    "Ctrl+5" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num5,
                    )),
                    "Ctrl+6" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num6,
                    )),
                    "Ctrl+7" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num7,
                    )),
                    "Ctrl+8" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num8,
                    )),
                    "Ctrl+9" => Some(egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND,
                        egui::Key::Num9,
                    )),
                    _ => None,
                };

                if let Some(shortcut_def) = shortcut
                    && ui.input_mut(|i| i.consume_shortcut(&shortcut_def))
                {
                    triggered_cmd = Some(item.cmd.clone());
                    triggered_name = Some((item.name.clone(), sc.clone()));
                    break;
                }
            }
        }

        if let Some(cmd) = triggered_cmd {
            if let Some((name, sc)) = triggered_name {
                self.log_system(&format!(
                    "Triggered macro preset '{name}' via shortcut {sc}"
                ));
            }
            self.send_string_command(cmd);
        }
    }
}

impl eframe::App for SerialForgeApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let config = AppConfig {
            selected_port: self.selected_port.clone(),
            baud_rate: self.baud_rate,
            data_bits: match self.data_bits {
                DataBits::Five => 5,
                DataBits::Six => 6,
                DataBits::Seven => 7,
                DataBits::Eight => 8,
            },
            stop_bits: match self.stop_bits {
                StopBits::Two => 2,
                _ => 1,
            },
            parity: format!("{}", self.parity),
            flow_control: format!("{}", self.flow_control),
            auto_reconnect: self.auto_reconnect,
            dark_mode: self.dark_mode,
            view_mode: self.view_mode,
            auto_scroll: self.auto_scroll,
            show_timestamps: self.show_timestamps,
            filter_text: self.filter_text.clone(),
            filter_is_regex: self.filter_is_regex,
            filter_invert: self.filter_invert,
            active_tab: self.active_tab,
            line_ending: self.line_ending,
            preconfig_commands: self.preconfig_commands.clone(),
            chunk_size: self.chunk_size,
            chunk_delay_ms: self.chunk_delay_ms,
            pin_seq_preset: self.pin_seq_preset,
            pin_seq_hold_ms: self.pin_seq_hold_ms,
            pin_seq_delay_ms: self.pin_seq_delay_ms,
            pin_seq_on_connect: self.pin_seq_on_connect,
            rx_buffer_cap_bytes: self.rx_buffer_cap_bytes,
            terminal_line_cap: self.terminal_line_cap,
        };
        eframe::set_value(storage, eframe::APP_KEY, &config);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        if self.dark_mode {
            ctx.set_visuals(egui::Visuals::dark());
        } else {
            ctx.set_visuals(egui::Visuals::light());
        }

        self.handle_events();

        // Handle periodic transmit if enabled and connected
        if self.repeat_send_enabled && self.is_connected && !self.send_text.is_empty() {
            let interval = Duration::from_millis(self.repeat_send_interval_ms.max(10));
            let now = Instant::now();
            let should_send = match self.last_repeat_send {
                None => true,
                Some(last) => now.duration_since(last) >= interval,
            };
            if should_send {
                self.last_repeat_send = Some(now);
                let text = self.send_text.clone();
                self.send_string_command(text);
            }
            ctx.request_repaint_after(interval);
        }

        // Check Macro Shortcuts (F1-F12, Ctrl+1..9, F5 Run Script, Shift+F5 Stop Script)
        self.handle_macro_shortcuts(ui);

        // 1. TOP PANEL: Hardware Setup & Theme Switcher
        egui::Panel::top("top_panel").show(ui, |ui| {
            ui::toolbar::render_toolbar(self, ui);
        });

        // 2. BOTTOM PANEL: System Status Summary
        egui::Panel::bottom("status_bar").show(ui, |ui| {
            ui::status_bar::render_status_bar(self, ui);
        });

        // 3. BOTTOM TABBED TOOLBAR: Send & Presets, File Transfer, Scripting, Log Console
        let tools_panel = egui::Panel::bottom("serialforge_tools_panel")
            .default_size(500.0)
            .min_size(280.0)
            .max_size(680.0)
            .resizable(true);
        tools_panel.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut self.active_tab,
                    ToolTab::TransmitPresets,
                    "💬 Send & Presets",
                );
                ui.selectable_value(&mut self.active_tab, ToolTab::ModbusHelper, "⚙ Modbus RTU");
                ui.selectable_value(
                    &mut self.active_tab,
                    ToolTab::ProtocolAnalyzer,
                    "🔬 Protocol Analyzer",
                );
                ui.selectable_value(&mut self.active_tab, ToolTab::Telemetry, "📈 Telemetry");
                ui.selectable_value(&mut self.active_tab, ToolTab::BinaryFile, "📁 Binary File");
                ui.selectable_value(
                    &mut self.active_tab,
                    ToolTab::Scripting,
                    "📜 Rhai Scripting",
                );
                ui.selectable_value(
                    &mut self.active_tab,
                    ToolTab::SystemLog,
                    "📋 System Console Log",
                );
            });

            ui.separator();

            match self.active_tab {
                ToolTab::TransmitPresets => {
                    ui::tabs::presets::render_presets_tab(self, ui);
                }
                ToolTab::ModbusHelper => {
                    ui::tabs::modbus_helper::render_modbus_tab(self, ui);
                }
                ToolTab::ProtocolAnalyzer => {
                    ui::tabs::protocol_analyzer::render_protocol_tab(self, ui);
                }
                ToolTab::Telemetry => {
                    ui::tabs::telemetry::render_telemetry_tab(self, ui);
                }
                ToolTab::BinaryFile => {
                    ui::tabs::binary_file::render_binary_file_tab(self, ui);
                }
                ToolTab::Scripting => {
                    ui::tabs::scripting::render_scripting_tab(self, ui);
                }
                ToolTab::SystemLog => {
                    ui::tabs::system_log::render_system_log_tab(self, ui);
                }
            }
        });

        // 4. CENTRAL PANEL: Primary Serial Terminal Display
        egui::CentralPanel::default().show(ui, |ui| {
            ui::terminal::render_terminal(self, ui);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_app() -> SerialForgeApp {
        let (cmd_tx, _cmd_rx) = unbounded();
        let (_evt_tx, evt_rx) = unbounded();
        let (_script_rx_tx, script_rx_rx) = unbounded();
        let (formatting_req_tx, _formatting_req_rx) = unbounded();
        let (_formatting_res_tx, formatting_res_rx) = unbounded();

        let (script_telemetry_tx, script_telemetry_rx) = std::sync::mpsc::channel();
        SerialForgeApp {
            available_ports: vec!["/dev/ttyUSB0".into()],
            selected_port: "/dev/ttyUSB0".into(),
            baud_rate: 115_200,
            data_bits: DataBits::Eight,
            stop_bits: StopBits::One,
            parity: Parity::None,
            flow_control: FlowControl::None,
            baud_input: "115200".into(),
            auto_reconnect: false,
            reconnect_timer: None,
            rts: false,
            dtr: false,
            pin_seq_preset: PinSequencePreset::Esp32Bootloader,
            pin_seq_hold_ms: crate::config::DEFAULT_PIN_HOLD_MS,
            pin_seq_delay_ms: crate::config::DEFAULT_PIN_DELAY_MS,
            pin_seq_on_connect: false,
            is_connected: true,
            dark_mode: false,
            cmd_tx,
            evt_rx,
            script_rx_rx,
            rx_buffer: TerminalByteRing::new(
                crate::config::MAX_RX_BUFFER_SIZE,
                crate::config::MAX_TERMINAL_LINES,
            ),
            rx_entries: TerminalEntryRing::new(
                crate::config::MAX_TERMINAL_LINES,
                crate::config::MAX_RX_BUFFER_SIZE,
            ),
            rx_buffer_cap_bytes: crate::config::MAX_RX_BUFFER_SIZE,
            terminal_line_cap: crate::config::MAX_TERMINAL_LINES,
            view_mode: ViewMode::Ascii,
            show_timestamps: false,
            formatted_text: String::new(),
            format_dirty: false,
            is_formatting_async: false,
            last_format_request_at: None,
            formatting_req_tx,
            formatting_res_rx,
            current_format_req_id: 0,
            auto_scroll: true,
            rx_bytes: 0,
            tx_bytes: 0,
            search_query: String::new(),
            search_is_regex: false,
            search_case_sensitive: false,
            search_match_count: 0,
            current_search_idx: 0,
            scroll_to_search_idx: None,
            show_search_bar: false,
            filter_text: String::new(),
            filter_is_regex: false,
            filter_invert: false,
            log_file: None,
            log_file_path: None,
            log_file_bytes: 0,
            active_tab: ToolTab::TransmitPresets,
            send_text: String::new(),
            send_as_hex: false,
            line_ending: LineEnding::Crlf,
            cmd_history: Vec::new(),
            cmd_history_idx: None,
            repeat_send_enabled: false,
            repeat_send_interval_ms: 1000,
            last_repeat_send: None,
            preconfig_commands: Vec::new(),
            new_preconfig_name: String::new(),
            new_preconfig_cmd: String::new(),
            modbus_subtab: ModbusSubTab::default(),
            modbus_slave_id: 1,
            modbus_function: crate::modbus::ModbusFunction::ReadHoldingRegisters,
            modbus_address: 0,
            modbus_value_or_count: 10,
            modbus_hex_input: String::new(),
            framing_mode: crate::protocol::FramingMode::None,
            custom_frame_start: String::new(),
            custom_frame_end: String::new(),
            fixed_frame_len: 16,
            interleaved_view: false,
            last_entry_instant: None,
            schema_toml_text: crate::protocol_schema::EXAMPLE_TELEMETRY_TOML.to_string(),
            schema_dir: None,
            schema_error: None,
            show_schema_editor: false,
            inspected_frame: None,
            schema_framer: None,
            telemetry: crate::telemetry::TelemetryStore::default(),
            telemetry_parse_mode: crate::telemetry::TelemetryParseMode::Auto,
            script_telemetry_tx,
            script_telemetry_rx,
            file_path: None,
            chunk_size: 256,
            chunk_delay_ms: 10,
            file_progress: None,
            script_text: String::new(),
            script_running: Arc::new(AtomicBool::new(false)),
            script_log: Arc::new(Mutex::new(Vec::new())),
            system_log: Vec::new(),
            status_msg: "Connected".into(),
        }
    }

    #[test]
    fn test_compute_formatted_text_ascii() {
        let mut app = create_test_app();
        app.rx_buffer.replace_with(b"Hello, SerialForge!");
        app.view_mode = ViewMode::Ascii;
        assert_eq!(app.compute_formatted_text(), "Hello, SerialForge!");
    }

    #[test]
    fn test_compute_formatted_text_hex() {
        let mut app = create_test_app();
        app.rx_buffer.replace_with(&[0xDE, 0xAD, 0xBE, 0xEF]);
        app.view_mode = ViewMode::Hex;
        assert_eq!(app.compute_formatted_text(), "DE AD BE EF");
    }

    #[test]
    fn test_compute_formatted_text_mixed() {
        let mut app = create_test_app();
        app.rx_buffer.replace_with(&[0x41, 0x42, 0x00, 0x43]);
        app.view_mode = ViewMode::Mixed;
        let formatted = app.compute_formatted_text();
        assert!(formatted.contains("41 42 00 43"));
        assert!(formatted.contains("AB.C"));
    }

    #[test]
    fn test_command_history_deduplication() {
        let mut app = create_test_app();
        app.send_string_command("AT".into());
        app.send_string_command("AT".into());
        assert_eq!(app.cmd_history, vec!["AT".to_string()]);
        app.send_string_command("ATI".into());
        assert_eq!(app.cmd_history, vec!["AT".to_string(), "ATI".to_string()]);
    }

    #[test]
    fn test_send_as_hex() {
        let mut app = create_test_app();
        app.send_as_hex = true;
        app.send_string_command("01 03 00 00 00 02 C4 0B".into());
        assert_eq!(app.tx_bytes, 8);
    }

    #[test]
    fn test_system_log_capping() {
        let mut app = create_test_app();
        for i in 0..MAX_SYSTEM_LOG_ENTRIES + 100 {
            app.log_system(&format!("log {i}"));
        }
        assert_eq!(app.system_log.len(), MAX_SYSTEM_LOG_ENTRIES);
    }

    #[test]
    fn test_show_timestamps_formatting() {
        let mut app = create_test_app();
        app.show_timestamps = true;
        app.rx_entries.push(crate::types::TerminalEntry {
            timestamp: chrono::Local::now(),
            data: b"HELLO WORLD\n".to_vec(),
            direction: crate::types::EntryDirection::Rx,
            elapsed_since_prev_ms: None,
        });
        let formatted = app.compute_formatted_text();
        assert!(formatted.contains("HELLO WORLD"));
        assert!(formatted.starts_with('['));
    }

    #[test]
    fn test_filter_text_substring_and_invert() {
        let mut app = create_test_app();
        app.view_mode = ViewMode::Ascii;
        app.rx_buffer
            .replace_with(b"INFO: system ok\nWARN: temperature high\nERROR: device failed\n");

        // Substring match
        app.filter_text = "ERROR".to_string();
        app.filter_is_regex = false;
        app.filter_invert = false;
        let formatted = app.compute_formatted_text();
        assert_eq!(formatted, "ERROR: device failed\n");

        // Invert match
        app.filter_invert = true;
        let formatted_inv = app.compute_formatted_text();
        assert_eq!(formatted_inv, "INFO: system ok\nWARN: temperature high\n");
    }

    #[test]
    fn test_filter_text_regex() {
        let mut app = create_test_app();
        app.view_mode = ViewMode::Ascii;
        app.rx_buffer
            .replace_with(b"INFO: normal\nWARN: high\nERROR: fatal\nDEBUG: trace\n");

        app.filter_text = "ERROR|WARN".to_string();
        app.filter_is_regex = true;
        app.filter_invert = false;
        let formatted = app.compute_formatted_text();
        assert_eq!(formatted, "WARN: high\nERROR: fatal\n");
    }

    #[test]
    fn test_interleaved_tx_rx_view() {
        let mut app = create_test_app();
        app.view_mode = ViewMode::Ascii;
        app.interleaved_view = true;

        app.rx_entries.push(crate::types::TerminalEntry {
            timestamp: chrono::Local::now(),
            data: b"AT+PING\n".to_vec(),
            direction: crate::types::EntryDirection::Tx,
            elapsed_since_prev_ms: None,
        });

        app.rx_entries.push(crate::types::TerminalEntry {
            timestamp: chrono::Local::now(),
            data: b"OK\n".to_vec(),
            direction: crate::types::EntryDirection::Rx,
            elapsed_since_prev_ms: Some(42),
        });

        let formatted = app.compute_formatted_text();
        assert!(formatted.contains("TX: AT+PING"));
        assert!(formatted.contains("RX: OK"));
    }

    #[test]
    fn test_pin_sequence_triggered_on_connect_when_enabled() {
        let (cmd_tx, cmd_rx) = unbounded();
        let (evt_tx, evt_rx) = unbounded();
        let (_script_rx_tx, script_rx_rx) = unbounded();
        let (formatting_req_tx, _formatting_req_rx) = unbounded();
        let (_formatting_res_tx, formatting_res_rx) = unbounded();

        let mut app = create_test_app();
        app.cmd_tx = cmd_tx;
        app.evt_rx = evt_rx;
        app.script_rx_rx = script_rx_rx;
        app.formatting_req_tx = formatting_req_tx;
        app.formatting_res_rx = formatting_res_rx;
        app.is_connected = false;
        app.pin_seq_on_connect = true;
        app.pin_seq_preset = PinSequencePreset::Esp32Reset;
        app.pin_seq_hold_ms = 120;
        app.pin_seq_delay_ms = 40;

        evt_tx
            .send(RxEvent::Connected("/dev/ttyUSB0".into()))
            .unwrap();
        app.handle_events();

        match cmd_rx.try_recv().unwrap() {
            TxCmd::RunPinSequence { name, steps, .. } => {
                assert!(name.contains("Reset"));
                assert_eq!(steps.len(), 2);
                assert_eq!(steps[0].delay_ms, 120);
                assert_eq!(steps[1].delay_ms, 40);
            }
            other => panic!("expected RunPinSequence, got {other:?}"),
        }
    }

    #[test]
    fn test_update_buffer_limits_trims_rx_buffer_and_entries() {
        let mut app = create_test_app();
        app.rx_buffer.push_slice(b"line1\nline2\nline3\nline4\n");
        for i in 0..5 {
            app.rx_entries.push(crate::types::TerminalEntry {
                timestamp: chrono::Local::now(),
                data: vec![i; 10],
                direction: crate::types::EntryDirection::Rx,
                elapsed_since_prev_ms: None,
            });
        }

        app.update_buffer_limits(25, 2);
        assert_eq!(app.rx_buffer.newline_count(), 2);
        assert_eq!(app.rx_buffer.to_vec(), b"line3\nline4\n");
        assert_eq!(app.rx_entries.len(), 2);
        assert!(app.format_dirty);
    }
}
