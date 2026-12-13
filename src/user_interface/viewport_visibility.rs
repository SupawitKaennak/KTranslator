use eframe::egui;

/// Eframe processes the visibility command after presenting this viewport's
/// current frame. Call once the first frame's contents have been constructed.
pub fn show_after_first_frame(ctx: &egui::Context, key: egui::Id) {
    let first = ctx.data_mut(|data| {
        if data.get_temp::<bool>(key).unwrap_or(false) {
            false
        } else {
            data.insert_temp(key, true);
            true
        }
    });
    if first {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    }
}

pub fn reset(ctx: &egui::Context, key: egui::Id) {
    ctx.data_mut(|data| data.remove::<bool>(key));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn displays_once_per_open_and_can_be_reopened() {
        let ctx = egui::Context::default();
        let key = egui::Id::new("visibility_test");
        let frame = || {
            ctx.run(egui::RawInput::default(), |ctx| {
                show_after_first_frame(ctx, key)
            })
            .viewport_output[&egui::ViewportId::ROOT]
                .commands
                .clone()
        };
        for _ in 0..2 {
            reset(&ctx, key);
            assert!(frame().contains(&egui::ViewportCommand::Visible(true)));
            assert!(!frame().contains(&egui::ViewportCommand::Visible(true)));
        }
    }
}
