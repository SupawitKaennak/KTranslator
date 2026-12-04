//! Fullscreen region picker / editor (Luna-style, single viewport).
//!
//! One opaque fullscreen window with a screenshot — no transparent layered HWND,
//! no multi-helper jitter. Used for both "select new area" and "adjust existing".

use std::sync::Arc;

use egui::{self, Color32, Pos2, Sense, Stroke};
use parking_lot::Mutex;
use screenshots::Screen;

use crate::core::{ports::{FrameRgba, FrameSource}, types::{Rect, MIN_REGION_HEIGHT_PX, MIN_REGION_WIDTH_PX}};

const HANDLE_RADIUS: f32 = 9.0;

fn handle_radius(rect: egui::Rect) -> f32 {
    HANDLE_RADIUS.min(rect.width().min(rect.height()) * 0.25)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handle {
    Body,
    N,
    S,
    E,
    W,
    Ne,
    Nw,
    Se,
    Sw,
}

/// Result of the region overlay (one shot).
pub enum RegionOutcome {
    Cancelled,
    Done { slot: usize, rect: Rect },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionMode {
    /// Drag empty area to draw a new rectangle.
    Create,
    /// Move / resize an existing rectangle.
    Edit,
}

pub struct RegionOverlayState {
    pub slot_idx: usize,
    pub mode: RegionMode,
    pub session_id: String,
    pub texture: egui::TextureHandle,
    pub origin: (i32, i32),
    pub px: (u32, u32),
    /// Selection in **screen** pixels.
    pub rect: Option<Rect>,
    create_drag_start: Option<Pos2>,
    create_drag_current: Option<Pos2>,
    active_handle: Option<Handle>,
    drag_pointer_start: Option<Pos2>,
    drag_rect_origin: Option<Rect>,
    /// True while the user is dragging a handle or the box body (edit mode).
    edit_drag_active: bool,
}

pub(crate) struct RegionCapture {
    pub slot_idx: usize,
    pub requested_display_id: u32,
    pub frame: FrameRgba,
    pub origin: (i32, i32),
}

/// Capture the selected display in a worker; creating a WGC/DXGI session can
/// take time and must not block the UI event loop.
pub(crate) fn capture_region_screen(slot_idx: usize, display_id: u32, capture: &dyn FrameSource) -> anyhow::Result<RegionCapture> {
    let screens = Screen::all()?;
    let screen = screens.iter().find(|s| s.display_info.id == display_id)
        .or_else(|| if display_id == 0 { screens.iter().find(|s| s.display_info.is_primary) } else { None })
        .ok_or_else(|| anyhow::anyhow!("Selected display is no longer available"))?;
    let info = screen.display_info;
    let mut result = capture_region_frame(slot_idx, info.id, (info.x, info.y), (info.width, info.height), capture)?;
    result.requested_display_id = display_id;
    Ok(result)
}

fn capture_region_frame(slot_idx: usize, display_id: u32, origin: (i32, i32), px: (u32, u32), capture: &dyn FrameSource) -> anyhow::Result<RegionCapture> {
    let rect = Rect { x: origin.0 as f32, y: origin.1 as f32, w: px.0 as f32, h: px.1 as f32 };
    let frame = capture.capture_rect(rect, display_id)?;
    Ok(RegionCapture { slot_idx, requested_display_id: display_id, frame, origin })
}

impl RegionOverlayState {
    /// Open the area picker. If `existing` is set, shows handles to move/resize it.
    pub(crate) fn start(captured: RegionCapture, ctx: &egui::Context, existing: Option<Rect>) -> Self {
        let mut s = Self::from_capture(captured, ctx);
        if let Some(r) = existing {
            s.mode = RegionMode::Edit;
            s.rect = Some(r);
        } else {
            s.mode = RegionMode::Create;
        }
        s
    }

    fn from_capture(captured: RegionCapture, ctx: &egui::Context) -> Self {
        let RegionCapture { slot_idx, frame, origin, .. } = captured;
        let (w, h) = (frame.width, frame.height);
        let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &frame.data);
        let tid = format!(
            "region_{}_{}",
            slot_idx,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let texture = ctx.load_texture(tid.clone(), color, Default::default());
        Self {
            slot_idx,
            mode: RegionMode::Create,
            session_id: tid,
            texture,
            origin,
            px: (w, h),
            rect: None,
            create_drag_start: None,
            create_drag_current: None,
            active_handle: None,
            drag_pointer_start: None,
            drag_rect_origin: None,
            edit_drag_active: false,
        }
    }

    fn screen_to_egui(&self, img_rect: &egui::Rect, r: Rect) -> egui::Rect {
        let w = self.px.0 as f32;
        let h = self.px.1 as f32;
        let nx1 = ((r.x - self.origin.0 as f32) / w).clamp(0.0, 1.0);
        let ny1 = ((r.y - self.origin.1 as f32) / h).clamp(0.0, 1.0);
        let nx2 = ((r.x + r.w - self.origin.0 as f32) / w).clamp(0.0, 1.0);
        let ny2 = ((r.y + r.h - self.origin.1 as f32) / h).clamp(0.0, 1.0);
        egui::Rect::from_min_max(
            egui::pos2(
                img_rect.min.x + nx1 * img_rect.width(),
                img_rect.min.y + ny1 * img_rect.height(),
            ),
            egui::pos2(
                img_rect.min.x + nx2 * img_rect.width(),
                img_rect.min.y + ny2 * img_rect.height(),
            ),
        )
    }

    fn pixel_to_screen(&self, img_rect: &egui::Rect, p: Pos2) -> (f32, f32) {
        let w = self.px.0 as f32;
        let h = self.px.1 as f32;
        let nx = ((p.x - img_rect.min.x) / img_rect.width()).clamp(0.0, 1.0);
        let ny = ((p.y - img_rect.min.y) / img_rect.height()).clamp(0.0, 1.0);
        (self.origin.0 as f32 + nx * w, self.origin.1 as f32 + ny * h)
    }

    fn try_finish_create(&self, img_rect: &egui::Rect, a: Pos2, b: Pos2) -> Option<Rect> {
        let (sx1, sy1) = self.pixel_to_screen(img_rect, a);
        let (sx2, sy2) = self.pixel_to_screen(img_rect, b);
        let x = sx1.min(sx2);
        let y = sy1.min(sy2);
        let w = (sx1 - sx2).abs();
        let h = (sy1 - sy2).abs();
        if w < MIN_REGION_WIDTH_PX || h < MIN_REGION_HEIGHT_PX {
            return None;
        }
        Some(Rect { x, y, w, h })
    }

    fn hit_handle(egui_r: egui::Rect, p: Pos2) -> Option<Handle> {
        let corners = [
            (egui_r.left_top(), Handle::Nw),
            (egui_r.right_top(), Handle::Ne),
            (egui_r.left_bottom(), Handle::Sw),
            (egui_r.right_bottom(), Handle::Se),
        ];
        for (c, h) in corners {
            if p.distance(c) <= handle_radius(egui_r) {
                return Some(h);
            }
        }
        let edges = [
            (egui::pos2(egui_r.center().x, egui_r.top()), Handle::N),
            (egui::pos2(egui_r.center().x, egui_r.bottom()), Handle::S),
            (egui::pos2(egui_r.left(), egui_r.center().y), Handle::W),
            (egui::pos2(egui_r.right(), egui_r.center().y), Handle::E),
        ];
        for (c, h) in edges {
            if p.distance(c) <= handle_radius(egui_r) {
                return Some(h);
            }
        }
        if egui_r.contains(p) {
            return Some(Handle::Body);
        }
        None
    }

    fn apply_handle_drag(origin: Rect, handle: Handle, dx: f32, dy: f32) -> Rect {
        let mut x = origin.x;
        let mut y = origin.y;
        let mut w = origin.w;
        let mut h = origin.h;
        match handle {
            Handle::Body => {
                x += dx;
                y += dy;
            }
            Handle::E => w = (origin.w + dx).max(MIN_REGION_WIDTH_PX),
            Handle::W => {
                let nw = (origin.w - dx).max(MIN_REGION_WIDTH_PX);
                x = origin.x + origin.w - nw;
                w = nw;
            }
            Handle::S => h = (origin.h + dy).max(MIN_REGION_HEIGHT_PX),
            Handle::N => {
                let nh = (origin.h - dy).max(MIN_REGION_HEIGHT_PX);
                y = origin.y + origin.h - nh;
                h = nh;
            }
            Handle::Se => {
                w = (origin.w + dx).max(MIN_REGION_WIDTH_PX);
                h = (origin.h + dy).max(MIN_REGION_HEIGHT_PX);
            }
            Handle::Sw => {
                let nw = (origin.w - dx).max(MIN_REGION_WIDTH_PX);
                x = origin.x + origin.w - nw;
                w = nw;
                h = (origin.h + dy).max(MIN_REGION_HEIGHT_PX);
            }
            Handle::Ne => {
                w = (origin.w + dx).max(MIN_REGION_WIDTH_PX);
                let nh = (origin.h - dy).max(MIN_REGION_HEIGHT_PX);
                y = origin.y + origin.h - nh;
                h = nh;
            }
            Handle::Nw => {
                let nw = (origin.w - dx).max(MIN_REGION_WIDTH_PX);
                x = origin.x + origin.w - nw;
                w = nw;
                let nh = (origin.h - dy).max(MIN_REGION_HEIGHT_PX);
                y = origin.y + origin.h - nh;
                h = nh;
            }
        }
        Rect {
            x: x.round(),
            y: y.round(),
            w: w.round(),
            h: h.round(),
        }
    }
}

pub fn run_region_viewport(
    ctx: &egui::Context,
    state: Arc<Mutex<RegionOverlayState>>,
    outcome: Arc<Mutex<Option<RegionOutcome>>>,
    lang: crate::infrastructure::settings::UiLanguage,
) {
    let i18n = crate::user_interface::i18n::get_i18n(lang);
    let title = i18n.region_title;

    let state_clone = state.clone();
    let outcome_clone = outcome.clone();
    let (session_id, origin, px) = {
        let state = state.lock();
        (state.session_id.clone(), state.origin, state.px)
    };
    // Create the window on the selected display before requesting fullscreen.
    // egui-winit reapplies the initial position after creation; combining that
    // position with a fullscreen builder moves the fullscreen window away
    // from its monitor, so fullscreen must be requested only afterwards.
    let ppp = ctx.native_pixels_per_point().unwrap_or(1.0).max(0.1);
    let monitor_center = egui::pos2(
        (origin.0 as f32 + px.0 as f32 * 0.5) / ppp,
        (origin.1 as f32 + px.1 as f32 * 0.5) / ppp,
    );
    
    ctx.show_viewport_deferred(
        egui::ViewportId::from_hash_of(&session_id),
        egui::ViewportBuilder::default()
            .with_title(title)
            .with_position(monitor_center)
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_visible(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop),
        move |ctx, class| {
            let i18n = crate::user_interface::i18n::get_i18n(lang);
            crate::user_interface::font_loader_setup::setup_fonts(ctx);

            let first_frame_key = egui::Id::new(("region_first_frame", session_id.clone()));
            let stage = ctx.data(|d| d.get_temp::<u8>(first_frame_key)).unwrap_or(0);
            if stage == 0 {
                ctx.data_mut(|d| d.insert_temp(first_frame_key, 1u8));
                // Use the child viewport's actual scale, including egui zoom.
                let scale = ctx.pixels_per_point().max(0.1);
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                    (origin.0 as f32 + px.0 as f32 * 0.5) / scale,
                    (origin.1 as f32 + px.1 as f32 * 0.5) / scale,
                )));
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
                ctx.request_repaint();
            } else if stage == 1 && ctx.input(|i| i.viewport().fullscreen == Some(true)) {
                ctx.data_mut(|d| d.insert_temp(first_frame_key, 2u8));
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            } else if stage == 1 {
                ctx.request_repaint_after(std::time::Duration::from_millis(30));
            }

            if matches!(class, egui::ViewportClass::Embedded) {
                egui::Window::new(i18n.region).show(ctx, |ui| {
                    region_content(ui, &state_clone, &outcome_clone, i18n);
                });
            } else {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(egui::Color32::TRANSPARENT))
                    .show(ctx, |ui| {
                        region_content(ui, &state_clone, &outcome_clone, i18n);
                    });
            }
        },
    );
}

