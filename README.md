# serialforge

A fast, modern, cross-platform serial terminal inspired by **HTerm** and **SerialGUI-rs**. Built with Rust, featuring an **`egui`** hardware-accelerated GUI, **`serialport-rs`** for low-level hardware communication, and an embedded **Rhai scripting engine**.

---

## 🌟 Key Features

* **Cross-Platform**: Runs natively on Linux, macOS, and Windows.
* **Non-Blocking Architecture & Async Background Processing**:
  * Multi-threaded design using `crossbeam-channel` keeps the UI responsive (60+ FPS) even during high-throughput serial transfers.
  * Dedicated background worker for asynchronous terminal text formatting and live regex filtering to eliminate GUI frame drops.
* **Display Modes**: Live switching between **ASCII**, **HEX**, and **Mixed** (HEX + ASCII side-by-side) terminal output views.
* **Line Timestamps & ANSI Escape Sequences**:
  * Optional millisecond-precision timestamps (`[HH:MM:SS.mmm]`) per received line or chunk.
  * Real-time ANSI/VT100 16-color code parsing and syntax rendering.
* **Terminal Search & Live Filtering**:
  * In-terminal interactive search (`Ctrl+F`) with regex, case sensitivity, match counting, and next/previous match jump navigation.
  * Live regex & substring line filter with an invert ("exclude") match option.
* **Modbus RTU Master Helper**:
  * Visual frame builder with automatic CRC-16 calculation for Read Coils, Discrete Inputs, Holding Registers, Input Registers, Write Single Coil/Register, and Multiple Coils/Registers.
  * Interactive CRC-16 calculator, validator, and response/exception decoder.
* **Protocol Framing Inspector & Delimiters**:
  * Discrete packet inspector supporting **STX-ETX** (`0x02`...`0x03`), **DLE-STX / DLE-ETX** (binary framing with byte unstuffing), **SLIP** (`0xC0`), **COBS** (`0x00`), custom hex delimiters, and fixed byte length slicing.
  * **Bidirectional TX+RX Interleaving**: View transmitted commands and received responses intertwined in chronological sequence with round-trip delta latency (`+Δ ms`).
* **Session Logging & Export**:
  * Live log-to-file stream capture to disk.
  * Export current terminal view snapshot directly to a file.
* **Connection Resilience & Ergonomics**:
  * Auto-reconnect on device reboot or USB hotplug resets.
  * Custom baud rate manual input in addition to common presets.
* **Flexible EOL & Binary/HEX Send Modes**:
  * Support for `None`, `NULL (0x00)`, `CR (\r)`, `LF (\n)`, `CRLF (\r\n)`, and `ETX (0x03)`.
  * HEX transmission mode (`01 03 00 00 00 0A C5 CD`) for raw binary protocols without UTF-8 encoding.
  * Configurable repeat/periodic transmission timer.
* **Command History & Macro Keyboard Shortcuts**:
  * Step through sent commands using `Up` / `Down` arrow keys or the history drop-down.
  * Preconfigured command macro presets with configurable keybindings (`F1`–`F12`, `Ctrl+1`–`Ctrl+9`).
  * Instant automation hotkeys: `F5` to run scripts and `Shift+F5` to abort.
* **Paced Binary File Transfer**:
  * Send firmware/binary payloads via native file dialog (`rfd`).
  * Configurable **chunk size** and **inter-chunk delay (ms)** with live progress tracking.
* **Extended Rhai Scripting Engine**:
  * Execute test sequences and automation scripts in the background.
  * Built-in syntax-highlighted code editor with clipboard pasting.
  * Comprehensive API: `serial_send`, `serial_write_hex`, `serial_write_bytes`, `serial_read_line`, `serial_wait_for`, `sleep_ms`, `export_report`, `modbus_crc16`, `modbus_build_read_holding`, `modbus_build_write_register`, and `modbus_decode_response`.
* **System Console Log**: Separate diagnostic window recording timestamped connection events, transfers, script logs, and hardware errors.
* **Theme Switcher**: Instant toggle between **Dark** and **Light** themes.

---

## 🏗 System Architecture

```
┌────────────────────────────────────────────────────────┐
│                   egui Frontend UI                     │
│       (Main Thread - 60+ FPS Rendering Engine)         │
└──────────────┬──────────────────────────▲──────────────┘
               │ Commands                 │ Rx Bytes /
               │ (TxCmd)                  │ RxEvents
               ▼                          │
┌─────────────────────────────────────────┴──────────────┐
│                  Serial Worker Thread                  │
│       (Dedicated I/O Thread via serialport-rs)         │
└──────────────────────────┬─────────────────────────────┘
                           │
                           ▼
                  Physical Serial Device
                (USB-UART / RS-232 / TTL)

```

