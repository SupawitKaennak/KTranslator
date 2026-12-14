//! Shared monitor selection, bounds checking and GPU-to-CPU capture helpers.
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use parking_lot::Mutex;
use screenshots::Screen;
use windows::Win32::Graphics::{
    Direct3D11::{
        D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
        D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Device,
        ID3D11DeviceContext, ID3D11Texture2D,
    },
    Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
};

use crate::core::{ports::FrameRgba, types::Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Display {
    pub id: u32,
    pub monitor: isize,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub rotation: Rotation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rotation {
    R0,
    R90,
    R180,
    R270,
}

impl Rotation {
    fn from_degrees(degrees: f32) -> anyhow::Result<Self> {
        match degrees.round() as i32 {
            0 => Ok(Self::R0),
            90 => Ok(Self::R90),
            180 => Ok(Self::R180),
            270 => Ok(Self::R270),
            other => bail!("Unsupported display rotation: {other}°"),
        }
    }
}

#[derive(Default)]
pub struct DisplayCache(Mutex<Option<(Instant, Vec<Screen>)>>);

impl DisplayCache {
    pub fn invalidate(&self) {
        *self.0.lock() = None;
    }
    pub fn resolve(&self, display_id: u32) -> anyhow::Result<Display> {
        let mut guard = self.0.lock();
        if guard
            .as_ref()
            .is_none_or(|(time, _)| time.elapsed() >= Duration::from_secs(2))
        {
            *guard = Some((
                Instant::now(),
                Screen::all().context("enumerating displays")?,
            ));
        }
        let screens = &guard.as_ref().expect("screens initialized").1;
        let screen = screens
            .iter()
            .find(|s| s.display_info.id == display_id)
            .or_else(|| {
                if display_id == 0 {
                    screens.iter().find(|s| s.display_info.is_primary)
                } else {
                    None
                }
            })
            .ok_or_else(|| anyhow::anyhow!("Selected display is no longer available"))?;
        let info = screen.display_info;
        Ok(Display {
            id: info.id,
            monitor: info.raw_handle.0 as isize,
            x: info.x,
            y: info.y,
            width: info.width,
            height: info.height,
            rotation: Rotation::from_degrees(info.rotation)?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

pub fn validate_crop(rect: Rect, display: Display) -> anyhow::Result<Crop> {
    if ![rect.x, rect.y, rect.w, rect.h]
        .into_iter()
        .all(f32::is_finite)
    {
        bail!("Capture coordinates must be finite");
    }
    let x = rect.x.round() as i64 - i64::from(display.x);
    let y = rect.y.round() as i64 - i64::from(display.y);
    let w = rect.w.round() as i64;
    let h = rect.h.round() as i64;
    if x < 0
        || y < 0
        || w <= 0
        || h <= 0
        || x.checked_add(w)
            .is_none_or(|right| right > i64::from(display.width))
        || y.checked_add(h)
            .is_none_or(|bottom| bottom > i64::from(display.height))
    {
        bail!("Capture area is outside the selected display; select the area again");
    }
    // The region picker captures a whole display before the user chooses a
    // smaller OCR area; allow an 8K display here. The OCR pipeline separately
    // enforces its 32-million-pixel processing limit.
    if (w as u64).saturating_mul(h as u64) > 64_000_000 {
        bail!("Capture area exceeds the 64 million pixel limit");
    }
    Ok(Crop {
        x: x as u32,
        y: y as u32,
        w: w as u32,
        h: h as u32,
    })
}

fn raw_crop(crop: Crop, raw_w: u32, raw_h: u32, rotation: Rotation) -> anyhow::Result<Crop> {
    let (display_w, display_h) = match rotation {
        Rotation::R0 | Rotation::R180 => (raw_w, raw_h),
        _ => (raw_h, raw_w),
    };
    if crop.x.checked_add(crop.w).is_none_or(|end| end > display_w)
        || crop.y.checked_add(crop.h).is_none_or(|end| end > display_h)
    {
        bail!("Captured frame dimensions do not match the selected display");
    }
    Ok(match rotation {
        Rotation::R0 => crop,
        Rotation::R90 => Crop {
            x: crop.y,
            y: raw_h - crop.x - crop.w,
            w: crop.h,
            h: crop.w,
        },
        Rotation::R180 => Crop {
            x: raw_w - crop.x - crop.w,
            y: raw_h - crop.y - crop.h,
            w: crop.w,
            h: crop.h,
        },
        Rotation::R270 => Crop {
            x: raw_w - crop.y - crop.h,
            y: crop.x,
            w: crop.h,
            h: crop.w,
        },
    })
}

fn copy_bgra_to_rgba(
    data: &[u8],
    pitch: usize,
    crop: Crop,
    rotation: Rotation,
) -> anyhow::Result<FrameRgba> {
    let (raw_w, raw_h) = match rotation {
        Rotation::R0 | Rotation::R180 => (crop.w, crop.h),
        _ => (crop.h, crop.w),
    };
    let row_bytes = raw_w as usize * 4;
    if pitch < row_bytes
        || data.len()
            < pitch
                .checked_mul(raw_h as usize)
                .context("capture buffer overflow")?
    {
        bail!("Invalid GPU capture row pitch");
    }
    let mut rgba = vec![0u8; (crop.w as usize) * (crop.h as usize) * 4];
    for y in 0..crop.h as usize {
        for x in 0..crop.w as usize {
            let (sx, sy) = match rotation {
                Rotation::R0 => (x, y),
                Rotation::R90 => (y, crop.w as usize - 1 - x),
                Rotation::R180 => (crop.w as usize - 1 - x, crop.h as usize - 1 - y),
                Rotation::R270 => (crop.h as usize - 1 - y, x),
            };
            let src = sy * pitch + sx * 4;
            let dst = (y * crop.w as usize + x) * 4;
            rgba[dst..dst + 4].copy_from_slice(&[data[src + 2], data[src + 1], data[src], 255]);
        }
    }
    Ok(FrameRgba {
        width: crop.w,
        height: crop.h,
        data: Arc::new(rgba),
    })
}

/// Stores the latest frame on the GPU. Access to the immediate context must be
/// serialized by the owning session, including callbacks and CPU readback.
pub struct GpuFrame {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    texture: ID3D11Texture2D,
    width: u32,
    height: u32,
    staging: Option<(u32, u32, ID3D11Texture2D)>,
}

impl GpuFrame {
    pub fn new(
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        source: &ID3D11Texture2D,
    ) -> anyhow::Result<Self> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            source.GetDesc(&mut desc);
        }
        if desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM || desc.Width == 0 || desc.Height == 0 {
            bail!("Unsupported capture texture format or size");
        }
        desc.Usage = D3D11_USAGE_DEFAULT;
        desc.BindFlags = 0;
        desc.CPUAccessFlags = 0;
        desc.MiscFlags = 0;
        let mut texture = None;
        unsafe {
            device.CreateTexture2D(&desc, None, Some(&mut texture))?;
        }
        let texture = texture.context("CreateTexture2D returned no texture")?;
        unsafe {
            context.CopyResource(&texture, source);
        }
        Ok(Self {
            device,
            context,
            texture,
            width: desc.Width,
            height: desc.Height,
            staging: None,
        })
    }

    pub fn update(&mut self, source: &ID3D11Texture2D) -> anyhow::Result<()> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            source.GetDesc(&mut desc);
        }
        if desc.Width != self.width
            || desc.Height != self.height
            || desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
        {
            *self = Self::new(self.device.clone(), self.context.clone(), source)?;
        } else {
            unsafe {
                self.context.CopyResource(&self.texture, source);
            }
        }
        Ok(())
    }

    pub fn crop(&mut self, crop: Crop, rotation: Rotation) -> anyhow::Result<FrameRgba> {
        let raw = raw_crop(crop, self.width, self.height, rotation)?;
        if self
            .staging
            .as_ref()
            .is_none_or(|(w, h, _)| (*w, *h) != (raw.w, raw.h))
        {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            unsafe {
                self.texture.GetDesc(&mut desc);
            }
            desc.Width = raw.w;
            desc.Height = raw.h;
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging = None;
            unsafe {
                self.device
                    .CreateTexture2D(&desc, None, Some(&mut staging))?;
            }
            self.staging = Some((
                raw.w,
                raw.h,
                staging.context("CreateTexture2D returned no staging texture")?,
            ));
        }
        let staging = &self.staging.as_ref().expect("staging initialized").2;
        let region = D3D11_BOX {
            left: raw.x,
            top: raw.y,
            right: raw.x + raw.w,
            bottom: raw.y + raw.h,
            front: 0,
            back: 1,
        };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            self.context.CopySubresourceRegion(
                staging,
                0,
                0,
                0,
                0,
                &self.texture,
                0,
                Some(&region),
            );
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            if mapped.pData.is_null() {
                self.context.Unmap(staging, 0);
                bail!("GPU returned an empty capture buffer");
            }
            let bytes = std::slice::from_raw_parts(
                mapped.pData.cast::<u8>(),
                mapped.RowPitch as usize * raw.h as usize,
            );
            let result = copy_bgra_to_rgba(bytes, mapped.RowPitch as usize, crop, rotation);
            self.context.Unmap(staging, 0);
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crop_respects_negative_monitor_origins_and_rejects_cross_display() {
        let display = Display {
            id: 1,
            monitor: 1,
            x: -1200,
            y: -100,
            width: 1200,
            height: 900,
            rotation: Rotation::R0,
        };
        assert_eq!(
            validate_crop(
                Rect {
                    x: -1190.0,
                    y: -90.0,
                    w: 20.0,
                    h: 30.0
                },
                display
            )
            .unwrap(),
            Crop {
                x: 10,
                y: 10,
                w: 20,
                h: 30
            }
        );
        assert!(
            validate_crop(
                Rect {
                    x: -5.0,
                    y: 0.0,
                    w: 20.0,
                    h: 20.0
                },
                display
            )
            .is_err()
        );
    }

    #[test]
    fn region_picker_can_capture_a_full_8k_display() {
        let display = Display {
            id: 1,
            monitor: 1,
            x: 0,
            y: 0,
            width: 7680,
            height: 4320,
            rotation: Rotation::R0,
        };
        assert!(
            validate_crop(
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 7680.0,
                    h: 4320.0
                },
                display
            )
            .is_ok()
        );
    }
    #[test]
    fn rotations_restore_bgra_pixels_to_oriented_rgba() {
        let original = [1u8, 2, 3, 4, 5, 6];
        for (rotation, raw) in [
            (Rotation::R0, vec![1, 2, 3, 4, 5, 6]),
            (Rotation::R90, vec![3, 6, 2, 5, 1, 4]),
            (Rotation::R180, vec![6, 5, 4, 3, 2, 1]),
            (Rotation::R270, vec![4, 1, 5, 2, 6, 3]),
        ] {
            let width = if matches!(rotation, Rotation::R90 | Rotation::R270) {
                2
            } else {
                3
            };
            let bytes: Vec<u8> = raw.into_iter().flat_map(|v| [0, 0, v, 0]).collect();
            let frame = copy_bgra_to_rgba(
                &bytes,
                width * 4,
                Crop {
                    x: 0,
                    y: 0,
                    w: 3,
                    h: 2,
                },
                rotation,
            )
            .unwrap();
            assert_eq!(
                frame.data.chunks_exact(4).map(|p| p[0]).collect::<Vec<_>>(),
                original
            );
            assert!(frame.data.chunks_exact(4).all(|p| p[3] == 255));
        }
    }
}
