use crate::app::SerialForgeApp;
use crate::protocol::{
    FramingMode,
    extract_packets,
};
use eframe::egui;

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
            _ => {}
        }

        ui.separator();
        if ui.button("🗑 Clear Inspector Buffer").clicked() {
            app.clear_terminal_buffers();
        }
    });

    ui.separator();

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
