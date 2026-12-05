//! 桌面分页: the dots that say which page the desktop is on. Drawn bottom centre of the
//! monitor under the pointer for a moment after a flip, above the fences, click-through: a
//! page turn the user can see and count, without a tray balloon in the corner.

use pecofence_platform::layered::LayeredImage;
use pecofence_platform::monitors;
use pecofence_platform::window::{self, ClassOptions, Window, WindowClass};
use windows_core::Result;

const CLASS: &str = "PecoFence.PageDots";
/// A slot is the room one page takes: a dot, or the capsule of the page on screen. Every slot's
/// centre stays put, so turning a page changes a shape and never shifts the row.
const SLOT: i32 = 24;
/// The page on screen: a capsule. The others: a dot. Both are `PILL_H` tall.
const PILL_W: i32 = 16;
const PILL_H: i32 = 6;
/// Room above and below the shapes, for their shadow.
const PAD_Y: i32 = 6;
const PAD_X: i32 = 8;
/// Gap between the dots and the bottom of the monitor's work area.
const BOTTOM_GAP: i32 = 18;
/// Premultiplied white: the capsule of the page on screen at 98 %, the other pages' dots at
/// 60 % — the shape says which page, the brightness says it again for anyone who misses it.
const PILL_ON: [f32; 4] = [0.98, 0.98, 0.98, 0.98];
const DOT_OFF: [f32; 4] = [0.72, 0.72, 0.72, 0.72];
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
        let (w, h) = (PAD_X * 2 + SLOT, PILL_H + PAD_Y * 2);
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
        let width = PAD_X * 2 + count as i32 * SLOT;
        let height = PILL_H + PAD_Y * 2;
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

/// The row of pages, the one at `current` drawn as a capsule. Drawn at 4x and box-filtered
/// down, so an edge is smooth at any DPI; no plate behind them: they lie on the wallpaper, as
/// the page indicator of a phone or of Fences does, and a box would read as another window.
fn plate_pixels(w: i32, h: i32, current: usize, count: usize) -> Vec<u8> {
    const SS: i32 = 4;
    let cy = h as f32 / 2.0;
    let mut centres = Vec::with_capacity(count);
    for i in 0..count {
        centres.push(PAD_X as f32 + SLOT as f32 * (i as f32 + 0.5));
    }
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0f32; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let fx = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let fy = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    let px = sample(fx, fy, &centres, current, cy);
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

/// The distance from `(fx, fy)` to a capsule: a line of `half_len` either side of its centre,
/// thickened by `radius`. Zero inside it, growing outward.
fn capsule_distance(fx: f32, fy: f32, cx: f32, cy: f32, half_len: f32, radius: f32) -> f32 {
    let dx = (fx - cx).abs() - half_len;
    let dy = (fy - cy).abs();
    let outside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    outside + dx.max(dy).min(0.0) - radius
}

/// One supersample: the capsule's shadow, then every shape itself. The dots are flat — no
/// shadow, no outline — because on a pale wallpaper a dark hairline around them read as a ring
/// rather than as a dot; only the page on screen carries a shadow, so it sits above the row.
/// Premultiplied BGRA, 0..1.
fn sample(fx: f32, fy: f32, centres: &[f32], current: usize, cy: f32) -> [f32; 4] {
    let mut out = [0.0; 4];
    let cover = |d: f32| (0.5 - d).clamp(0.0, 1.0);
    let radius = PILL_H as f32 / 2.0;
    let half_len = (PILL_W - PILL_H) as f32 / 2.0;
    let shape_of = |i: usize| {
        if i == current {
            (half_len, radius)
        } else {
            (0.0, radius)
        }
    };
    if let Some(cx) = centres.get(current) {
        // A little lower than the capsule, which reads as light from above.
        let c = cover(capsule_distance(
            fx,
            fy,
            *cx,
            cy + 1.0,
            half_len,
            radius + 1.0,
        ));
        if c > 0.0 {
            out = mix(out, DOT_SHADOW, c * 0.45);
        }
    }
    for (i, cx) in centres.iter().enumerate() {
        let (half, r) = shape_of(i);
        let c = cover(capsule_distance(fx, fy, *cx, cy, half, r));
        if c > 0.0 {
            let colour = if i == current { PILL_ON } else { DOT_OFF };
            out = mix(out, colour, c);
        }
    }
    out
}

/// `over` on top of `under`, both premultiplied, with `coverage` scaling `over` (a soft edge).
/// The colours in [`PILL_ON`] and the rest are written premultiplied, so the red, green and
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
