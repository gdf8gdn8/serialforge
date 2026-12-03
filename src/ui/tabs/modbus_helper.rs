use crate::app::SerialForgeApp;
use crate::modbus::{
    ModbusFunction,
    append_crc16,
    build_modbus_frame,
    decode_modbus_response,
    modbus_crc16,
    verify_crc16,
};
use eframe::egui;

pub fn render_modbus_tab(app: &mut SerialForgeApp, ui: &mut egui::Ui) {
    ui.label(
        egui::RichText::new("⚙ Modbus RTU Master Helper & Frame Inspector")
            .strong()
            .size(15.0),
    );

    ui.horizontal(|ui| {
        ui.selectable_value(
            &mut app.modbus_subtab,
            crate::app::ModbusSubTab::FrameBuilder,
            "🔨 Frame Builder (Master)",
        );
        ui.selectable_value(
            &mut app.modbus_subtab,
            crate::app::ModbusSubTab::CalculatorDecoder,
            "🧮 CRC Calculator & Decoder",
        );
    });

    ui.separator();

    match app.modbus_subtab {
        crate::app::ModbusSubTab::FrameBuilder => render_frame_builder(app, ui),
        crate::app::ModbusSubTab::CalculatorDecoder => render_calc_decoder(app, ui),
    }
}

fn render_frame_builder(app: &mut SerialForgeApp, ui: &mut egui::Ui) {
    egui::Grid::new("modbus_builder_grid")
        .spacing([12.0, 8.0])
        .show(ui, |ui| {
            ui.label("Slave Address (ID):");
            ui.add(egui::DragValue::new(&mut app.modbus_slave_id).range(1..=247));
            ui.label("(1 - 247)");
            ui.end_row();

            ui.label("Function Code:");
            egui::ComboBox::from_id_salt("modbus_func_select")
                .selected_text(app.modbus_function.description())
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut app.modbus_function,
                        ModbusFunction::ReadCoils,
                        ModbusFunction::ReadCoils.description(),
                    );
                    ui.selectable_value(
                        &mut app.modbus_function,
                        ModbusFunction::ReadDiscreteInputs,
                        ModbusFunction::ReadDiscreteInputs.description(),
                    );
                    ui.selectable_value(
                        &mut app.modbus_function,
                        ModbusFunction::ReadHoldingRegisters,
                        ModbusFunction::ReadHoldingRegisters.description(),
                    );
                    ui.selectable_value(
                        &mut app.modbus_function,
                        ModbusFunction::ReadInputRegisters,
                        ModbusFunction::ReadInputRegisters.description(),
                    );
                    ui.selectable_value(
                        &mut app.modbus_function,
                        ModbusFunction::WriteSingleCoil,
                        ModbusFunction::WriteSingleCoil.description(),
                    );
                    ui.selectable_value(
                        &mut app.modbus_function,
                        ModbusFunction::WriteSingleRegister,
                        ModbusFunction::WriteSingleRegister.description(),
                    );
                    ui.selectable_value(
                        &mut app.modbus_function,
                        ModbusFunction::WriteMultipleCoils,
                        ModbusFunction::WriteMultipleCoils.description(),
                    );
                    ui.selectable_value(
                        &mut app.modbus_function,
                        ModbusFunction::WriteMultipleRegisters,
                        ModbusFunction::WriteMultipleRegisters.description(),
                    );
                });
            ui.label("Standard Modbus RTU PDU");
            ui.end_row();

            ui.label("Starting Address:");
            ui.add(egui::DragValue::new(&mut app.modbus_address).range(0..=65535));
            ui.label(format!("0x{:04X} (Hex)", app.modbus_address));
            ui.end_row();

            match app.modbus_function {
                ModbusFunction::WriteSingleCoil => {
                    ui.label("Coil State:");
                    let mut is_on = app.modbus_value_or_count == 0xFF00;
                    let label = if is_on { "ON (0xFF00)" } else { "OFF (0x0000)" };
                    if ui.checkbox(&mut is_on, label).changed() {
                        app.modbus_value_or_count = if is_on { 0xFF00 } else { 0x0000 };
                    }
                    ui.label("0xFF00 = ON, 0x0000 = OFF");
                    ui.end_row();
                }
                ModbusFunction::WriteSingleRegister => {
                    ui.label("Register Value:");
                    ui.add(egui::DragValue::new(&mut app.modbus_value_or_count).range(0..=65535));
                    ui.label(format!("0x{:04X} (Hex)", app.modbus_value_or_count));
                    ui.end_row();
                }
                _ => {
                    ui.label("Quantity / Count:");
                    ui.add(egui::DragValue::new(&mut app.modbus_value_or_count).range(1..=2000));
                    ui.label("Number of points to read");
                    ui.end_row();
                }
            }
        });

    ui.separator();

    let frame = build_modbus_frame(
        app.modbus_slave_id,
        app.modbus_function,
        app.modbus_address,
        app.modbus_value_or_count,
    );
    let hex_repr: Vec<String> = frame.iter().map(|b| format!("{b:02X}")).collect();
    let hex_str = hex_repr.join(" ");

    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Generated Frame:").strong());
        ui.monospace(
            egui::RichText::new(&hex_str)
                .color(egui::Color32::from_rgb(80, 180, 220))
                .strong(),
        );
        ui.label(format!("({} bytes, CRC-16 included)", frame.len()));
    });

    ui.horizontal(|ui| {
        let can_send = app.is_connected;
        if ui
            .add_enabled(can_send, egui::Button::new("🚀 Send Frame Directly"))
            .clicked()
        {
            app.tx_bytes += frame.len();
            let _ = app
                .cmd_tx
                .send(crate::types::TxCmd::SendData(frame.clone()));
            app.log_system(&format!("Sent Modbus RTU Frame: {hex_str}"));
        }

        if ui.button("📋 Copy to Send Bar").clicked() {
            app.send_text = hex_str.clone();
            app.send_as_hex = true;
            app.active_tab = crate::types::ToolTab::TransmitPresets;
        }

        if ui.button("⭐ Save as Preset").clicked() {
            let func_short = match app.modbus_function {
                ModbusFunction::ReadHoldingRegisters => "ReadReg",
                ModbusFunction::ReadCoils => "ReadCoil",
                ModbusFunction::ReadDiscreteInputs => "ReadInput",
                ModbusFunction::ReadInputRegisters => "ReadInputReg",
                ModbusFunction::WriteSingleCoil => "WriteCoil",
                ModbusFunction::WriteSingleRegister => "WriteReg",
                ModbusFunction::WriteMultipleCoils => "WriteCoils",
                ModbusFunction::WriteMultipleRegisters => "WriteRegs",
            };
            let name = format!(
                "Modbus S{}_{}_A{}",
                app.modbus_slave_id, func_short, app.modbus_address
            );
            app.preconfig_commands.push(crate::types::PreconfigCommand {
                name,
                cmd: hex_str.clone(),
                shortcut: None,
            });
            app.log_system(&format!("Added Modbus frame preset: {hex_str}"));
        }
    });

    if !app.is_connected {
        ui.label(
            egui::RichText::new("Connect serial port to send frame directly.")
                .color(egui::Color32::from_rgb(200, 140, 40)),
        );
    }
}

