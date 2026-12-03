use crate::app::SerialForgeApp;
use crate::types::{
    LineEnding,
    PreconfigCommand,
};
use eframe::egui;

const MIN_INLINE_INPUT_WIDTH: f32 = 220.0;
const MIN_WRAPPED_INPUT_WIDTH: f32 = 120.0;
const DEFAULT_TRAILING_WIDTH: f32 = 360.0;

fn compute_send_input_width(
    avail_after_label: f32,
    trailing_width: f32,
    spacing: f32,
) -> (f32, bool) {
    let inline_width = avail_after_label - trailing_width - spacing;
    if inline_width >= MIN_INLINE_INPUT_WIDTH {
        (inline_width, true)
    } else {
        (avail_after_label.max(MIN_WRAPPED_INPUT_WIDTH), false)
    }
}

struct SendBarPalette {
    card_fill: egui::Color32,
    card_stroke: egui::Stroke,
    input_bg: egui::Color32,
    input_border: egui::Stroke,
    input_hover_border: egui::Stroke,
    send_btn_fill: egui::Color32,
}

fn send_bar_palette(is_dark: bool) -> SendBarPalette {
    if is_dark {
        SendBarPalette {
            card_fill: egui::Color32::from_rgb(30, 39, 54),
            card_stroke: egui::Stroke::new(1.0, egui::Color32::from_rgb(66, 94, 138)),
            input_bg: egui::Color32::from_rgb(18, 23, 32),
            input_border: egui::Stroke::new(1.5, egui::Color32::from_rgb(88, 135, 205)),
            input_hover_border: egui::Stroke::new(1.8, egui::Color32::from_rgb(125, 175, 245)),
            send_btn_fill: egui::Color32::from_rgb(46, 114, 214),
        }
    } else {
        SendBarPalette {
            card_fill: egui::Color32::from_rgb(236, 243, 253),
            card_stroke: egui::Stroke::new(1.0, egui::Color32::from_rgb(155, 185, 225)),
            input_bg: egui::Color32::WHITE,
            input_border: egui::Stroke::new(1.5, egui::Color32::from_rgb(80, 128, 200)),
            input_hover_border: egui::Stroke::new(1.8, egui::Color32::from_rgb(45, 95, 180)),
            send_btn_fill: egui::Color32::from_rgb(37, 99, 235),
        }
    }
}

fn render_send_controls(
    send_text: &mut String,
    cmd_history: &[String],
    line_ending: &mut LineEnding,
    send_as_hex: &mut bool,
    ui: &mut egui::Ui,
    palette: &SendBarPalette,
) -> (egui::Response, bool) {
    let mut send_clicked = false;
    let resp = ui
        .horizontal(|ui| {
            egui::ComboBox::from_id_salt("cmd_history_combo")
                .selected_text("📜 History")
                .show_ui(ui, |ui| {
                    if cmd_history.is_empty() {
                        ui.label("No history yet");
                    } else {
                        for h in cmd_history.iter().rev() {
                            if ui.selectable_label(false, h).clicked() {
                                send_text.clone_from(h);
                            }
                        }
                    }
                });

            ui.label("EOL:");
            egui::ComboBox::from_id_salt("line_ending_combo")
                .selected_text(match line_ending {
                    LineEnding::None => "None",
                    LineEnding::Null => "NULL (0x00)",
                    LineEnding::CR => "CR (\\r)",
                    LineEnding::LF => "LF (\\n)",
                    LineEnding::Crlf => "CRLF (\\r\\n)",
                    LineEnding::Etx => "ETX (0x03)",
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(line_ending, LineEnding::None, "None");
                    ui.selectable_value(line_ending, LineEnding::Null, "NULL (0x00)");
                    ui.selectable_value(line_ending, LineEnding::CR, "CR (\\r)");
                    ui.selectable_value(line_ending, LineEnding::LF, "LF (\\n)");
                    ui.selectable_value(line_ending, LineEnding::Crlf, "CRLF (\\r\\n)");
                    ui.selectable_value(line_ending, LineEnding::Etx, "ETX (0x03)");
                });

            ui.checkbox(send_as_hex, "HEX")
                .on_hover_text("Send as raw hexadecimal bytes (e.g., 01 03 00 00 00 0A C5 CD)");

            send_clicked = ui
                .add(
                    egui::Button::new(
                        egui::RichText::new("▶ Send")
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(palette.send_btn_fill)
                    .min_size(egui::vec2(72.0, 28.0)),
                )
                .clicked();
        })
        .response;
    (resp, send_clicked)
}

struct SendBarState<'a> {
    send_text: &'a mut String,
    cmd_history: &'a [String],
    cmd_history_idx: &'a mut Option<usize>,
    line_ending: &'a mut LineEnding,
    send_as_hex: &'a mut bool,
}

