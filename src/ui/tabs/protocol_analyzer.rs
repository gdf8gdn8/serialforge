use crate::app::SerialForgeApp;
use crate::protocol::{
    FramingMode,
    extract_packets,
};
use crate::protocol_schema::{
    DecodedFrame,
    EXAMPLE_MSGPACK_TOML,
    EXAMPLE_TELEMETRY_TOML,
    ProtocolFramer,
    ProtocolSchema,
};
use eframe::egui;
use rfd::FileDialog;

pub fn render_protocol_tab(app: &mut SerialForgeApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("🔬 Packet Delimiter & Framing Protocol Analyzer")
                .strong()
                .size(15.0),
        );
        ui.separator();
        ui.checkbox(
            &mut app.interleaved_view,
            "🔀 Bidirectional TX/RX Interleaving",
        )
        .on_hover_text(
            "Intertwine TX transmissions and RX responses in real-time with round-trip delta ms",
        );
    });

    ui.horizontal(|ui| {
        ui.label("Framing Delimiter:");
        egui::ComboBox::from_id_salt("framing_mode_select")
            .selected_text(app.framing_mode.description())
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut app.framing_mode,
                    FramingMode::None,
                    FramingMode::None.description(),
                );
                ui.selectable_value(
                    &mut app.framing_mode,
                    FramingMode::StxEtx,
                    FramingMode::StxEtx.description(),
                );
                ui.selectable_value(
                    &mut app.framing_mode,
                    FramingMode::DleStxEtx,
                    FramingMode::DleStxEtx.description(),
                );
                ui.selectable_value(
                    &mut app.framing_mode,
                    FramingMode::Slip,
                    FramingMode::Slip.description(),
                );
                ui.selectable_value(
                    &mut app.framing_mode,
                    FramingMode::Cobs,
                    FramingMode::Cobs.description(),
                );
                ui.selectable_value(
                    &mut app.framing_mode,
                    FramingMode::CustomDelimiter,
                    FramingMode::CustomDelimiter.description(),
                );
                ui.selectable_value(
                    &mut app.framing_mode,
                    FramingMode::FixedLength,
                    FramingMode::FixedLength.description(),
                );
                ui.selectable_value(
                    &mut app.framing_mode,
                    FramingMode::DeclarativeSchema,
                    FramingMode::DeclarativeSchema.description(),
                );
            });

        match app.framing_mode {
            FramingMode::CustomDelimiter => {
                ui.label("Start (Hex):");
                ui.add(
                    egui::TextEdit::singleline(&mut app.custom_frame_start)
                        .desired_width(50.0)
                        .hint_text("02"),
                );
                ui.label("End (Hex):");
                ui.add(
                    egui::TextEdit::singleline(&mut app.custom_frame_end)
                        .desired_width(50.0)
                        .hint_text("03"),
                );
            }
            FramingMode::FixedLength => {
                ui.label("Length:");
                ui.add(
                    egui::DragValue::new(&mut app.fixed_frame_len)
                        .range(1..=1024)
                        .suffix(" bytes"),
                );
            }
            FramingMode::DeclarativeSchema => {
                if ui.button("📂 Load .toml").clicked()
                    && let Some(path) = FileDialog::new()
                        .add_filter("TOML Protocol Schema", &["toml"])
                        .pick_file()
                {
                    match std::fs::read_to_string(&path) {
                        Ok(content) => {
                            app.schema_toml_text = content;
                            app.schema_dir = path.parent().map(std::path::Path::to_path_buf);
                            app.schema_error = None;
                            app.inspected_frame = None;
                        }
                        Err(e) => {
                            app.schema_error = Some(format!("Failed to read schema: {e}"));
                        }
                    }
                }
                if ui.button("📋 Telemetry").clicked() {
                    app.schema_toml_text = EXAMPLE_TELEMETRY_TOML.to_string();
                    app.schema_dir = None;
                    app.schema_error = None;
                    app.inspected_frame = None;
                }
                if ui.button("📦 MsgPack").clicked() {
                    app.schema_toml_text = EXAMPLE_MSGPACK_TOML.to_string();
                    app.schema_dir = None;
                    app.schema_error = None;
                    app.inspected_frame = None;
                }
                let editor_lbl = if app.show_schema_editor {
                    "📝 Hide Editor"
                } else {
                    "📝 Edit Schema"
                };
                if ui.button(editor_lbl).clicked() {
                    app.show_schema_editor = !app.show_schema_editor;
                }
            }
            _ => {}
        }

        ui.separator();
        if ui.button("🗑 Clear Inspector Buffer").clicked() {
            app.clear_terminal_buffers();
            app.inspected_frame = None;
        }
    });

    ui.separator();

    if app.framing_mode == FramingMode::DeclarativeSchema {
        render_declarative_schema_view(app, ui);
        return;
    }

    // Parse custom delimiter hex if applicable
    let custom_start = if app.framing_mode == FramingMode::CustomDelimiter {
        let cleaned: String = app
            .custom_frame_start
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        hex::decode(&cleaned).unwrap_or_default()
    } else {
        Vec::new()
    };
    let custom_end = if app.framing_mode == FramingMode::CustomDelimiter {
        let cleaned: String = app
            .custom_frame_end
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        hex::decode(&cleaned).unwrap_or_default()
    } else {
        Vec::new()
    };

    // Render extracted framed packets in table
    egui::ScrollArea::vertical()
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            egui::Grid::new("protocol_packets_grid")
                .striped(true)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("#").strong());
                    ui.label(egui::RichText::new("Time").strong());
                    ui.label(egui::RichText::new("Dir").strong());
                    ui.label(egui::RichText::new("RTT (Δ)").strong());
                    ui.label(egui::RichText::new("Raw Bytes").strong());
                    ui.label(egui::RichText::new("Decoded Payload").strong());
                    ui.label(egui::RichText::new("Size").strong());
                    ui.end_row();

                    let mut pkt_num = 1;
                    for entry in &app.rx_entries {
                        let packets = extract_packets(
                            &entry.data,
                            app.framing_mode,
                            &custom_start,
                            &custom_end,
                            app.fixed_frame_len,
                        );

                        let time_str = entry.timestamp.format("%H:%M:%S%.3f").to_string();
                        let dir_text = match entry.direction {
                            crate::types::EntryDirection::Tx => egui::RichText::new("TX ▶")
                                .color(egui::Color32::from_rgb(80, 180, 240))
                                .strong(),
                            crate::types::EntryDirection::Rx => egui::RichText::new("◀ RX")
                                .color(egui::Color32::from_rgb(100, 220, 120))
                                .strong(),
                        };

                        let rtt_str = match entry.elapsed_since_prev_ms {
                            Some(ms) => format!("+{ms} ms"),
                            None => "-".to_string(),
                        };

                        for (raw, payload) in packets {
                            ui.label(pkt_num.to_string());
                            ui.monospace(&time_str);
                            ui.label(dir_text.clone());
                            ui.monospace(
                                egui::RichText::new(&rtt_str)
                                    .color(egui::Color32::from_rgb(200, 180, 80)),
                            );

                            let raw_hex: Vec<String> =
                                raw.iter().map(|b| format!("{b:02X}")).collect();
                            ui.monospace(raw_hex.join(" "));

                            let payload_ascii = String::from_utf8_lossy(&payload);
                            let clean_ascii: String = payload_ascii
                                .chars()
                                .map(|c| if c.is_control() { '.' } else { c })
                                .collect();
                            ui.monospace(clean_ascii);

                            ui.label(format!("{}B", payload.len()));
                            ui.end_row();
                            pkt_num += 1;
                        }
                    }
                });
        });
}