fn render_calc_decoder(app: &mut SerialForgeApp, ui: &mut egui::Ui) {
    ui.label(egui::RichText::new("Modbus RTU Hex Input:").strong());
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut app.modbus_hex_input)
                .desired_width(380.0)
                .hint_text("e.g. 01 03 00 00 00 0A (CRC will be computed) or full response"),
        );
        if ui.button("➕ Append CRC-16").clicked() {
            let cleaned: String = app
                .modbus_hex_input
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if let Ok(bytes) = hex::decode(&cleaned) {
                let full = append_crc16(&bytes);
                app.modbus_hex_input = full
                    .iter()
                    .map(|b| format!("{b:02X}"))
                    .collect::<Vec<_>>()
                    .join(" ");
            }
        }
        if ui.button("🗑 Clear").clicked() {
            app.modbus_hex_input.clear();
        }
    });

    let cleaned: String = app
        .modbus_hex_input
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if let Ok(bytes) = hex::decode(&cleaned) {
        if !bytes.is_empty() {
            let crc = modbus_crc16(&bytes);
            let crc_lo = (crc & 0xFF) as u8;
            let crc_hi = ((crc >> 8) & 0xFF) as u8;

            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.label("Payload Length:");
                    ui.monospace(format!("{} bytes", bytes.len()));
                    ui.separator();
                    ui.label("Computed CRC-16:");
                    ui.monospace(format!("0x{crc:04X} (Low: 0x{crc_lo:02X}, High: 0x{crc_hi:02X})"));
                });

                if bytes.len() >= 3 {
                    let has_valid_crc = verify_crc16(&bytes);
                    ui.horizontal(|ui| {
                        ui.label("CRC Status in Frame:");
                        if has_valid_crc {
                            ui.colored_label(egui::Color32::from_rgb(60, 200, 100), "✔ Valid Modbus CRC");
                        } else {
                            ui.colored_label(egui::Color32::from_rgb(220, 120, 60), "❌ Frame CRC does not match trailing 2 bytes (or payload has no CRC yet)");
                        }
                    });

                    ui.separator();
                    ui.label(egui::RichText::new("Response / Frame Interpretation:").strong());
                    let interpretation = decode_modbus_response(&bytes);
                    ui.monospace(&interpretation);
                }
            });
        }
    } else if !cleaned.is_empty() {
        ui.colored_label(
            egui::Color32::from_rgb(220, 80, 80),
            "Invalid hexadecimal sequence.",
        );
    }
}
