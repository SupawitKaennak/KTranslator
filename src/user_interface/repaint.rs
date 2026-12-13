use std::sync::Arc;

use eframe::egui;

use crate::core::pipeline_execution_result::RepaintCallback;

/// Wake the root viewport from a background thread without creating child windows.
pub(crate) fn wake_root(ctx: &egui::Context) {
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

pub(crate) fn callback(ctx: egui::Context) -> RepaintCallback {
    Arc::new(move || wake_root(&ctx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn worker_wakes_root_even_after_a_child_viewport_was_rendered() {
        let ctx = egui::Context::default();
        let child = egui::ViewportId::from_hash_of("popup_test");
        let mut input = egui::RawInput {
            viewport_id: child,
            ..Default::default()
        };
        input.viewports.insert(child, Default::default());
        let _ = ctx.run(input, |_| {});

        let requested = Arc::new(Mutex::new(Vec::new()));
        let recorded = requested.clone();
        ctx.set_request_repaint_callback(move |info| {
            recorded.lock().unwrap().push(info.viewport_id)
        });
        let wake = callback(ctx);
        std::thread::spawn(move || wake()).join().unwrap();
        assert_eq!(*requested.lock().unwrap(), vec![egui::ViewportId::ROOT]);
    }

    #[test]
    fn background_wake_does_not_create_a_closed_settings_viewport() {
        fn render_child(wake_settings: bool) -> egui::FullOutput {
            let ctx = egui::Context::default();
            ctx.set_embed_viewports(false);
            let child = egui::ViewportId::from_hash_of("frame_live_0");
            let settings = egui::ViewportId::from_hash_of("settings_viewport");
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                ctx.show_viewport_deferred(
                    child,
                    egui::ViewportBuilder::default().with_visible(false),
                    |_, _| {},
                );
            });
            if wake_settings {
                ctx.request_repaint_of(settings);
            } else {
                wake_root(&ctx);
            }
            let mut input = egui::RawInput {
                viewport_id: child,
                ..Default::default()
            };
            input.viewports.insert(child, Default::default());
            ctx.run(input, |_| {})
        }
        let settings = egui::ViewportId::from_hash_of("settings_viewport");
        let ghost = render_child(true);
        assert!(
            ghost.viewport_output.contains_key(&settings),
            "repainting a closed viewport exposes the ghost window"
        );
        assert!(
            ghost.viewport_output[&settings].builder.visible.is_none(),
            "the ghost uses default visibility"
        );
        assert!(
            !render_child(false).viewport_output.contains_key(&settings),
            "waking only the root avoids creating the ghost"
        );
    }
}
