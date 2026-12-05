//! 桌面分页: the dots that say which page the desktop is on. Drawn bottom centre of the
//! monitor under the pointer for a moment after a flip, above the fences, click-through: a
//! page turn the user can see and count, without a tray balloon in the corner.

use pecofence_platform::layered::LayeredImage;
use pecofence_platform::monitors;
use pecofence_platform::window::{self, ClassOptions, Window, WindowClass};
use windows_core::Result;

const CLASS: &str = "PecoFence.PageDots";
/// One dot and the space beside it, and the plate's padding and height, in px at 100 %.
const DOT: i32 = 9;
const DOT_GAP: i32 = 13;
const PAD_X: i32 = 10;
const DOTS_H: i32 = 34;
/// Gap between the dots and the bottom of the monitor's work area.
const BOTTOM_GAP: i32 = 18;
/// The page on screen: white. The others: the same white, dimmed, so they read as the pages
/// beside it rather than as disabled dots.
/// Premultiplied: white at these alphas, so the colour channels carry the alpha already.
const DOT_ON: [f32; 4] = [0.97, 0.97, 0.97, 0.97];
const DOT_OFF: [f32; 4] = [0.45, 0.45, 0.45, 0.45];
/// A hairline just outside each dot, so it keeps an edge on a pale wallpaper.
const DOT_RIM: [f32; 4] = [0.0, 0.0, 0.0, 0.22];
/// A soft shadow under each dot: the dots sit on the wallpaper, not in a box.
const DOT_SHADOW: [f32; 4] = [0.0, 0.0, 0.0, 0.30];

/// The dots of one desktop page layout: created once, then shown and hidden.
pub struct PageDots {
    // The class goes last: windows are destroyed before it is unregistered.
    window: Window,
    image: LayeredImage,
    size: (i32, i32),
    shown: bool,
    _class: WindowClass,
}

impl PageDots {
    /// Creates the window hidden; `None` when Windows refuses it (a page flip still works).
    pub fn new() -> Option<Self> {
        let class = WindowClass::register(
            CLASS,
            ClassOptions {
                double_clicks: false,
                background: Some(0x00FF_FFFF),
            },
        )
        .ok()?;
        let window = window::create_click_through(&class, "page dots").ok()?;
        let (w, h) = (PAD_X * 2 + DOT, DOTS_H);
        let image = LayeredImage::new(w, h, &plate_pixels(w, h, 0, 1)).ok()?;
        Some(Self {
            window,
            image,
            size: (w, h),
            shown: false,
            _class: class,
        })
    }

    /// Shows `count` dots with number `current` (from 0) lit, centred above the work area's
    /// bottom edge on the monitor under `at`.
    pub fn show(&mut self, count: usize, current: usize, at: (i32, i32)) -> Result<()> {
        if count == 0 {
            return self.hide();
        }
        let count = count.min(16);
        let current = current.min(count - 1);
        let width = PAD_X * 2 + count as i32 * DOT + (count as i32 - 1).max(0) * DOT_GAP;
        let height = DOTS_H;
        let px = plate_pixels(width, height, current, count);
        if self.size != (width, height) {
            self.image = LayeredImage::new(width, height, &px)?;
            self.size = (width, height);
        } else {
            self.image.refill(width, height, &px);
        }
        let monitor = monitors::monitor_from_point(at.0, at.1);
        let Some(info) = monitors::query(monitor) else {
            return Ok(());
        };
        let area = info.work_area;
        let x = (area.left + area.right - width) / 2;
        let y = area.bottom - BOTTOM_GAP - height;
        self.image.present(self.window.hwnd(), x, y, 255)?;
        let _ = self.window.show_no_activate();
        self.shown = true;
        Ok(())
    }

    pub fn hide(&mut self) -> Result<()> {
        if self.shown {
            self.shown = false;
            self.window.hide();
        }
        Ok(())
    }
}

/// The dots, the one at `current` lit. Drawn at 4x and box-filtered down, so an edge is smooth
/// at any DPI; no plate behind them: they lie on the wallpaper, as the page indicator of a
/// phone or of Fences does, and a box would read as another window on the desktop.
fn plate_pixels(w: i32, h: i32, current: usize, count: usize) -> Vec<u8> {
    const SS: i32 = 4;
    let radius = DOT as f32 / 2.0;
    let cy = h as f32 / 2.0;
    let mut dot_x = Vec::with_capacity(count);
    for i in 0..count {
        dot_x.push(PAD_X as f32 + radius + i as f32 * (DOT + DOT_GAP) as f32);
    }
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let fy = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    let px = sample(fx, fy, &dot_x, current, radius, cy);
                    for c in 0..4 {
                        acc[c] += px[c];
                    }
                }
            }
            let n = (SS * SS) as f32;
            let o = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                // Premultiplied BGRA: the alpha channel scales the colour channels.
                bgra[o + c] = (acc[c] / n * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
    }
    bgra
}

/// One supersample: each dot's shadow, then its rim, then the dot itself. Premultiplied BGRA,
/// 0..1.
fn sample(fx: f32, fy: f32, dot_x: &[f32], current: usize, radius: f32, cy: f32) -> [f32; 4] {
    let mut out = [0.0; 4];
    let cover = |d: f32, r: f32| (r + 0.5 - d).clamp(0.0, 1.0);
    for dx in dot_x {
        // The shadow sits a little lower than the dot, which reads as light from above.
        let d = ((fx - dx).powi(2) + (fy - (cy + 1.2)).powi(2)).sqrt();
        let c = cover(d, radius + 1.5);
        if c > 0.0 {
            out = mix(out, DOT_SHADOW, c * 0.8);
        }
    }
    for (i, dx) in dot_x.iter().enumerate() {
        let d = ((fx - dx).powi(2) + (fy - cy).powi(2)).sqrt();
        // A hairline between `radius - 0.3` and `radius + 0.9`, fading at both ends.
        let rim = cover(d, radius + 0.9) - cover(d, radius - 0.3);
        if rim > 0.0 {
            out = mix(out, DOT_RIM, rim);
        }
        let c = cover(d, radius + 0.4);
        if c > 0.0 {
            let colour = if i == current { DOT_ON } else { DOT_OFF };
            out = mix(out, colour, c);
        }
    }
    out
}

/// `over` on top of `under`, both premultiplied.
/// `over` on top of `under`, both premultiplied, with `coverage` scaling `over` (a soft edge).
/// The colours in [`DOT_ON`] and the rest are written premultiplied, so the red, green and
/// blue channels are scaled by their own alpha here — and the result stays premultiplied, which
/// is what `LayeredImage` takes.
fn mix(under: [f32; 4], over: [f32; 4], coverage: f32) -> [f32; 4] {
    let a = over[3] * coverage;
    [
        over[0] * coverage + under[0] * (1.0 - a),
        over[1] * coverage + under[1] * (1.0 - a),
        over[2] * coverage + under[2] * (1.0 - a),
        a + under[3] * (1.0 - a),
    ]
}