---

## 📋 Prerequisites

### Linux Dependencies

`serialport-rs` requires `pkg-config` and `libudev` header files on Linux systems:

* **Ubuntu / Debian**:
```bash
sudo apt update
sudo apt install pkg-config libudev-dev

```


* **Arch Linux**:
```bash
sudo pacman -S pkgconf systemd

```


* **Fedora**:
```bash
sudo dnf install pkgconf-pkg-config systemd-devel

```

* **Gentoo** Ebuild (serialforge-0.1.0.ebuild)
source is und packageing/serialforge.ebuild
Place in your custom overlay at dev-embedded/serialforge/serialforge-0.1.0.ebuild:


---

## 🚀 Quick Start

### 1. Clone the Repository

```bash
git clone https://github.com/your-username/serialforge.git
cd serialforge

```

### 2. Build and Run

```bash
cargo run --release

```

---

## 📜 Rhai Scripting API

`serialforge` integrates the **Rhai** scripting engine, allowing you to write automated test sequences directly inside the application.

### Available Functions

| Function | Return Type | Description |
| --- | --- | --- |
| `serial_send("text")` | `()` | Sends the string payload to the connected serial port. |
| `serial_write_hex("01 03 ...")` | `()` | Decodes hex string and sends raw bytes. |
| `serial_write_bytes([1, 2, 3])` | `()` | Sends an array of raw byte integers. |
| `serial_read_line(timeout_ms)` | `String` | Blocks up to `timeout_ms` waiting for a line ending in `\r` or `\n`. |
| `serial_wait_for("pattern", timeout_ms)` | `bool` | Waits up to `timeout_ms` for a matching substring pattern. |
| `serial_set_rts(val)` / `serial_set_dtr(val)` | `()` | Sets the RTS or DTR hardware control line state. |
| `serial_pulse_rts(hold_ms)` / `serial_pulse_dtr(hold_ms)` | `()` | Pulses RTS or DTR for `hold_ms` and releases before returning. |
| `serial_run_pin_sequence("esp32_boot")` | `bool` | Runs a preset (`esp32_boot`, `esp32_reset`, `arduino_reset`, `pulse_rts`, `pulse_dtr`); optional `(preset, hold_ms, delay_ms)` overload. |
| `sleep_ms(ms)` | `()` | Sleeps execution for specified milliseconds. |
| `export_report("file.csv", content)` | `bool` | Appends report data or metrics directly to disk. |
| `modbus_crc16([slave, func, ...])` | `i64` | Calculates Modbus RTU CRC-16 checksum. |
| `modbus_build_read_holding(slave, addr, count)` | `Array` | Builds Read Holding Registers request with CRC. |
| `modbus_build_write_register(slave, addr, val)` | `Array` | Builds Write Single Register request with CRC. |
| `modbus_decode_response([bytes])` | `String` | Decodes Modbus RTU response frame into human-readable text. |
| `print("message")` | `()` | Prints output to the Script Execution Log panel. |

### Example Script

```rhai
// Modbus RTU Query & Report Automation Script
print("Starting Modbus RTU query sequence...");

// Build Read Holding Registers frame (Slave 1, Address 0, Count 2)
let frame = modbus_build_read_holding(1, 0, 2);
serial_write_bytes(frame);

// Wait for response line or data within 1000 ms
sleep_ms(150);
let resp = serial_read_line(1000);
print("Raw Response: " + resp);

// Assert expectation
if serial_wait_for("OK", 500) {
    print("Device reported ready!");
}

// Log test results
export_report("modbus_run.log", `Run at ${resp}\n`);
print("Test completed.");
```

---

## 🗺️ Roadmap & Planned Features

See [TODO.md](TODO.md) for the active roadmap, feature suggestions, and planned milestones (session logging, hotplug auto-reconnect, hex input mode, line timestamps, and telemetry plotting).

---

## License & AI Provenance

This project is licensed under the [MIT License](LICENSE).

This repository contains AI-assisted code generation. For full disclosures on human vs. AI authorship, copyright status, and third-party dependency tracking, see [`PROVENANCE.md`](PROVENANCE.md) and [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md).
