//! Luna-style live frame: drag / resize on screen in real time (no fullscreen editor).
//!
//! The frame receives mouse input for dragging and resizing. The translation
//! overlay stays a separate passthrough layer.

use std::sync::Arc;

use eframe::egui;
use parking_lot::Mutex;

use crate::core::region_slot_state::AppModel;
use crate::core::region_slot_state::SlotRuntimeState;
use crate::core::types::{
    MIN_REGION_HEIGHT_PX, MIN_REGION_WIDTH_PX, Rect, physical_px_to_logical_points,
};
use crate::infrastructure::platform::PlatformServices;
use crate::infrastructure::settings::Settings;

const BORDER: f32 = 4.0;
pub(super) const BORDER_COLOR: egui::Color32 = egui::Color32::from_rgb(255, 140, 0);
const HANDLE: f32 = 14.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Zone {
    Move,
    Nw,
    Ne,
    Sw,
    Se,
}

#[derive(Clone, Copy)]
struct ResizeDrag {
    zone: Zone,
    origin: Rect,
    start_cursor: egui::Pos2,
}

fn resized_rect(drag: ResizeDrag, cursor: egui::Pos2) -> Rect {
    let dx = cursor.x - drag.start_cursor.x;
    let dy = cursor.y - drag.start_cursor.y;
    let original = drag.origin;
    if drag.zone == Zone::Move {
        return Rect {
            x: original.x + dx,
            y: original.y + dy,
            ..original
        }
        .snap_to_pixels();
    }
    let left = matches!(drag.zone, Zone::Nw | Zone::Sw);
    let top = matches!(drag.zone, Zone::Nw | Zone::Ne);
    let width = (original.w + if left { -dx } else { dx }).max(MIN_REGION_WIDTH_PX);
    let height = (original.h + if top { -dy } else { dy }).max(MIN_REGION_HEIGHT_PX);
    Rect {
        x: if left {
            original.x + original.w - width
        } else {
            original.x
        },
        y: if top {
            original.y + original.h - height
        } else {
            original.y
        },
        w: width,
        h: height,
    }
    .snap_to_pixels()
}

fn cursor_screen_pixels(ctx: &egui::Context, ppp: f32) -> Option<egui::Pos2> {
    #[cfg(windows)]
    {
        let mut point = windows::Win32::Foundation::POINT::default();
        if unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) }.is_ok() {
            return Some(egui::pos2(point.x as f32, point.y as f32));
        }
    }
    ctx.input(|input| {
        let pos = input.pointer.interact_pos()?;
        let origin = input.viewport().outer_rect?.min;
        Some(egui::pos2(
            (origin.x + pos.x) * ppp,
            (origin.y + pos.y) * ppp,
        ))
    })
}

fn snap_logical(px: f32, ppp: f32) -> f32 {
    physical_px_to_logical_points(px, ppp)
}

fn hit_zone(full: egui::Rect, p: egui::Pos2) -> Option<Zone> {
    if !full.contains(p) {
        return None;
    }
    let corners = [
        (full.left_top(), Zone::Nw),
        (full.right_top(), Zone::Ne),
        (full.left_bottom(), Zone::Sw),
        (full.right_bottom(), Zone::Se),
    ];
    let handle_radius = HANDLE.min(full.width().min(full.height()) * 0.25);
    for (c, z) in corners {
        if p.distance(c) <= handle_radius {
            return Some(z);
        }
    }

    // Body area (draggable anywhere inside)
    Some(Zone::Move)
}

fn cursor_for(zone: Zone) -> egui::CursorIcon {
    match zone {
        Zone::Move => egui::CursorIcon::Grab,
        Zone::Nw | Zone::Se => egui::CursorIcon::ResizeNwSe,
        Zone::Ne | Zone::Sw => egui::CursorIcon::ResizeNeSw,
    }
}