fn render_declarative_schema_view(app: &mut SerialForgeApp, ui: &mut egui::Ui) {
    if app.show_schema_editor {
        ui.label(egui::RichText::new("Declarative TOML Protocol Schema:").strong());
        egui::ScrollArea::vertical()
            .id_salt("schema_toml_editor_scroll")
            .max_height(180.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut app.schema_toml_text)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY),
                );
            });
        ui.separator();
    }

    let framer_res = ProtocolSchema::from_toml_str(&app.schema_toml_text)
        .and_then(|schema| ProtocolFramer::new(schema, app.schema_dir.as_deref()));

    let mut framer = match framer_res {
        Ok(f) => {
            app.schema_error = None;
            ui.horizontal(|ui| {
                ui.colored_label(
                    egui::Color32::from_rgb(80, 190, 110),
                    format!(
                        "✅ Schema: {} | Mode: {:?} | Checksum: {:?} | Fields: {}",
                        f.schema().protocol.name,
                        f.schema().framing.mode,
                        f.schema().checksum.kind,
                        f.schema().fields.len()
                    ),
                );
            });
            f
        }
        Err(err) => {
            app.schema_error = Some(err.clone());
            ui.colored_label(egui::Color32::from_rgb(220, 80, 80), format!("❌ {err}"));
            return;
        }
    };

    if let Some(ref frame) = app.inspected_frame.clone() {
        render_frame_inspector(frame, ui, &mut app.inspected_frame);
        ui.separator();
    }

    egui::ScrollArea::vertical()
        .id_salt("schema_decoded_frames_scroll")
        .auto_shrink([false; 2])
        .show(ui, |ui| {
            egui::Grid::new("schema_decoded_frames_grid")
                .striped(true)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    ui.label(egui::RichText::new("#").strong());
                    ui.label(egui::RichText::new("Time").strong());
                    ui.label(egui::RichText::new("Dir").strong());
                    ui.label(egui::RichText::new("CRC").strong());
                    ui.label(egui::RichText::new("Decoded Fields").strong());
                    ui.label(egui::RichText::new("Raw Bytes").strong());
                    ui.label(egui::RichText::new("Inspect").strong());
                    ui.end_row();

                    let mut pkt_num = 1;
                    for entry in &app.rx_entries {
                        let frames = framer.feed(&entry.data);
                        let time_str = entry.timestamp.format("%H:%M:%S%.3f").to_string();
                        let dir_text = match entry.direction {
                            crate::types::EntryDirection::Tx => egui::RichText::new("TX ▶")
                                .color(egui::Color32::from_rgb(80, 180, 240))
                                .strong(),
                            crate::types::EntryDirection::Rx => egui::RichText::new("◀ RX")
                                .color(egui::Color32::from_rgb(100, 220, 120))
                                .strong(),
                        };

                        for frame in frames {
                            ui.label(pkt_num.to_string());
                            ui.monospace(&time_str);
                            ui.label(dir_text.clone());

                            if frame.crc_range.is_some() {
                                if frame.crc_valid {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(80, 190, 110),
                                        "✅ OK",
                                    );
                                } else {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(220, 80, 80),
                                        "❌ BAD",
                                    );
                                }
                            } else {
                                ui.label("-");
                            }

                            let mut summary_parts: Vec<String> = frame
                                .fields
                                .iter()
                                .map(|f| format!("{}={}", f.name, f.display))
                                .collect();
                            for (k, v) in &frame.hook_output {
                                summary_parts.push(format!("{k}={v}"));
                            }
                            ui.monospace(summary_parts.join(" | "));

                            let raw_hex: Vec<String> =
                                frame.raw_bytes.iter().map(|b| format!("{b:02X}")).collect();
                            ui.monospace(raw_hex.join(" "));

                            if ui
                                .button("🔍")
                                .on_hover_text("Inspect frame bytes & fields")
                                .clicked()
                            {
                                app.inspected_frame = Some(frame);
                            }
                            ui.end_row();
                            pkt_num += 1;
                        }
                    }
                });
        });
}

