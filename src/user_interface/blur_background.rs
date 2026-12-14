//! Prepare a small blurred copy of the captured frame for overlay backgrounds.
use crate::core::ports::FrameRgba;
use parking_lot::Mutex;
use std::sync::{Arc, Weak};

#[derive(Clone)]
pub(super) struct BlurKey {
    frame: Weak<Vec<u8>>,
    dimensions: [u32; 2],
    avoid_black: bool,
}

impl BlurKey {
    fn new(frame: &FrameRgba, avoid_black: bool) -> Self {
        Self {
            frame: Arc::downgrade(&frame.data),
            dimensions: [frame.width, frame.height],
            avoid_black,
        }
    }

    pub(super) fn matches(&self, frame: &FrameRgba, avoid_black: bool) -> bool {
        self.frame.ptr_eq(&Arc::downgrade(&frame.data)) && self.compatible(frame, avoid_black)
    }

    pub(super) fn compatible(&self, frame: &FrameRgba, avoid_black: bool) -> bool {
        self.dimensions == [frame.width, frame.height] && self.avoid_black == avoid_black
    }
}

struct BlurJob {
    frame: FrameRgba,
    avoid_black: bool,
}

#[derive(Default)]
struct BlurQueue {
    running: bool,
    generation: u64,
    active: Option<BlurKey>,
    pending: Option<BlurJob>,
    completed: Option<(BlurKey, image::RgbaImage)>,
}

/// One active job and at most one latest pending frame per overlay.
#[derive(Default)]
pub(super) struct BlurWorker {
    queue: Mutex<BlurQueue>,
}

impl BlurWorker {
    pub(super) fn cancel_pending(&self) {
        let mut queue = self.queue.lock();
        queue.generation = queue.generation.wrapping_add(1);
        queue.active = None;
        queue.pending = None;
        queue.completed = None;
    }

    pub(super) fn request(
        self: &Arc<Self>,
        frame: &FrameRgba,
        avoid_black: bool,
        ctx: &egui::Context,
    ) -> Option<(BlurKey, image::RgbaImage)> {
        let mut queue = self.queue.lock();
        let completed = queue
            .completed
            .take()
            .filter(|(key, _)| key.compatible(frame, avoid_black));
        let already_completed = completed
            .as_ref()
            .is_some_and(|(key, _)| key.matches(frame, avoid_black));
        let already_active = queue
            .active
            .as_ref()
            .is_some_and(|key| key.matches(frame, avoid_black));
        if already_completed || already_active {
            queue.pending = None;
        } else {
            queue.pending = Some(BlurJob {
                frame: frame.clone(),
                avoid_black,
            });
        }

        if !queue.running && queue.pending.is_some() {
            queue.running = true;
            let worker = Arc::clone(self);
            let context = ctx.clone();
            let viewport = ctx.viewport_id();
            if let Err(error) = std::thread::Builder::new()
                .name("overlay-blur".into())
                .spawn(move || {
                    loop {
                        let (job, generation) = {
                            let mut queue = worker.queue.lock();
                            match queue.pending.take() {
                                Some(job) => {
                                    queue.active = Some(BlurKey::new(&job.frame, job.avoid_black));
                                    (job, queue.generation)
                                }
                                None => {
                                    queue.running = false;
                                    break;
                                }
                            }
                        };
                        let key = BlurKey::new(&job.frame, job.avoid_black);
                        let image = blurred_frame(&job.frame, job.avoid_black);
                        let mut queue = worker.queue.lock();
                        queue.active = None;
                        if let Some(image) = image.filter(|_| generation == queue.generation) {
                            queue.completed = Some((key, image));
                            drop(queue);
                            context.request_repaint_of(viewport);
                        }
                    }
                })
            {
                queue.running = false;
                tracing::warn!(%error, "Could not start overlay blur worker");
            }
        }
        completed
    }
}

/// Bound both the texture size and blur cost even for a large capture region.
const MAX_SIDE: u32 = 512;
const BLUR_SIGMA: f32 = 5.0;
const EDGE_FEATHER: f32 = 8.0;

/// Blend a blurred rectangle into the live screen with a transparent edge.
pub(super) fn feathered_mesh(
    rect: egui::Rect,
    frame_rect: egui::Rect,
    texture: egui::TextureId,
) -> Option<egui::Mesh> {
    if !rect.is_positive()
        || !frame_rect.is_positive()
        || ![
            rect.left(),
            rect.top(),
            rect.right(),
            rect.bottom(),
            frame_rect.left(),
            frame_rect.top(),
            frame_rect.right(),
            frame_rect.bottom(),
        ]
        .iter()
        .all(|value| value.is_finite())
        || !rect.intersect(frame_rect).is_positive()
    {
        return None;
    }
    let feather = EDGE_FEATHER
        .min(rect.width() * 0.2)
        .min(rect.height() * 0.2);
    let xs = [
        rect.left(),
        rect.left() + feather,
        rect.right() - feather,
        rect.right(),
    ];
    let ys = [
        rect.top(),
        rect.top() + feather,
        rect.bottom() - feather,
        rect.bottom(),
    ];
    let mut mesh = egui::Mesh::with_texture(texture);
    for (row, y) in ys.into_iter().enumerate() {
        for (column, x) in xs.into_iter().enumerate() {
            let alpha = if row == 0 || row == 3 || column == 0 || column == 3 {
                0
            } else {
                255
            };
            mesh.vertices.push(egui::epaint::Vertex {
                pos: egui::pos2(x, y),
                uv: egui::pos2(
                    (x - frame_rect.left()) / frame_rect.width(),
                    (y - frame_rect.top()) / frame_rect.height(),
                ),
                color: egui::Color32::from_white_alpha(alpha),
            });
        }
    }
    for row in 0..3 {
        for column in 0..3 {
            let top_left = row * 4 + column;
            mesh.add_triangle(top_left, top_left + 1, top_left + 4);
            mesh.add_triangle(top_left + 1, top_left + 5, top_left + 4);
        }
    }
    Some(mesh)
}