pub fn render_live_frame_viewport(
    ctx: &egui::Context,
    slot_idx: usize,
    model_arc: &Arc<Mutex<AppModel>>,
    runtime: &SlotRuntimeState,
    settings: &Settings,
    platform: &Arc<dyn PlatformServices>,
    native_glass: bool,
    native_border: bool,
) {
    let ppp = ctx.native_pixels_per_point().unwrap_or(1.0);

    let viewport_id = egui::ViewportId::from_hash_of(format!("frame_live_{slot_idx}"));
    let (rect, should_show) = {
        let m = model_arc.lock();
        if slot_idx >= m.slots.len() {
            return;
        }
        let slot = &m.slots[slot_idx];
        (slot.rect, slot.show_frame)
    };

    let hwnd = runtime
        .frame_live_hwnd
        .load(std::sync::atomic::Ordering::Relaxed);
    if !should_show || rect.is_none() {
        if hwnd != 0 {
            ctx.send_viewport_cmd_to(viewport_id, egui::ViewportCommand::Close);
            runtime
                .frame_live_hwnd
                .store(0, std::sync::atomic::Ordering::Relaxed);

            // Clear cached states so that when re-opened, it forces the correct initial position
            ctx.data_mut(|d| {
                d.remove::<bool>(egui::Id::new(("live_first_frame", slot_idx)));
                d.remove::<Rect>(egui::Id::new(("last_rect", slot_idx)));
                d.remove::<Rect>(egui::Id::new(("last_physical_rect", slot_idx)));
                d.remove::<f64>(egui::Id::new(("ignore_until", slot_idx)));
                d.remove::<f64>(egui::Id::new(("debounce_rect", slot_idx)));
                d.remove::<ResizeDrag>(egui::Id::new(("live_resize_drag", slot_idx)));
                d.remove::<(isize, i32, i32, i32)>(egui::Id::new(("live_border_region", slot_idx)));
            });
            *runtime.visual_rect.lock() = None;
        }
        return;
    }
    let r = rect.unwrap().snap_to_pixels();

    let title = format!("Frame Live {}", slot_idx + 1);
    let model_inner = model_arc.clone();
    let hwnd_cache = runtime.frame_live_hwnd.clone();
    let visual_rect = runtime.visual_rect.clone();
    let hide_capture = settings.hide_from_capture;
    let platform_svc = platform.clone();

    ctx.show_viewport_deferred(
        viewport_id,
        egui::ViewportBuilder::default()
            .with_title(&title)
            .with_decorations(false)
            .with_transparent(true)
            .with_visible(false)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(true)
            .with_min_inner_size([
                snap_logical(MIN_REGION_WIDTH_PX, ppp),
                snap_logical(MIN_REGION_HEIGHT_PX, ppp),
            ])
            .with_inner_size(egui::vec2(snap_logical(r.w, ppp), snap_logical(r.h, ppp)))
            .with_position(egui::pos2(snap_logical(r.x, ppp), snap_logical(r.y, ppp)))
            .with_mouse_passthrough(false),
        move |ctx, class| {
            #[cfg(target_os = "windows")]
            crate::user_interface::alpha_overlay_presenter::handle_events(ctx);
            crate::user_interface::font_loader_setup::setup_fonts(ctx);
            if matches!(class, egui::ViewportClass::Embedded) {
                return;
            }

            #[cfg(target_os = "windows")]
            if native_glass {
                let Some(raw) = platform_svc.find_window_by_title(&title) else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(50));
                    return;
                };
                let region_id = egui::Id::new(("live_border_region", slot_idx));
                let previous = ctx.data(|d| d.get_temp::<(isize, i32, i32, i32)>(region_id));
                let border_pixels = (BORDER * ctx.pixels_per_point()).ceil() as i32;
                match crate::infrastructure::win32::apply_live_frame_border_region(
                    raw,
                    border_pixels,
                    previous,
                ) {
                    Ok(key) => ctx.data_mut(|d| d.insert_temp(region_id, key)),
                    Err(error) => {
                        tracing::warn!(?error, "Could not apply native live-frame border region");
                        ctx.request_repaint_after(std::time::Duration::from_millis(200));
                        return;
                    }
                }
            }
            #[cfg(not(target_os = "windows"))]
            let _ = (native_glass, native_border);

            let first_frame = ctx
                .data(|d| d.get_temp::<bool>(egui::Id::new(("live_first_frame", slot_idx))))
                .is_none();
            if first_frame {
                ctx.data_mut(|d| {
                    d.insert_temp(egui::Id::new(("live_first_frame", slot_idx)), false)
                });
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            }

            let full = ctx.screen_rect();
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Foreground,
                egui::Id::new(("live_frame", slot_idx)),
            ));

            let mut is_hovered = false;
            #[allow(unused_mut)] // Only Windows creates a separate native border.
            let mut native_border_ready = false;
            if let Some(raw) = platform_svc.find_window_by_title(&title) {
                #[cfg(windows)]
                unsafe {
                    use windows::Win32::Foundation::{HWND, POINT, RECT};
                    use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};
                    let hwnd = HWND(raw as *mut _);
                    let mut rect = RECT::default();
                    let mut pt = POINT::default();
                    if GetWindowRect(hwnd, &mut rect).is_ok() && GetCursorPos(&mut pt).is_ok() {
                        is_hovered = pt.x >= rect.left
                            && pt.x <= rect.right
                            && pt.y >= rect.top
                            && pt.y <= rect.bottom;
                    }
                }
                #[cfg(target_os = "windows")]
                if native_glass {
                    let border = (BORDER * ctx.pixels_per_point()).ceil() as i32;
                    match crate::user_interface::native_frame_glass::sync(
                        ctx,
                        viewport_id,
                        raw,
                        border,
                        hide_capture,
                        is_hovered,
                        native_border,
                    ) {
                        Ok(()) => native_border_ready = native_border,
                        Err(error) => {
                            tracing::warn!(?error, "Could not update native frame glass");
                            ctx.request_repaint_after(std::time::Duration::from_millis(200));
                        }
                    }
                }
            }

            if is_hovered {
                // Keep the glass translucent without fading the orange border.
                // DX12/OpenGL use a separate native glass over the frame body.
                let glass_color = if native_glass {
                    egui::Color32::from_rgb(25, 25, 25)
                } else {
                    egui::Color32::from_rgba_unmultiplied(25, 25, 25, 120)
                };
                painter.rect_filled(full, 0.0, glass_color);
            } else {
                // On opaque swapchains the transparent clear resolves to the
                // black color key; native alpha remains available on Vulkan.
                painter.rect_filled(full, 0.0, egui::Color32::TRANSPARENT);
            }

            // Poll less often while the cursor is outside; keep resize feedback
            // responsive even if the pointer leaves the frame during a drag.
            let resize_id = egui::Id::new(("live_resize_drag", slot_idx));
            let resizing = ctx.data(|d| d.get_temp::<ResizeDrag>(resize_id).is_some());
            let poll_ms = if is_hovered || resizing { 30 } else { 120 };
            ctx.request_repaint_after(std::time::Duration::from_millis(poll_ms));

            let border_width = BORDER.min(full.width().min(full.height()) * 0.2);
            painter.rect_stroke(
                full,
                0.0,
                // OpenGL's opaque native border supplies the visible color.
                // Keep the host edge non-black for color-keyed hit testing.
                egui::Stroke::new(
                    border_width,
                    if native_border_ready {
                        egui::Color32::from_rgb(8, 8, 8)
                    } else {
                        BORDER_COLOR
                    },
                ),
                egui::StrokeKind::Inside,
            );

            // Calculate corner resizing ourselves: native window dragging can enforce
            // a larger tracking minimum than the capture region's 32x24 pixels.
            let pointer = ctx.input(|i| i.pointer.latest_pos());
            let pressed_at = ctx.input(|i| {
                i.events.iter().find_map(|event| match event {
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        ..
                    } => Some(*pos),
                    _ => None,
                })
            });
            if let Some(p) = pressed_at {
                if let Some(z) = hit_zone(full, p) {
                    match z {
                        Zone::Move if !native_glass => {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag)
                        }
                        _ => {
                            if let Some(outer) = ctx.input(|i| i.viewport().outer_rect) {
                                let cursor = egui::pos2(
                                    (outer.min.x + p.x) * ppp,
                                    (outer.min.y + p.y) * ppp,
                                );
                                let origin = Rect {
                                    x: outer.min.x * ppp,
                                    y: outer.min.y * ppp,
                                    w: outer.width() * ppp,
                                    h: outer.height() * ppp,
                                }
                                .snap_to_pixels();
                                ctx.data_mut(|d| {
                                    d.insert_temp(
                                        resize_id,
                                        ResizeDrag {
                                            zone: z,
                                            origin,
                                            start_cursor: cursor,
                                        },
                                    )
                                });
                            }
                        }
                    }
                }
            }

            if let Some(p) = pointer {
                if let Some(z) = hit_zone(full, p) {
                    ctx.set_cursor_icon(cursor_for(z));
                }
            }

            // Sync: integer physical pixels <-> window; logical coords rounded for HiDPI stability.
            let now = ctx.input(|i| i.time);
            let ignore_id = egui::Id::new(("ignore_until", slot_idx));
            let mut ignore_until: f64 = ctx.data(|d| d.get_temp(ignore_id).unwrap_or(0.0));

            let resize_drag = ctx.data(|d| d.get_temp::<ResizeDrag>(resize_id));
            let mut resizing = false;
            if let Some(drag) = resize_drag {
                if let Some(cursor) = cursor_screen_pixels(ctx, ppp) {
                    resizing = true;
                    let target = resized_rect(drag, cursor);
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                        snap_logical(target.x, ppp),
                        snap_logical(target.y, ppp),
                    )));
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                        snap_logical(target.w, ppp),
                        snap_logical(target.h, ppp),
                    )));
                    *visual_rect.lock() = Some(target);
                    if let Some(slot) = model_inner.lock().slots.get(slot_idx) {
                        if slot.overlay_mode {
                            ctx.request_repaint_of(egui::ViewportId::from_hash_of(format!(
                                "frame_overlay_{slot_idx}"
                            )));
                        }
                    }
                    if ctx.input(|i| i.pointer.primary_down()) {
                        ctx.request_repaint();
                    } else {
                        if let Some(slot) = model_inner.lock().slots.get_mut(slot_idx) {
                            slot.rect = Some(target);
                        }
                        ctx.data_mut(|d| d.remove::<ResizeDrag>(resize_id));
                        ignore_until = now + 0.25;
                        ctx.data_mut(|d| d.insert_temp(ignore_id, ignore_until));
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                        ctx.request_repaint();
                    }
                } else if !ctx.input(|i| i.pointer.primary_down()) {
                    ctx.data_mut(|d| d.remove::<ResizeDrag>(resize_id));
                }
            }

            let last_rect_id = egui::Id::new(("last_rect", slot_idx));

            let (mut current_r, overlay_mode) = {
                let m = model_inner.lock();
                let s = m.slots.get(slot_idx);
                let rect = s
                    .and_then(|slot| slot.rect)
                    .map(|rect| rect.snap_to_pixels())
                    .unwrap_or(r);
                let overlay_mode = s.map(|slot| slot.overlay_mode).unwrap_or(false);
                (rect, overlay_mode)
            };

            let last_rect: Rect = ctx.data(|d| d.get_temp(last_rect_id)).unwrap_or(current_r);

            let model_changed = (current_r.x - last_rect.x).abs() > 0.1
                || (current_r.y - last_rect.y).abs() > 0.1
                || (current_r.w - last_rect.w).abs() > 0.1
                || (current_r.h - last_rect.h).abs() > 0.1;

            if model_changed {
                let target_pos = egui::pos2(
                    snap_logical(current_r.x, ppp),
                    snap_logical(current_r.y, ppp),
                );
                let target_size = egui::vec2(
                    snap_logical(current_r.w, ppp),
                    snap_logical(current_r.h, ppp),
                );

                let needs_set = ctx.input(|i| i.viewport().outer_rect).is_none_or(|or| {
                    (or.min.x - target_pos.x).abs() > 0.6
                        || (or.min.y - target_pos.y).abs() > 0.6
                        || (or.width() - target_size.x).abs() > 0.6
                        || (or.height() - target_size.y).abs() > 0.6
                });

                if needs_set {
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(target_pos));
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(target_size));
                    ignore_until = now + 0.25;
                    ctx.data_mut(|d| d.insert_temp(ignore_id, ignore_until));
                }
            }

            let last_physical_rect_id = egui::Id::new(("last_physical_rect", slot_idx));
            let debounce_id = egui::Id::new(("debounce_rect", slot_idx));

            if !resizing {
                if let Some(outer_rect) = ctx.input(|i| i.viewport().outer_rect) {
                    let physical_rect = Rect {
                        x: (outer_rect.min.x * ppp).round(),
                        y: (outer_rect.min.y * ppp).round(),
                        w: (outer_rect.width() * ppp).round(),
                        h: (outer_rect.height() * ppp).round(),
                    }
                    .snap_to_pixels();

                    let last_physical = ctx
                        .data(|d| d.get_temp::<Rect>(last_physical_rect_id))
                        .unwrap_or(physical_rect);
                    ctx.data_mut(|d| d.insert_temp(last_physical_rect_id, physical_rect));

                    // Continuously update the visual rect so the transparent overlay moves instantly with the window
                    *visual_rect.lock() = Some(physical_rect);

                    let is_moving = (last_physical.x - physical_rect.x).abs() > 0.1
                        || (last_physical.y - physical_rect.y).abs() > 0.1
                        || (last_physical.w - physical_rect.w).abs() > 0.1
                        || (last_physical.h - physical_rect.h).abs() > 0.1;

                    if is_moving {
                        // User is dragging or resizing the window, extend debounce timer
                        ctx.data_mut(|d| d.insert_temp(debounce_id, now + 0.3));
                        // Wake up the overlay viewport so it tracks the movement instantly
                        if overlay_mode {
                            ctx.request_repaint_of(egui::ViewportId::from_hash_of(format!(
                                "frame_overlay_{slot_idx}"
                            )));
                        }
                    } else if now > ignore_until {
                        // Window is stable and we are past the initial spawn ignore timer.
                        let debounce_until =
                            ctx.data(|d| d.get_temp::<f64>(debounce_id)).unwrap_or(0.0);
                        if now > debounce_until {
                            // Stable for > 300ms. Sync to model if it differs.
                            if (current_r.x - physical_rect.x).abs() > 0.1
                                || (current_r.y - physical_rect.y).abs() > 0.1
                                || (current_r.w - physical_rect.w).abs() > 0.1
                                || (current_r.h - physical_rect.h).abs() > 0.1
                            {
                                let mut m = model_inner.lock();
                                m.slots[slot_idx].rect = Some(physical_rect);
                                current_r = physical_rect;
                            }
                        }
                    }
                }
            }

            ctx.data_mut(|d| d.insert_temp(last_rect_id, current_r));

            if let Some(raw) = platform_svc.find_window_by_title(&title) {
                let cached = hwnd_cache.load(std::sync::atomic::Ordering::Relaxed);
                let current_hide = hide_capture;
                let last_hide_id = egui::Id::new(("last_hide", slot_idx));
                let last_hide = ctx.data(|d| d.get_temp::<bool>(last_hide_id));

                if raw != cached || last_hide != Some(current_hide) {
                    hwnd_cache.store(raw, std::sync::atomic::Ordering::Relaxed);
                    if crate::infrastructure::win32::apply_overlay_attributes(raw, current_hide) {
                        ctx.data_mut(|d| {
                            d.insert_temp(last_hide_id, current_hide);
                        });
                    } else {
                        ctx.request_repaint_after(std::time::Duration::from_millis(500));
                    }
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_frame_keeps_separate_move_and_resize_targets() {
        let frame = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(32.0, 24.0));
        assert!(matches!(hit_zone(frame, frame.center()), Some(Zone::Move)));
        assert!(matches!(hit_zone(frame, frame.left_top()), Some(Zone::Nw)));
        assert!(matches!(
            hit_zone(frame, frame.right_bottom()),
            Some(Zone::Se)
        ));
    }

    #[test]
    fn dragging_each_corner_reaches_the_same_minimum_as_manual_size() {
        let origin = Rect {
            x: 100.0,
            y: 200.0,
            w: 200.0,
            h: 150.0,
        };
        for (zone, delta, expected_x, expected_y) in [
            (Zone::Nw, egui::vec2(500.0, 500.0), 268.0, 326.0),
            (Zone::Ne, egui::vec2(-500.0, 500.0), 100.0, 326.0),
            (Zone::Sw, egui::vec2(500.0, -500.0), 268.0, 200.0),
            (Zone::Se, egui::vec2(-500.0, -500.0), 100.0, 200.0),
        ] {
            let drag = ResizeDrag {
                zone,
                origin,
                start_cursor: egui::pos2(500.0, 500.0),
            };
            let result = resized_rect(drag, drag.start_cursor + delta);
            assert_eq!(
                result,
                Rect {
                    x: expected_x,
                    y: expected_y,
                    w: MIN_REGION_WIDTH_PX,
                    h: MIN_REGION_HEIGHT_PX
                }
            );
        }
    }

    #[test]
    fn moving_directx_frame_preserves_size_and_tracks_cursor_delta() {
        let origin = Rect {
            x: 100.0,
            y: 200.0,
            w: 300.0,
            h: 150.0,
        };
        let drag = ResizeDrag {
            zone: Zone::Move,
            origin,
            start_cursor: egui::pos2(150.0, 210.0),
        };
        assert_eq!(
            resized_rect(drag, egui::pos2(190.0, 245.0)),
            Rect {
                x: 140.0,
                y: 235.0,
                ..origin
            }
        );
    }
}