fn region_content(
    ui: &mut egui::Ui,
    state: &Arc<Mutex<RegionOverlayState>>,
    outcome: &Arc<Mutex<Option<RegionOutcome>>>,
    i18n: &crate::user_interface::i18n::I18n,
) {
    // If outcome is set, we're waiting for the parent to destroy this viewport.
    // Keep painting the frozen screenshot to prevent the default white background from flashing.
    if outcome.lock().is_some() {
        let st = state.lock();
        let tex = st.texture.clone();
        let full_rect = ui.max_rect();
        let painter = ui.painter();
        painter.image(
            tex.id(),
            full_rect,
            egui::Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        painter.rect_filled(full_rect, 0.0, Color32::from_black_alpha(140));
        return;
    }

    let mut st = state.lock();
    let tex = st.texture.clone();
    let mode = st.mode;
    let _slot_idx = st.slot_idx;

    if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
        drop(st);
        *outcome.lock() = Some(RegionOutcome::Cancelled);
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
        return;
    }

    let full_rect = ui.max_rect();
    let painter = ui.painter();
    let pointer = ui.ctx().input(|i| i.pointer.latest_pos());

    painter.image(
        tex.id(),
        full_rect,
        egui::Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    painter.rect_filled(full_rect, 0.0, Color32::from_black_alpha(140));

    match mode {
        RegionMode::Create => run_create_mode(ui, &mut st, &full_rect, pointer, outcome, i18n),
        RegionMode::Edit => run_edit_mode(ui, &mut st, &full_rect, pointer, outcome, i18n),
    }
}

fn run_create_mode(
    ui: &mut egui::Ui,
    st: &mut RegionOverlayState,
    full_rect: &egui::Rect,
    pointer: Option<Pos2>,
    outcome: &Arc<Mutex<Option<RegionOutcome>>>,
    i18n: &crate::user_interface::i18n::I18n,
) {
    let painter = ui.painter();
    let response = ui.interact(*full_rect, ui.id().with("create"), Sense::click_and_drag());

    if response.drag_started() {
        // The drag threshold is crossed after the mouse has already moved.
        // Starting at the current pointer loses the first part of the drag,
        // and fast drags may end up with a zero-sized selection.
        st.create_drag_start = ui.ctx().input(|i| i.pointer.press_origin()).or(pointer);
        st.create_drag_current = pointer;
    }
    if response.dragged() {
        if let Some(p) = pointer {
            st.create_drag_current = Some(p);
        }
    }

    if let (Some(start), Some(curr)) = (st.create_drag_start, st.create_drag_current) {
        let r = egui::Rect::from_two_pos(start, curr);
        painter.image(
            st.texture.id(),
            r,
            egui::Rect::from_min_max(
                egui::pos2(
                    (r.min.x - full_rect.min.x) / full_rect.width(),
                    (r.min.y - full_rect.min.y) / full_rect.height(),
                ),
                egui::pos2(
                    (r.max.x - full_rect.min.x) / full_rect.width(),
                    (r.max.y - full_rect.min.y) / full_rect.height(),
                ),
            ),
            Color32::WHITE,
        );
        draw_selection_chrome(painter, r, st, full_rect, start, curr, i18n);
    }

    if let Some(p) = pointer {
        draw_crosshair(painter, *full_rect, p);
    }

    if response.drag_stopped() {
        if let Some(p) = pointer {
            st.create_drag_current = Some(p);
        }
        if let (Some(a), Some(b)) = (st.create_drag_start, st.create_drag_current) {
            if let Some(rect) = st.try_finish_create(full_rect, a, b) {
                let slot = st.slot_idx;
                *outcome.lock() = Some(RegionOutcome::Done {
                    slot,
                    rect: rect.snap_to_pixels(),
                });
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                return;
            }
        }
        st.create_drag_start = None;
        st.create_drag_current = None;
    }
}

fn run_edit_mode(
    ui: &mut egui::Ui,
    st: &mut RegionOverlayState,
    full_rect: &egui::Rect,
    pointer: Option<Pos2>,
    outcome: &Arc<Mutex<Option<RegionOutcome>>>,
    i18n: &crate::user_interface::i18n::I18n,
) {
    let screen_rect = match st.rect {
        Some(r) => r,
        None => return,
    };
    let egui_r = st.screen_to_egui(full_rect, screen_rect);

    {
        let painter = ui.painter();
        painter.image(
            st.texture.id(),
            egui_r,
            egui::Rect::from_min_max(
                egui::pos2(
                    (egui_r.min.x - full_rect.min.x) / full_rect.width(),
                    (egui_r.min.y - full_rect.min.y) / full_rect.height(),
                ),
                egui::pos2(
                    (egui_r.max.x - full_rect.min.x) / full_rect.width(),
                    (egui_r.max.y - full_rect.min.y) / full_rect.height(),
                ),
            ),
            Color32::WHITE,
        );
        draw_handles(painter, egui_r);
        let stroke = Stroke::new(2.5_f32, Color32::from_rgb(0, 255, 128));
        painter.rect_stroke(egui_r, 0.0, stroke, egui::StrokeKind::Outside);
        let label = format!(
            "{} × {} — {}",
            screen_rect.w.round() as i32,
            screen_rect.h.round() as i32,
            i18n.release_to_save
        );
        let galley =
            painter.layout_no_wrap(label, egui::FontId::proportional(14.0), Color32::WHITE);
        let label_pos = egui::pos2(
            egui_r.center().x - galley.size().x / 2.0,
            egui_r.max.y + 8.0,
        );
        let bg = egui::Rect::from_min_size(
            label_pos - egui::vec2(4.0, 2.0),
            galley.size() + egui::vec2(8.0, 4.0),
        );
        painter.rect_filled(bg, 4.0, Color32::from_black_alpha(200));
        painter.galley(label_pos, galley, Color32::WHITE);
    }

    let Some(p) = pointer else {
        return;
    };

    if ui.ctx().input(|i| i.pointer.primary_pressed()) {
        st.active_handle = RegionOverlayState::hit_handle(egui_r, p);
        if st.active_handle.is_some() {
            st.drag_pointer_start = Some(p);
            st.drag_rect_origin = st.rect;
            st.edit_drag_active = true;
        }
    }

    if ui.ctx().input(|i| i.pointer.primary_down()) {
        if let (Some(handle), Some(start_p), Some(origin)) =
            (st.active_handle, st.drag_pointer_start, st.drag_rect_origin)
        {
            let (sx0, sy0) = st.pixel_to_screen(full_rect, start_p);
            let (sx1, sy1) = st.pixel_to_screen(full_rect, p);
            let dx = sx1 - sx0;
            let dy = sy1 - sy0;
            st.rect = Some(RegionOverlayState::apply_handle_drag(
                origin, handle, dx, dy,
            ));
        }
    }

    if ui.ctx().input(|i| i.pointer.primary_released()) {
        if st.edit_drag_active {
            if let Some(rect) = st.rect.map(|r| r.snap_to_pixels()) {
                let slot = st.slot_idx;
                *outcome.lock() = Some(RegionOutcome::Done { slot, rect });
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                return;
            }
            st.edit_drag_active = false;
        }
        st.active_handle = None;
        st.drag_pointer_start = None;
        st.drag_rect_origin = None;
    }

    if let Some(handle) = st.active_handle {
        ui.ctx().set_cursor_icon(cursor_for_handle(handle));
    } else if let Some(h) = RegionOverlayState::hit_handle(egui_r, p) {
        ui.ctx().set_cursor_icon(cursor_for_handle(h));
    }
}

fn cursor_for_handle(h: Handle) -> egui::CursorIcon {
    match h {
        Handle::Body => egui::CursorIcon::Grab,
        Handle::N | Handle::S => egui::CursorIcon::ResizeVertical,
        Handle::E | Handle::W => egui::CursorIcon::ResizeHorizontal,
        Handle::Nw | Handle::Se => egui::CursorIcon::ResizeNwSe,
        Handle::Ne | Handle::Sw => egui::CursorIcon::ResizeNeSw,
    }
}

fn draw_handles(painter: &egui::Painter, r: egui::Rect) {
    let fill = Color32::from_rgb(0, 220, 120);
    let stroke = Stroke::new(1.5_f32, Color32::WHITE);
    let radius = handle_radius(r);
    for c in [
        r.left_top(),
        r.right_top(),
        r.left_bottom(),
        r.right_bottom(),
    ] {
        let hr =
            egui::Rect::from_center_size(c, egui::vec2(radius * 2.0, radius * 2.0));
        painter.rect_filled(hr, 3.0, fill);
        painter.rect_stroke(hr, 3.0, stroke, egui::StrokeKind::Outside);
    }
}

fn draw_selection_chrome(
    painter: &egui::Painter,
    r: egui::Rect,
    st: &RegionOverlayState,
    full_rect: &egui::Rect,
    start: Pos2,
    curr: Pos2,
    _i18n: &crate::user_interface::i18n::I18n,
) {
    painter.rect_stroke(
        r,
        0.0,
        Stroke::new(2.0_f32, Color32::from_rgb(0, 255, 128)),
        egui::StrokeKind::Outside,
    );
    draw_handles(painter, r);
    let (sx1, sy1) = st.pixel_to_screen(full_rect, start);
    let (sx2, sy2) = st.pixel_to_screen(full_rect, curr);
    let w = (sx1 - sx2).abs() as i32;
    let h = (sy1 - sy2).abs() as i32;
    let label = format!("{w} x {h}");
    let galley = painter.layout_no_wrap(label, egui::FontId::proportional(14.0), Color32::WHITE);
    let label_pos = curr + egui::vec2(10.0, 10.0);
    let label_rect = egui::Rect::from_min_size(
        label_pos - egui::vec2(4.0, 2.0),
        galley.size() + egui::vec2(8.0, 4.0),
    );
    painter.rect_filled(label_rect, 4.0, Color32::from_black_alpha(200));
    painter.galley(label_pos, galley, Color32::WHITE);
}

fn draw_crosshair(painter: &egui::Painter, full_rect: egui::Rect, p: Pos2) {
    let stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 100));
    painter.line_segment(
        [
            egui::pos2(full_rect.left(), p.y),
            egui::pos2(full_rect.right(), p.y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            egui::pos2(p.x, full_rect.top()),
            egui::pos2(p.x, full_rect.bottom()),
        ],
        stroke,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_picker_captures_physical_display_coordinates() {
        struct RecordingCapture(Mutex<Option<(Rect, u32)>>);
        impl FrameSource for RecordingCapture {
            fn capture_rect(&self, rect: Rect, id: u32) -> anyhow::Result<FrameRgba> {
                *self.0.lock() = Some((rect, id));
                Ok(FrameRgba { width: 2, height: 1, data: Arc::new(vec![1, 2, 3, 255, 4, 5, 6, 255]) })
            }
        }
        let capture = RecordingCapture(Mutex::new(None));
        let result = capture_region_frame(3, 42, (-1920, -100), (1920, 1080), &capture).unwrap();
        assert_eq!(*capture.0.lock(), Some((Rect { x: -1920.0, y: -100.0, w: 1920.0, h: 1080.0 }, 42)));
        assert_eq!(result.slot_idx, 3);
        assert_eq!(result.requested_display_id, 42);
        assert_eq!(result.origin, (-1920, -100));
        assert_eq!(&result.frame.data[..4], &[1, 2, 3, 255]);
    }

    #[test]
    fn fast_drag_saves_from_mouse_press_to_release() {
        let ctx = egui::Context::default();
        let state = Arc::new(Mutex::new(RegionOverlayState {
            slot_idx: 0,
            mode: RegionMode::Create,
            session_id: "fast-drag".to_owned(),
            texture: ctx.load_texture("fast-drag", egui::ColorImage::new([1, 1], Color32::BLACK), Default::default()),
            origin: (-1920, 100),
            px: (400, 300),
            rect: None,
            create_drag_start: None,
            create_drag_current: None,
            active_handle: None,
            drag_pointer_start: None,
            drag_rect_origin: None,
            edit_drag_active: false,
        }));
        let outcome = Arc::new(Mutex::new(None));
        let screen = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0));
        let run = |events| {
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    region_content(ui, &state, &outcome, crate::user_interface::i18n::get_i18n(crate::infrastructure::settings::UiLanguage::English));
                });
            });
        };
        let start = egui::pos2(30.0, 40.0);
        let end = egui::pos2(180.0, 140.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        };
        run(vec![]);
        run(vec![egui::Event::PointerMoved(start), button(start, true)]);
        run(vec![egui::Event::PointerMoved(end)]);
        run(vec![button(end, false)]);
        match outcome.lock().take() {
            Some(RegionOutcome::Done { rect, .. }) => assert_eq!(rect, Rect { x: -1890.0, y: 140.0, w: 150.0, h: 100.0 }),
            _ => panic!("drag did not finish a selection"),
        };
    }

    #[test]
    fn selecting_small_areas_uses_physical_pixel_limits() {
        let ctx = egui::Context::default();
        let state = RegionOverlayState {
            slot_idx: 0,
            mode: RegionMode::Create,
            session_id: "test".to_owned(),
            texture: ctx.load_texture("test", egui::ColorImage::new([1, 1], Color32::BLACK), Default::default()),
            origin: (100, 200),
            px: (800, 600),
            rect: None,
            create_drag_start: None,
            create_drag_current: None,
            active_handle: None,
            drag_pointer_start: None,
            drag_rect_origin: None,
            edit_drag_active: false,
        };
        // The image is displayed at half its physical size (e.g. HiDPI).
        let image = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
        assert_eq!(state.try_finish_create(&image, egui::pos2(10.0, 10.0), egui::pos2(26.0, 22.0)),
            Some(Rect { x: 120.0, y: 220.0, w: 32.0, h: 24.0 }));
        assert!(state.try_finish_create(&image, egui::pos2(10.0, 10.0), egui::pos2(25.0, 22.0)).is_none());
    }

    #[test]
    fn small_region_has_usable_handles_and_resize_limits() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(32.0, 24.0));
        assert_eq!(RegionOverlayState::hit_handle(rect, rect.center()), Some(Handle::Body));
        assert_eq!(RegionOverlayState::hit_handle(rect, rect.left_top()), Some(Handle::Nw));
        assert_eq!(RegionOverlayState::hit_handle(rect, rect.right_center()), Some(Handle::E));

        let original = Rect { x: 10.0, y: 20.0, w: 80.0, h: 60.0 };
        let resized = RegionOverlayState::apply_handle_drag(original, Handle::Nw, 100.0, 100.0);
        assert_eq!(resized, Rect { x: 58.0, y: 56.0, w: 32.0, h: 24.0 });
    }
}