fn render_frame_inspector(
    frame: &DecodedFrame,
    ui: &mut egui::Ui,
    inspected_slot: &mut Option<DecodedFrame>,
) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("🔍 Live Frame Inspector").strong());
            ui.monospace(frame.timestamp.format("%H:%M:%S%.3f").to_string());
            if let Some(ref ann) = frame.hook_annotation {
                ui.colored_label(egui::Color32::from_rgb(230, 160, 50), format!("[{ann}]"));
            }
            if let (Some(exp), Some(act)) = (frame.crc_expected, frame.crc_actual) {
                let msg = format!("CRC: actual=0x{act:X}, expected=0x{exp:X}");
                if frame.crc_valid {
                    ui.colored_label(egui::Color32::from_rgb(80, 190, 110), msg);
                } else {
                    ui.colored_label(egui::Color32::from_rgb(220, 80, 80), msg);
                }
            }
            if ui.button("✖ Close").clicked() {
                *inspected_slot = None;
            }
        });

        if let Some((start, end)) = frame.header_range {
            let hdr_hex: Vec<String> = frame.raw_bytes[start..end]
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect();
            ui.monospace(format!("Header [{start}..{end}]: {}", hdr_hex.join(" ")));
        }

        for field in &frame.fields {
            let range_str = match field.byte_range {
                Some((s, e)) => format!("[{s}..{e}]"),
                None => String::new(),
            };
            ui.monospace(format!("  {} {range_str}: {}", field.name, field.display));
        }

        if !frame.hook_output.is_empty() {
            ui.label(egui::RichText::new("Rhai Hook Output:").strong());
            for (k, v) in &frame.hook_output {
                ui.monospace(format!("  {k}: {v}"));
            }
        }
    });
}