fn render_send_bar(
    state: SendBarState<'_>,
    ui: &mut egui::Ui,
    on_send: impl FnOnce(String),
) -> egui::Response {
    let palette = send_bar_palette(ui.visuals().dark_mode);
    let trailing_id = egui::Id::unique("send_bar_trailing_width");
    let prev_trailing_width = ui
        .ctx()
        .data(|d| d.get_temp::<f32>(trailing_id))
        .unwrap_or(DEFAULT_TRAILING_WIDTH);

    egui::Frame::new()
        .fill(palette.card_fill)
        .stroke(palette.card_stroke)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let spacing = ui.spacing().item_spacing.x;
            let mut trailing_rendered_inline = false;
            let mut measured_trailing_width = prev_trailing_width;
            let mut send_clicked = false;

            let text_entry = ui
                .horizontal(|ui| {
                    ui.label(egui::RichText::new("Send String:").strong().size(14.0));
                    let avail_after_label = ui.available_width();
                    let (input_width, fits_inline) =
                        compute_send_input_width(avail_after_label, prev_trailing_width, spacing);
                    trailing_rendered_inline = fits_inline;

                    let input_margin = egui::Margin::symmetric(8, 6);
                    let desired_text_width =
                        (input_width - f32::from(input_margin.left + input_margin.right)).max(80.0);

                    let text_entry = ui
                        .scope(|ui| {
                            let visuals = ui.visuals_mut();
                            visuals.extreme_bg_color = palette.input_bg;
                            visuals.widgets.inactive.bg_stroke = palette.input_border;
                            visuals.widgets.hovered.bg_stroke = palette.input_hover_border;

                            ui.add(
                                egui::TextEdit::singleline(state.send_text)
                                    .id(egui::Id::unique("send_string_input"))
                                    .desired_width(desired_text_width)
                                    .font(egui::FontId::monospace(14.0))
                                    .margin(input_margin)
                                    .hint_text(
                                        "Type command to send (Enter to send, ↑/↓ for history)...",
                                    ),
                            )
                        })
                        .inner;

                    if text_entry.has_focus() {
                        if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                            if !state.cmd_history.is_empty() {
                                let next_idx = match *state.cmd_history_idx {
                                    None => state.cmd_history.len().saturating_sub(1),
                                    Some(idx) => idx.saturating_sub(1),
                                };
                                *state.cmd_history_idx = Some(next_idx);
                                state.send_text.clone_from(&state.cmd_history[next_idx]);
                            }
                        } else if ui.input(|i| i.key_pressed(egui::Key::ArrowDown))
                            && let Some(idx) = *state.cmd_history_idx
                        {
                            if idx + 1 < state.cmd_history.len() {
                                let next_idx = idx + 1;
                                *state.cmd_history_idx = Some(next_idx);
                                state.send_text.clone_from(&state.cmd_history[next_idx]);
                            } else {
                                *state.cmd_history_idx = None;
                                state.send_text.clear();
                            }
                        }
                    }

                    if fits_inline {
                        let (resp, clicked) = render_send_controls(
                            state.send_text,
                            state.cmd_history,
                            state.line_ending,
                            state.send_as_hex,
                            ui,
                            &palette,
                        );
                        measured_trailing_width = resp.rect.width();
                        send_clicked = clicked;
                    }

                    text_entry
                })
                .inner;

            if !trailing_rendered_inline {
                let (resp, clicked) = render_send_controls(
                    state.send_text,
                    state.cmd_history,
                    state.line_ending,
                    state.send_as_hex,
                    ui,
                    &palette,
                );
                measured_trailing_width = resp.rect.width();
                send_clicked = clicked;
            }

            if (measured_trailing_width - prev_trailing_width).abs() > 0.5 {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(trailing_id, measured_trailing_width));
                ui.ctx().request_repaint();
            }

            let enter_pressed =
                text_entry.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if send_clicked || enter_pressed {
                let text = state.send_text.clone();
                on_send(text);
                state.send_text.clear();
                if enter_pressed {
                    text_entry.request_focus();
                }
            }

            text_entry
        })
        .inner
}

