# serialforge TODO & Feature Roadmap

This document outlines planned improvements, feature suggestions, and architectural milestones for **serialforge**.

---

## 🎯 Upcoming Feature Roadmap

### 1. Terminal Capture & Session Logging
- [x] **Log-to-File (Stream Capture)**: Live streaming of raw bytes or formatted text to a user-selected timestamped file (e.g. `session_YYYY-MM-DD_HH-MM.log`).
- [x] **Export Console Buffer**: Button to quickly dump the currently buffered terminal view (ASCII, HEX, or Mixed) to disk.

### 2. Connection Resilience & Ergonomics
- [x] **USB Hotplug & Auto-Reconnect**: Detect temporary device resets/disconnects (e.g., during firmware flashing) and automatically re-open the serial port after a configurable interval.
- [x] **Custom Baud Rate Input**: Allow manual entry of arbitrary/non-standard baud rates in addition to the dropdown presets.

### 3. Data Transmission Enhancements
- [x] **HEX / Binary Send Mode**: Option in the Transmit bar to send raw byte sequences (e.g. `01 03 00 00 00 0A C5 CD` or Modbus RTU frames) directly without UTF-8 encoding.
- [x] **Repeat / Periodic Transmit**: Interval timer to repeatedly send a preset or string every $N$ milliseconds.

### 4. Terminal Display & Timestamps
- [x] **Line-by-Line Timestamps**: Toggle timestamp prefixes per received line or packet (e.g. `[11:42:05.123] RX: <data>`) to aid protocol latency and jitter analysis.
- [x] **ANSI / VT100 Escape Sequence Support**: Basic color/formatting decoding for embedded serial console output.

### 5. Extended Automation & Scripting (Rhai)
- [x] **Binary & Hex Helpers in Rhai**: Built-in methods like `serial_write_hex("01 03 ...")` and raw byte slice helpers.
- [x] **Pattern Wait Helper**: `serial_wait_for(pattern, timeout_ms)` to simplify expectation assertions.
- [x] **Report Export**: Allow scripts to write results or metrics directly to CSV/JSON test logs.

### 6. Real-time Telemetry & Plotting
- [x] **egui_plot Integration**: Optional telemetry plotting tab to graph real-time values from CSV or key-value streams (e.g., sensor readings, ADC channels).
- [x] **Multi-Channel & Legend Controls**: Channel visibility toggles, axis auto-scaling, customizable series colors, and sample rate downsampling.

### 7. Search & Terminal Filtering
- [x] **Console Search & Highlight**: Search bar (`Ctrl+F`) within the terminal view to match regex or plain substrings with match counts and next/previous jumping.
- [x] **Live Regex Line Filter**: Real-time filter field to display only lines matching an expression (e.g. `ERROR|WARN`), with an invert match ("exclude") option.

### 8. Automation & Hardware Control
- [x] **Modbus RTU Master Helper**: Visual tool or script utilities to calculate CRC-16 checksums, build frames (Read Holding Registers, Write Single Coil), and decode responses.
- [x] **Pin Signal Trigger Actions (RTS/DTR)**: Automated toggle sequences for target reboot into bootloader (e.g., ESP32 / Arduino auto-reset sequences on connect or script trigger).
- [x] **Macro Keyboard Shortcuts**: Configurable keybindings (`F1`-`F12`, `Ctrl+1..9`) to trigger user presets or launch automation scripts instantly.

### 9. Protocol Analyzers & Inspections
- [x] **Packet Delimiter / Framing Inspector**: Configurable frame delimiter (e.g. SLIP `0xC0`, COBS, or fixed length) to break raw stream into discrete packet views.
- [x] **Bidirectional Packet Interleaving (TX + RX View)**: Visual indication in the terminal showing transmitted commands intertwined with received responses and round-trip elapsed times.

