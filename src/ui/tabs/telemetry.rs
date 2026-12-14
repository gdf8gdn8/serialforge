use crate::app::SerialForgeApp;
use crate::telemetry::{
    TelemetryEol,
    TelemetryParseMode,
};
use eframe::egui;

pub fn render_telemetry_tab(app: &mut SerialForgeApp, ui: &mut egui::Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("📈 Real-Time Telemetry").strong());
        ui.separator();

        ui.label("Parser:");
        egui::ComboBox::from_id_salt("telemetry_parse_mode")
            .selected_text(app.telemetry_parse_mode.label())
            .show_ui(ui, |ui| {
                for mode in [
                    TelemetryParseMode::Auto,
                    TelemetryParseMode::KeyValue,
                    TelemetryParseMode::Csv,
                ] {
                    ui.selectable_value(&mut app.telemetry_parse_mode, mode, mode.label());
                }
            });

        ui.label("EOL:");
        egui::ComboBox::from_id_salt("telemetry_eol_mode")
            .selected_text(app.telemetry.eol_mode.label())
            .show_ui(ui, |ui| {
                for eol in [
                    TelemetryEol::Auto,
                    TelemetryEol::Cr,
                    TelemetryEol::Crlf,
                    TelemetryEol::Lf,
                ] {
                    ui.selectable_value(&mut app.telemetry.eol_mode, eol, eol.label());
                }
            });

        ui.label("Downsample:");
        egui::ComboBox::from_id_salt("telemetry_downsample")
            .selected_text(format!("{}x", app.telemetry.downsample_stride))
            .show_ui(ui, |ui| {
                for stride in [1usize, 2, 5, 10, 20] {
                    ui.selectable_value(
                        &mut app.telemetry.downsample_stride,
                        stride,
                        format!("{stride}x"),
                    );
                }
            });

        ui.checkbox(&mut app.telemetry.auto_scale, "Auto-Scale Y");
        if !app.telemetry.auto_scale {
            ui.label("Min:");
            ui.add(egui::DragValue::new(&mut app.telemetry.manual_y_min).speed(0.5));
            ui.label("Max:");
            ui.add(egui::DragValue::new(&mut app.telemetry.manual_y_max).speed(0.5));
        }

        if ui.button("🗑 Clear Plot").clicked() {
            app.telemetry.clear();
        }
    });

    ui.separator();

    // Channel Legend & Controls
    if app.telemetry.channels.is_empty() {
        ui.label(
            egui::RichText::new(
                "Waiting for numeric telemetry (e.g. 'temp=24.5, vbat=3.31' or CSV '24.5, 3.31')...",
            )
            .italics(),
        );
    } else {
        ui.horizontal_wrapped(|ui| {
            for ch in app.telemetry.channels.values_mut() {
                ui.checkbox(&mut ch.visible, "");
                ui.color_edit_button_srgba(&mut ch.color);
                let latest = ch
                    .samples
                    .back()
                    .map(|v| format!("{v:.2}"))
                    .unwrap_or_else(|| "-".to_string());
                ui.label(egui::RichText::new(format!("{}: {latest}", ch.name)).strong());
                ui.separator();
            }
        });
    }

    // Plot Canvas
    let avail = ui.available_size();
    let plot_height = avail.y.max(140.0);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(avail.x.max(200.0), plot_height),
        egui::Sense::hover(),
    );

    let is_dark = ui.visuals().dark_mode;
    let bg_color = if is_dark {
        egui::Color32::from_rgb(18, 22, 29)
    } else {
        egui::Color32::from_rgb(248, 250, 252)
    };
    let grid_color = if is_dark {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 22)
    } else {
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, 22)
    };
    let axis_text_color = if is_dark {
        egui::Color32::from_rgb(160, 170, 185)
    } else {
        egui::Color32::from_rgb(75, 85, 99)
    };

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, bg_color);
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, grid_color),
        egui::StrokeKind::Inside,
    );

    let plot_rect = rect.shrink2(egui::vec2(48.0, 14.0));
    if plot_rect.width() <= 10.0 || plot_rect.height() <= 10.0 {
        return;
    }

    let (y_min, y_max) = app.telemetry.y_bounds();
    let y_span = (y_max - y_min).max(1e-9);

    // Horizontal gridlines + Y labels
    for i in 0..=4 {
        let t = i as f32 / 4.0;
        let y = plot_rect.bottom() - t * plot_rect.height();
        painter.line_segment(
            [
                egui::pos2(plot_rect.left(), y),
                egui::pos2(plot_rect.right(), y),
            ],
            egui::Stroke::new(1.0, grid_color),
        );
        let val = y_min + f64::from(t) * y_span;
        painter.text(
            egui::pos2(rect.left() + 4.0, y),
            egui::Align2::LEFT_CENTER,
            format!("{val:.1}"),
            egui::FontId::monospace(10.0),
            axis_text_color,
        );
    }

    let max_len = app
        .telemetry
        .channels
        .values()
        .filter(|c| c.visible)
        .map(|c| c.samples.len())
        .max()
        .unwrap_or(0);

    if max_len >= 2 {
        for ch in app.telemetry.channels.values() {
            if !ch.visible || ch.samples.len() < 2 {
                continue;
            }
            let n = ch.samples.len();
            let points: Vec<egui::Pos2> = ch
                .samples
                .iter()
                .enumerate()
                .map(|(i, &v)| {
                    let x = plot_rect.left() + (i as f32 / (n - 1) as f32) * plot_rect.width();
                    let norm_y = ((v - y_min) / y_span).clamp(0.0, 1.0) as f32;
                    let y = plot_rect.bottom() - norm_y * plot_rect.height();
                    egui::pos2(x, y)
                })
                .collect();
            painter.add(egui::Shape::line(points, egui::Stroke::new(1.8, ch.color)));
        }

        // Draw enabled threshold lines
        for rule in &app.telemetry.thresholds {
            if !rule.enabled {
                continue;
            }
            for bound in [rule.above, rule.below].into_iter().flatten() {
                if bound >= y_min && bound <= y_max {
                    let norm_y = ((bound - y_min) / y_span).clamp(0.0, 1.0) as f32;
                    let y = plot_rect.bottom() - norm_y * plot_rect.height();
                    painter.line_segment(
                        [
                            egui::pos2(plot_rect.left(), y),
                            egui::pos2(plot_rect.right(), y),
                        ],
                        egui::Stroke::new(1.2, egui::Color32::from_rgb(245, 158, 11)),
                    );
                }
            }
        }

        // Draw threshold crossing markers
        for evt in &app.telemetry.threshold_events {
            if let Some(ch) = app.telemetry.channels.get(&evt.channel) {
                if !ch.visible || ch.samples.len() < 2 {
                    continue;
                }
                let n = ch.samples.len();
                let idx = evt.sample_index.min(n - 1);
                let x = plot_rect.left() + (idx as f32 / (n - 1) as f32) * plot_rect.width();
                let norm_y = ((evt.value - y_min) / y_span).clamp(0.0, 1.0) as f32;
                let y = plot_rect.bottom() - norm_y * plot_rect.height();
                painter.circle_filled(
                    egui::pos2(x, y),
                    4.0,
                    egui::Color32::from_rgb(239, 68, 68),
                );
            }
        }

        // Hover crosshair & tooltip
        if let Some(hover_pos) = response.hover_pos()
            && plot_rect.contains(hover_pos)
        {
            painter.line_segment(
                [
                    egui::pos2(hover_pos.x, plot_rect.top()),
                    egui::pos2(hover_pos.x, plot_rect.bottom()),
                ],
                egui::Stroke::new(1.0, axis_text_color),
            );
            let frac = ((hover_pos.x - plot_rect.left()) / plot_rect.width()).clamp(0.0, 1.0);
            let mut tip_lines = Vec::new();
            for ch in app.telemetry.channels.values() {
                if !ch.visible || ch.samples.is_empty() {
                    continue;
                }
                let idx = ((frac * (ch.samples.len() - 1) as f32).round() as usize)
                    .min(ch.samples.len() - 1);
                if let Some(&val) = ch.samples.get(idx) {
                    tip_lines.push(format!("{}: {val:.3}", ch.name));
                }
            }
            if !tip_lines.is_empty() {
                response.on_hover_text(tip_lines.join("\n"));
            }
        }
    }
}
