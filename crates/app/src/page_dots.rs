//! 桌面分页: the dots that say which page the desktop is on. Drawn bottom centre of the
//! monitor under the pointer for a moment after a flip, above the fences, click-through: a
//! page turn the user can see and count, without a tray balloon in the corner.

use pecofence_platform::layered::LayeredImage;
use pecofence_platform::monitors;
use pecofence_platform::window::{self, ClassOptions, Window, WindowClass};
use windows_core::Result;

const CLASS: &str = "PecoFence.PageDots";
/// One dot, the space beside it, and the padding of the plate around them, in px at 100 %.
const DOT: i32 = 10;
const DOT_GAP: i32 = 9;
const PAD: i32 = 9;
const PLATE_H: i32 = 26;
/// Gap between the plate and the bottom of the monitor's work area.
const BOTTOM_GAP: i32 = 24;
/// Premultiplied BGRA: the plate (a dark wash), the page on screen (a bright dot), the others.
const PLATE_PX: [u8; 4] = [0x28, 0x1e, 0x16, 190];
const DOT_ON: [u8; 4] = [245, 245, 245, 245];
const DOT_OFF: [u8; 4] = [150, 150, 150, 110];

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
        let (w, h) = (PAD * 2 + DOT, PLATE_H);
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
        let width = PAD * 2 + count as i32 * DOT + (count as i32 - 1).max(0) * DOT_GAP;
        let height = PLATE_H;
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

/// The plate with `count` dots, the one at `current` lit.
fn plate_pixels(w: i32, h: i32, current: usize, count: usize) -> Vec<u8> {
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let radius = DOT as f32 / 2.0;
    let total = count as i32;
    let left = PAD + DOT / 2;
    let cy = h as f32 / 2.0;
    let mut dot_x = Vec::with_capacity(count);
    for i in 0..total {
        dot_x.push(left + i * (DOT + DOT_GAP));
    }
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            // Rounded plate: the corners of the first and last rows fall away.
            let inset = if y < 6 || y >= h - 6 { 6 } else { 0 };
            let inside_plate = x >= inset && x < w - inset;
            let mut out = if inside_plate { PLATE_PX } else { [0, 0, 0, 0] };
            for (i, cx) in dot_x.iter().enumerate() {
                let dx = fx - *cx as f32;
                let dy = fy - cy;
                let d = (dx * dx + dy * dy).sqrt();
                if d <= radius {
                    out = if i == current { DOT_ON } else { DOT_OFF };
                }
            }
            let o = ((y * w + x) * 4) as usize;
            bgra[o..o + 4].copy_from_slice(&out);
        }
    }
    bgra
}