Your roadmap already covers the core ergonomics of a serial workbench (logging, hotplug, HEX/repeat TX, timestamps/ANSI, Rhai scripting, search/filter, Modbus RTU, macros, and SLIP/COBS/interleaving). Adding **dynamic protocol support** is a natural next step because custom embedded binary/ASCII frames quickly outgrow fixed delimiters or hardcoded Modbus helpers.

### 10. Dynamic Protocol Dissectors (Declarative + Rhai Hooks)

Instead of hardcoding each device protocol in Rust, support user-defined protocol schemas (e.g., TOML/JSON/YAML definitions) optionally paired with Rhai decoder callbacks:

* [x] **Header / Length-Prefixed Framing:** Define a preamble/magic bytes (`AA 55`), endianness, length field offset + width (e.g. `u16` big-endian payload length, including/excluding header/CRC), and checksum rule (CRC-8, CRC-16 Modbus/CCITT, CRC-32, XOR).
* [x] **Field-Level Decoding into Typed Columns/Trees:** Map byte offsets/bitfields to named fields (`msg_id: u8`, `flags: bitfield`, `temp_raw: i16` with scale `0.01`, `status: enum { 0: "OK", 1: "ERR" }`).
* [x] **Rhai Protocol Hooks:** Let a `.rhai` script act as a live decoder (`on_frame(bytes) -> map/string`) so users can decode proprietary state machines or custom payloads on the fly without recompiling `serialforge`.
* [x] **Live Frame Inspector Pane:** When clicking a packet in the interleaved TX/RX or framing view, show a hex/byte breakdown highlighting which bytes belong to header, payload fields, and checksum (plus a clear badge if CRC/checksum failed).

### 11. Stream-to-Telemetry Bridge (Connecting Dynamic Protocols to `egui_plot`)

Once incoming lines or binary frames are parsed into named fields, wire them directly into your planned **`egui_plot`** tab:

* [x] **Auto-Extract Numeric Fields:** Allow plotting any numeric field from a decoded binary frame or `key=value` / JSON / CSV log line without writing a custom parser per chart.
* [x] **Derived / Math Channels in Rhai:** Let scripts publish computed metrics (e.g., moving average, delta, unit conversion, or RSSI/latency stats) to a named plot series.
* [x] **Triggers & Threshold Markers:** Highlight out-of-range values on the plot and optionally trigger a Rhai script, log marker, or RTS/DTR pulse when a threshold is crossed.

### 12. Protocol Replay, Fuzzing & Capture Diffing

* **Capture Replay (PCAP-style / JSONL / Log):** Replay a recorded TX/RX session with original inter-frame timing, scaled speed (`0.5x`, `1x`, `5x`), or step-by-step single-packet stepping to reproduce firmware bugs offline.
* **Request/Response Latency & Timeout Tracking:** In the bidirectional TX/RX view, match commands to expected responses (by ID/prefix or window) and flag missing replies or latency spikes.

### 13. Practical Polish on Remaining Roadmap Items

* [x] **RTS/DTR Sequences:** Include common presets (e.g., ESP32 boot/reset timing profiles with configurable hold/delay in ms) and allow Rhai scripts to pulse `DTR`/`RTS` before `serial_wait_for(...)` so automated tests can test cold-boot output reliably.
* [x] **Large-Buffer Performance:** Since you're already thinking about stream capture and live regex filtering, keep terminal line storage in a bounded ring buffer with byte/line caps so high-baudrate streams (`921600` or `2000000` baud) don't stall `egui` frame times.

To support custom binary or ASCII wire protocols in `serialforge` without recompiling Rust code, keep the **framing + checksum + field extraction** declarative in TOML (or JSON), and use **Rhai** only for stateful sequences, custom checksums, or multi-branch payload interpretation.

### 14. [x] Declarative Protocol Schema (TOML)

A clean schema splits a frame into **framing rules** (how to find frame boundaries), **integrity checks**, **typed fields**, and **optional Rhai hooks**:
including msgpack support

