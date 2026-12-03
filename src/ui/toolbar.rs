use crate::app::SerialForgeApp;
use crate::pin_sequence::PinSequencePreset;
use crate::types::TxCmd;
use eframe::egui;
use serialport::{
    DataBits,
    FlowControl,
    Parity,
    StopBits,
};

/// Renders the top hardware setup and control toolbar.
///
/// Uses a direct `horizontal_wrapped` flow layout without rigid nested horizontal
/// blocks, enabling all controls and the theme switch button to reflow naturally across
/// rows when the application window is resized narrower.
pub fn render_toolbar(app: &mut SerialForgeApp, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        // GROUP 1: Connection & Port Selection
        if !app.is_connected {
            if ui.button("🔌 Connect").clicked() {
                let _ = app.cmd_tx.send(TxCmd::Connect {
                    port_name: app.selected_port.clone(),
                    baud_rate: app.baud_rate,
                    data_bits: app.data_bits,
                    stop_bits: app.stop_bits,
                    parity: app.parity,
                    flow_control: app.flow_control,
                });
            }
        } else if ui.button("❌ Disconnect").clicked() {
            let _ = app.cmd_tx.send(TxCmd::Disconnect);
        }

        ui.label("Port:");
        egui::ComboBox::from_id_salt("port_combo")
            .selected_text(&app.selected_port)
            .show_ui(ui, |ui| {
                for p in &app.available_ports {
                    ui.selectable_value(&mut app.selected_port, p.clone(), p);
                }
            });

        if ui
            .button("🔄")
            .on_hover_text("Refresh available ports")
            .clicked()
        {
            app.refresh_ports();
        }

        ui.separator();

        // GROUP 2: Baud Rate & Data Bits
        ui.label("Baud:");
        egui::ComboBox::from_id_salt("baud_combo")
            .width(0.0)
            .selected_text(format!("{}", app.baud_rate))
            .show_ui(ui, |ui| {
                for b in [
                    9600, 19200, 38400, 57600, 115_200, 230_400, 460_800, 921_600,
                ] {
                    if ui
                        .selectable_value(&mut app.baud_rate, b, b.to_string())
                        .clicked()
                    {
                        app.baud_input = b.to_string();
                    }
                }
            });

        // Custom arbitrary baud rate entry
        let baud_edit = ui.add(
            egui::TextEdit::singleline(&mut app.baud_input)
                .desired_width(65.0)
                .hint_text("custom"),
        );
        if baud_edit.lost_focus() {
            if let Ok(parsed) = app.baud_input.parse::<u32>() {
                if parsed > 0 {
                    app.baud_rate = parsed;
                }
            } else {
                app.baud_input = app.baud_rate.to_string();
            }
        }

        ui.label("Data:");
        egui::ComboBox::from_id_salt("data_combo")
            .width(0.0)
            .selected_text(format!("{}", app.data_bits))
            .show_ui(ui, |ui| {
                for b in [
                    DataBits::Five,
                    DataBits::Six,
                    DataBits::Seven,
                    DataBits::Eight,
                ] {
                    ui.selectable_value(&mut app.data_bits, b, b.to_string());
                }
            });

        ui.separator();

        // GROUP 3: Framing (Parity, Stop Bits, Flow Control)
        ui.label("Parity:");
        egui::ComboBox::from_id_salt("parity_combo")
            .width(0.0)
            .selected_text(format!("{}", app.parity))
            .show_ui(ui, |ui| {
                for b in [Parity::None, Parity::Odd, Parity::Even] {
                    ui.selectable_value(&mut app.parity, b, b.to_string());
                }
            });

        ui.label("Bits:");
        egui::ComboBox::from_id_salt("bits_combo")
            .width(0.0)
            .selected_text(format!("{}", app.stop_bits))
            .show_ui(ui, |ui| {
                for b in [StopBits::One, StopBits::Two] {
                    ui.selectable_value(&mut app.stop_bits, b, b.to_string());
                }
            });

        ui.label("Flow:");
        egui::ComboBox::from_id_salt("flow_control_combo")
            .width(0.0)
            .selected_text(format!("{}", app.flow_control))
            .show_ui(ui, |ui| {
                for b in [
                    FlowControl::None,
                    FlowControl::Software,
                    FlowControl::Hardware,
                ] {
                    ui.selectable_value(&mut app.flow_control, b, b.to_string());
                }
            });

        ui.separator();

        // GROUP 4: Hardware Control Signals & Auto-reconnect
        if ui.checkbox(&mut app.rts, "RTS").changed() && app.is_connected {
            let _ = app.cmd_tx.send(TxCmd::SetRts(app.rts));
        }
        if ui.checkbox(&mut app.dtr, "DTR").changed() && app.is_connected {
            let _ = app.cmd_tx.send(TxCmd::SetDtr(app.dtr));
        }

        ui.menu_button("⚡ Pin Seq", |ui| {
            ui.set_min_width(280.0);
            ui.label(egui::RichText::new("RTS / DTR Timing Sequences").strong());
            ui.separator();

            ui.horizontal(|ui| {
                ui.label("Profile:");
                egui::ComboBox::from_id_salt("pin_seq_preset_combo")
                    .selected_text(app.pin_seq_preset.label())
                    .show_ui(ui, |ui| {
                        for preset in PinSequencePreset::ALL {
                            ui.selectable_value(&mut app.pin_seq_preset, preset, preset.label());
                        }
                    });
            });

            ui.label(
                egui::RichText::new(app.pin_seq_preset.description())
                    .size(11.0)
                    .italics(),
            );

            ui.horizontal(|ui| {
                ui.label("Hold:");
                ui.add(
                    egui::DragValue::new(&mut app.pin_seq_hold_ms)
                        .range(1..=5000)
                        .suffix(" ms"),
                );
                ui.label("Delay:");
                ui.add(
                    egui::DragValue::new(&mut app.pin_seq_delay_ms)
                        .range(0..=5000)
                        .suffix(" ms"),
                );
            });

            ui.checkbox(&mut app.pin_seq_on_connect, "Run automatically on connect");

            ui.separator();
            if ui
                .add_enabled(
                    app.is_connected,
                    egui::Button::new("⚡ Run Selected Sequence"),
                )
                .clicked()
            {
                app.trigger_pin_sequence(
                    app.pin_seq_preset,
                    app.pin_seq_hold_ms,
                    app.pin_seq_delay_ms,
                );
                ui.close();
            }

            ui.separator();
            ui.label(egui::RichText::new("Quick Triggers:").size(11.0).strong());
            ui.horizontal(|ui| {
                for (label, preset) in [
                    ("ESP32 Boot", PinSequencePreset::Esp32Bootloader),
                    ("ESP32 Reset", PinSequencePreset::Esp32Reset),
                    ("Arduino Reset", PinSequencePreset::ArduinoDtrReset),
                ] {
                    if ui
                        .add_enabled(app.is_connected, egui::Button::new(label))
                        .clicked()
                    {
                        app.trigger_pin_sequence(preset, app.pin_seq_hold_ms, app.pin_seq_delay_ms);
                        ui.close();
                    }
                }
            });
        })
        .response
        .on_hover_text("Configure and trigger RTS/DTR reset & bootloader timing sequences");

        ui.checkbox(&mut app.auto_reconnect, "Auto-Reconnect")
            .on_hover_text("Automatically reconnect if connection drops or device restarts");

        ui.separator();

        // GROUP 5: Theme Toggle (flows with toolbar wrap to prevent clipping)
        let theme_btn = if app.dark_mode {
            "🌙 Dark"
        } else {
            "☀️ Light"
        };
        if ui.button(theme_btn).clicked() {
            app.dark_mode = !app.dark_mode;
        }
    });
}
