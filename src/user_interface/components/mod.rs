pub mod region_slot_panel;
pub mod settings_ui;

/// Animated progress indicator with a bounded frame rate, even when the
/// swapchain is configured without VSync.
pub(crate) fn progress_spinner(ui: &mut egui::Ui, size: f32) {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    response.widget_info(|| egui::WidgetInfo::new(egui::WidgetType::ProgressIndicator));
    if ui.is_rect_visible(rect) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(40));
        let time = ui.input(|input| input.time) as f32;
        let radius = (size * 0.5 - 2.0).max(0.0);
        let points = (0..16)
            .map(|index| {
                let angle = time * std::f32::consts::TAU + index as f32 * 4.0 / 15.0;
                rect.center() + radius * egui::vec2(angle.cos(), angle.sin())
            })
            .collect();
        ui.painter().add(egui::Shape::line(
            points,
            egui::Stroke::new(2.0_f32, ui.visuals().strong_text_color()),
        ));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn progress_spinner_schedules_delayed_repaints() {
        let ctx = egui::Context::default();
        let mut output = None;
        for frame in 0..3 {
            let input = egui::RawInput {
                time: Some(frame as f64 * 0.1),
                ..Default::default()
            };
            output = Some(ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| super::progress_spinner(ui, 12.0));
            }));
        }
        let delay = output.unwrap().viewport_output[&egui::ViewportId::ROOT].repaint_delay;
        // Egui subtracts its predicted frame time from requested repaint delays.
        assert!(
            delay >= std::time::Duration::from_millis(15),
            "spinner must not request an immediate repaint: {delay:?}"
        );
        assert!(delay <= std::time::Duration::from_millis(40));
    }
}