pub fn render_presets_tab(app: &mut SerialForgeApp, ui: &mut egui::Ui) {
    let mut pending_send: Option<String> = None;
    render_send_bar(
        SendBarState {
            send_text: &mut app.send_text,
            cmd_history: &app.cmd_history,
            cmd_history_idx: &mut app.cmd_history_idx,
            line_ending: &mut app.line_ending,
            send_as_hex: &mut app.send_as_hex,
        },
        ui,
        |text| pending_send = Some(text),
    );
    if let Some(text) = pending_send {
        app.send_string_command(text);
    }

    // Periodic / Repeat Transmit Bar
    ui.horizontal(|ui| {
        ui.checkbox(&mut app.repeat_send_enabled, "🔁 Repeat Every:");
        ui.add(
            egui::DragValue::new(&mut app.repeat_send_interval_ms)
                .range(20..=60_000)
                .suffix(" ms"),
        );
        if app.repeat_send_enabled && !app.is_connected {
            ui.label(
                egui::RichText::new("(Connect port to begin repeating)")
                    .color(egui::Color32::from_rgb(200, 140, 40)),
            );
        }
    });

    ui.separator();

    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("⭐ Preset Command Macros").strong());
        ui.label(
            egui::RichText::new(
                "(Trigger anytime via configured hotkeys e.g. F1-F12 or Ctrl+1..9)",
            )
            .italics()
            .size(11.0),
        );
    });

    let mut to_send = None;
    let mut to_remove = None;

    egui::Grid::new("preconfig_grid")
        .striped(true)
        .spacing([12.0, 6.0])
        .show(ui, |ui| {
            ui.label(egui::RichText::new("Preset Name").strong());
            ui.label(egui::RichText::new("Command String").strong());
            ui.label(egui::RichText::new("Shortcut").strong());
            ui.label(egui::RichText::new("Actions").strong());
            ui.end_row();

            let shortcut_options = [
                "None", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
                "Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+5", "Ctrl+6", "Ctrl+7", "Ctrl+8",
                "Ctrl+9",
            ];

            for (idx, item) in app.preconfig_commands.iter_mut().enumerate() {
                ui.label(&item.name);
                ui.monospace(&item.cmd);

                let current_label = item.shortcut.as_deref().unwrap_or("None");
                egui::ComboBox::from_id_salt(format!("macro_shortcut_combo_{idx}"))
                    .selected_text(current_label)
                    .width(80.0)
                    .show_ui(ui, |ui| {
                        for &opt in &shortcut_options {
                            let is_selected = if opt == "None" {
                                item.shortcut.is_none()
                            } else {
                                item.shortcut.as_deref() == Some(opt)
                            };
                            if ui.selectable_label(is_selected, opt).clicked() {
                                item.shortcut = if opt == "None" {
                                    None
                                } else {
                                    Some(opt.to_string())
                                };
                            }
                        }
                    });

                ui.horizontal(|ui| {
                    if ui.button("▶ Send").clicked() {
                        to_send = Some(item.cmd.clone());
                    }
                    if ui.button("📋 Load").clicked() {
                        app.send_text.clone_from(&item.cmd);
                    }
                    if ui.button("🗑").clicked() {
                        to_remove = Some(idx);
                    }
                });
                ui.end_row();
            }
        });

    if let Some(cmd) = to_send {
        app.send_string_command(cmd);
    }
    if let Some(idx) = to_remove {
        app.preconfig_commands.remove(idx);
    }

    ui.horizontal(|ui| {
        ui.label("New Preset:");
        ui.add(
            egui::TextEdit::singleline(&mut app.new_preconfig_name)
                .hint_text("Name")
                .desired_width(120.0),
        );
        ui.add(
            egui::TextEdit::singleline(&mut app.new_preconfig_cmd)
                .hint_text("Command String")
                .desired_width(220.0),
        );

        if ui.button("➕ Add Preset").clicked() && !app.new_preconfig_cmd.is_empty() {
            let name = if app.new_preconfig_name.is_empty() {
                app.new_preconfig_cmd.clone()
            } else {
                app.new_preconfig_name.clone()
            };
            app.preconfig_commands.push(PreconfigCommand {
                name,
                cmd: app.new_preconfig_cmd.clone(),
                shortcut: None,
            });
            app.new_preconfig_name.clear();
            app.new_preconfig_cmd.clear();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_send_input_width_inline_and_wrapped() {
        let (width, inline) = compute_send_input_width(850.0, 340.0, 8.0);
        assert!(inline);
        assert!((width - 502.0).abs() < f32::EPSILON);

        let (narrow_width, narrow_inline) = compute_send_input_width(450.0, 340.0, 8.0);
        assert!(!narrow_inline);
        assert!((narrow_width - 450.0).abs() < f32::EPSILON);

        let (tiny_width, tiny_inline) = compute_send_input_width(60.0, 340.0, 8.0);
        assert!(!tiny_inline);
        assert!((tiny_width - MIN_WRAPPED_INPUT_WIDTH).abs() < f32::EPSILON);
    }

    #[test]
    fn test_send_bar_resizes_with_window_and_stays_in_bounds() {
        let ctx = egui::Context::default();
        let mut send_text = String::new();
        let cmd_history = vec!["AT".to_string()];
        let mut cmd_history_idx = None;
        let mut line_ending = LineEnding::Crlf;
        let mut send_as_hex = false;

        let mut measure_at_width = |win_width: f32| -> (f32, f32) {
            let mut input_width = 0.0;
            let mut panel_used_width = 0.0;
            for _ in 0..3 {
                let raw_input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(win_width, 300.0),
                    )),
                    ..Default::default()
                };
                ctx.run_ui(raw_input, |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let resp = render_send_bar(
                            SendBarState {
                                send_text: &mut send_text,
                                cmd_history: &cmd_history,
                                cmd_history_idx: &mut cmd_history_idx,
                                line_ending: &mut line_ending,
                                send_as_hex: &mut send_as_hex,
                            },
                            ui,
                            |_| {},
                        );
                        input_width = resp.rect.width();
                        panel_used_width = ui.min_rect().right();
                    });
                })
                .drop_without_applying_deltas();
            }
            (input_width, panel_used_width)
        };

        let (w_500, used_500) = measure_at_width(500.0);
        let (w_980, used_980) = measure_at_width(980.0);
        let (w_1400, used_1400) = measure_at_width(1400.0);
        let (w_1920, used_1920) = measure_at_width(1920.0);

        assert!(used_500 <= 500.0 + 1.0, "500px overflow: {used_500}");
        assert!(used_980 <= 980.0 + 1.0, "980px overflow: {used_980}");
        assert!(used_1400 <= 1400.0 + 1.0, "1400px overflow: {used_1400}");
        assert!(used_1920 <= 1920.0 + 1.0, "1920px overflow: {used_1920}");

        assert!(w_500 >= 250.0, "wrapped input too narrow at 500px: {w_500}");
        assert!(w_980 >= 350.0, "default 980px input too short: {w_980}");
        assert!(
            w_1400 > w_980 + 380.0,
            "1400px input ({w_1400}) should grow with window from 980px ({w_980})"
        );
        assert!(
            w_1920 > w_1400 + 480.0,
            "1920px input ({w_1920}) should grow with window from 1400px ({w_1400})"
        );
    }
}