pub(super) fn blurred_frame(frame: &FrameRgba, avoid_black: bool) -> Option<image::RgbaImage> {
    let expected = (frame.width as usize)
        .checked_mul(frame.height as usize)?
        .checked_mul(4)?;
    if frame.width == 0 || frame.height == 0 || frame.data.len() != expected {
        return None;
    }
    let source = image::ImageBuffer::<image::Rgba<u8>, &[u8]>::from_raw(
        frame.width,
        frame.height,
        frame.data.as_slice(),
    )?;
    let scale = (MAX_SIDE as f64 / f64::from(frame.width.max(frame.height))).min(1.0);
    let width = (f64::from(frame.width) * scale).round().max(1.0) as u32;
    let height = (f64::from(frame.height) * scale).round().max(1.0) as u32;
    let small = image::imageops::thumbnail(&source, width, height);
    let mut blurred = image::imageops::blur(&small, BLUR_SIGMA);
    for pixel in blurred.pixels_mut() {
        // Captured pixels are treated as opaque. Black is the transparency key
        // only on the legacy Windows overlay path.
        if avoid_black && pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0 {
            pixel[0] = 1;
            pixel[1] = 1;
            pixel[2] = 1;
        }
        pixel[3] = 255;
    }
    Some(blurred)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn background_worker_produces_and_reuses_matching_frames() {
        let frame = FrameRgba {
            width: 32,
            height: 32,
            data: Arc::new(vec![255; 32 * 32 * 4]),
        };
        let worker = Arc::new(BlurWorker::default());
        let context = egui::Context::default();
        assert!(worker.request(&frame, false, &context).is_none());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let (key, image) = loop {
            if let Some(result) = worker.request(&frame, false, &context) {
                break result;
            }
            assert!(
                std::time::Instant::now() < until,
                "blur worker did not finish"
            );
            std::thread::yield_now();
        };
        assert!(key.matches(&frame, false));
        assert!(!key.matches(&frame, true));
        assert_eq!(image.dimensions(), (32, 32));
    }

    #[test]
    fn pending_blur_replaces_old_frames_and_can_be_cancelled() {
        let frame = |value| FrameRgba {
            width: 4,
            height: 4,
            data: Arc::new(vec![value; 4 * 4 * 4]),
        };
        let active = frame(1);
        let older = frame(2);
        let latest = frame(3);
        let worker = Arc::new(BlurWorker::default());
        {
            let mut queue = worker.queue.lock();
            queue.running = true;
            queue.active = Some(BlurKey::new(&active, false));
        }
        let context = egui::Context::default();
        worker.request(&older, false, &context);
        worker.request(&latest, false, &context);
        assert!(Arc::ptr_eq(
            &worker.queue.lock().pending.as_ref().unwrap().frame.data,
            &latest.data
        ));
        worker.cancel_pending();
        assert!(worker.queue.lock().pending.is_none());
        assert!(worker.queue.lock().active.is_none());
    }

    #[test]
    fn feather_mesh_preserves_the_interior_and_fades_the_perimeter() {
        let frame = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(200.0, 100.0));
        let rect = egui::Rect::from_min_max(egui::pos2(20.0, 10.0), egui::pos2(120.0, 60.0));
        let mesh = feathered_mesh(rect, frame, egui::TextureId::Managed(7)).unwrap();
        assert_eq!(mesh.vertices.len(), 16);
        assert_eq!(mesh.indices.len(), 54);
        assert_eq!(mesh.vertices[0].color.a(), 0);
        assert_eq!(mesh.vertices[5].color.a(), 255);
        assert_eq!(mesh.vertices[15].color.a(), 0);
        assert_eq!(mesh.vertices[0].uv, egui::pos2(0.1, 0.1));
        assert_eq!(mesh.vertices[15].uv, egui::pos2(0.6, 0.6));
        assert!(feathered_mesh(egui::Rect::NOTHING, frame, egui::TextureId::Managed(7)).is_none());
    }

    #[test]
    fn blur_softens_edges_and_keeps_pixels_opaque() {
        let mut pixels = vec![255; 32 * 32 * 4];
        for y in 0..32 {
            for x in 0..16 {
                let i = (y * 32 + x) * 4;
                pixels[i..i + 3].fill(0);
            }
        }
        let frame = FrameRgba {
            width: 32,
            height: 32,
            data: Arc::new(pixels),
        };
        let result = blurred_frame(&frame, false).unwrap();
        assert!(result.get_pixel(15, 16)[0] > 0);
        assert!(result.get_pixel(16, 16)[0] < 255);
        assert!(result.pixels().all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn rejects_invalid_frames_and_avoids_legacy_color_key() {
        let invalid = FrameRgba {
            width: 4,
            height: 4,
            data: Arc::new(vec![0; 3]),
        };
        assert!(blurred_frame(&invalid, false).is_none());
        let black = FrameRgba {
            width: 4,
            height: 4,
            data: Arc::new(vec![0; 4 * 4 * 4]),
        };
        assert!(
            blurred_frame(&black, true)
                .unwrap()
                .pixels()
                .all(|p| p.0 == [1, 1, 1, 255])
        );
    }

    #[test]
    fn bounds_texture_size() {
        let frame = FrameRgba {
            width: 1024,
            height: 64,
            data: Arc::new(vec![255; 1024 * 64 * 4]),
        };
        let result = blurred_frame(&frame, false).unwrap();
        assert_eq!(result.dimensions(), (512, 32));
    }
}