```toml
[protocol]
name = "sensor_telemetry_v1"
endianness = "little"        # "little" | "big"

[framing]
mode = "header_length"      # "header_length" | "delimiter" | "fixed"
preamble = [0xAA, 0x55]     # Magic sync bytes
length_offset = 2           # Byte offset of length field inside frame
length_size = 1             # 1 | 2 | 4 bytes
length_includes_header = false
length_includes_crc = false
max_frame_size = 256

[checksum]
type = "crc16_modbus"       # "none" | "xor8" | "crc8_ccitt" | "crc16_modbus" | "crc16_ccitt" | "crc32" | "rhai"
position = "trailing"       # "trailing" (last N bytes of frame)
endianness = "little"
range = "after_preamble"    # "all_except_crc" | "after_preamble"

# Ordered byte/bit-slice extraction relative to start of frame
[[fields]]
name = "msg_type"
offset = 4
type = "u8"
enum = { 1 = "TELEMETRY", 2 = "ACK", 255 = "ERROR" }

[[fields]]
name = "flags"
offset = 5
type = "u8"
bits = [
  { name = "valid", mask = 0x01, shift = 0 },
  { name = "low_batt", mask = 0x02, shift = 1 },
]

[[fields]]
name = "temperature_c"
offset = 6
type = "i16"
scale = 0.01                # raw * scale + bias -> f64 for plots/tables
bias = 0.0
unit = "C"

[[fields]]
name = "payload_hex"
offset = 8
length_from = "dynamic_remaining" # up to start of trailing CRC
type = "bytes"

[hooks]
# Optional Rhai script path (relative to protocol file)
script = "decoders/sensor_telemetry.rhai"
on_frame = "decode_frame"

```

### 15. [x] Rhai Frame Decoder Hook (`sensor_telemetry.rhai`)

Passing a pre-parsed map (or raw byte array `Array` of `0..=255` ints) into Rhai lets scripts enrich decoded frames, compute derived values, or decode custom sub-types while keeping hot-path framing in Rust:

```rhai
// Called by serialforge after framing & checksum validation (or on CRC mismatch with `crc_ok == false`).
// `frame` is a Map containing:
//   - `raw`: Array of ints (0..255)
//   - `crc_ok`: bool
//   - `fields`: Map of decoded TOML fields
//
// Return a Map to merge extra computed fields, annotations, or plot series into the inspector/plotter.
fn decode_frame(frame) {
    let out = #{};
    let fields = frame.fields;

    if !frame.crc_ok {
        out.annotation = "CRC MISMATCH";
        return out;
    }

    if fields.msg_type == "TELEMETRY" {
        // Example: derive a plot-ready metric or flag an anomaly
        if fields.temperature_c > 85.0 {
            out.annotation = "OVERHEAT";
        }
        out.temp_f = fields.temperature_c * 1.8 + 32.0;
    } else if fields.msg_type == "ERROR" {
        let code = if frame.raw.len() > 8 { frame.raw[8] } else { -1 };
        out.annotation = "Device error code: " + code;
    }

    out
}

```

### 16. Suggested Rust Architecture in `serialforge`

1. [x] **Stream Framer (`ProtocolFramer`):** Feed incoming `u8` chunks from the serial reader task into a ring/byte buffer; emit `DecodedFrame { timestamp, raw_bytes, crc_valid, fields, hook_output }`. Resync cleanly on invalid CRC or oversized length fields so a single noise byte doesn't stall framing.
2. [x] **Typed Field Representation (`FieldValue`):** Use a compact enum (`Bool`, `Int(i64)`, `UInt(u64)`, `Float(f64)`, `Str(String)`, `Bytes(Vec<u8>)`) so **both** the Frame Inspector table/hex view and `egui_plot` can consume numeric values without re-parsing strings.
3. **Script Sandboxing:** Compile the `.rhai` file once on load into an `rhai::AST` with `Engine::new_raw()` + `OptimizationLevel::Simple` and a step/operation limit (`set_max_operations`) so a buggy script never freezes the UI thread.
