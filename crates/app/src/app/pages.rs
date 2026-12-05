//! 桌面分页: which page of fences the desktop shows (Fences "Pages").
//!
//! A page is a named set of fences; switching pages hides the windows of the other ones and
//! shows the new page's, with the same fade a virtual desktop change uses. The predicate itself
//! lives in [`pecofence_core::page`], and every place that asks "is this window on screen now"
//! goes through `App::visible_here` (`AppState::visible_here`).

use super::App;
use pecofence_core::FenceId;

impl App {
    /// Put the page `page` on screen (`None`: no page, so every fence shows again) and fade the
    /// fences of the other pages out. False when there is no such page.
    pub(super) fn switch_page(
        &mut self,
        page: Option<&str>,
        direction: Option<isize>,
        reason: &'static str,
    ) -> bool {
        let before = self.state.config.current_page.clone();
        if !self.state.switch_page(page) {
            tracing::warn!(?page, reason, "desktop page switch: no such page");
            return false;
        }
        let after = self.state.config.current_page.clone();
        tracing::info!(?before, ?after, reason, "desktop page switched");
        self.slide_pages(before.as_deref(), after.as_deref(), direction, reason);
        self.apply_desktop_visibility(reason);
        self.show_page_dots();
        self.push_settings_state();
        // No balloon: the fences coming and going are the feedback. A notification on every
        // turn made the desktop noisier than the pages themselves.
        true
    }

    /// Put the page `delta` steps from the current one on screen, wrapping around (`-1` and
    /// `+1` are the flip hotkeys). False when there is no page to go to.
    pub(super) fn step_page(&mut self, delta: isize, reason: &'static str) -> bool {
        if !self.state.pages_active() {
            return false;
        }
        let next = pecofence_core::page::step(
            &self.state.config.pages,
            self.state.config.current_page.as_deref(),
            delta,
        )
        .map(|p| p.id.clone());
        match next {
            Some(id) => self.switch_page(Some(&id), Some(delta), reason),
            None => false,
        }
    }
}

impl App {
    /// Every page, and the one on screen (`pages.list`).
    pub(super) fn pages_dto(&self) -> pecofence_ipc::PagesDto {
        let current = self.state.config.current_page.clone();
        let pages = self
            .state
            .config
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| pecofence_ipc::PageDto {
                id: p.id.clone(),
                number: i + 1,
                name: p.name.clone(),
                fence_count: self
                    .state
                    .fences()
                    .iter()
                    .filter(|f| f.pages.iter().any(|q| q.eq_ignore_ascii_case(&p.id)))
                    .count(),
                current: current
                    .as_deref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&p.id)),
            })
            .collect();
        pecofence_ipc::PagesDto { pages, current }
    }

    /// A page from what a person types: an id, its name, a part of the name when only one page
    /// has it, or its number from `pages.list`.
    pub(super) fn resolve_page_spec(&self, spec: &str) -> Result<String, String> {
        let pages = &self.state.config.pages;
        let spec = spec.trim();
        if spec.is_empty() {
            return Err("no page named".into());
        }
        if let Some(p) = pages.iter().find(|p| p.id.eq_ignore_ascii_case(spec)) {
            return Ok(p.id.clone());
        }
        if let Some(p) = pages.iter().find(|p| p.name.eq_ignore_ascii_case(spec)) {
            return Ok(p.id.clone());
        }
        let needle = spec.to_lowercase();
        let mut named: Vec<&pecofence_core::page::Page> = pages
            .iter()
            .filter(|p| p.name.to_lowercase().contains(&needle))
            .collect();
        named.dedup_by(|a, b| a.id == b.id);
        match named.len() {
            1 => return Ok(named[0].id.clone()),
            0 => {}
            _ => {
                let names: Vec<&str> = named.iter().map(|p| p.name.as_str()).collect();
                return Err(format!(
                    "more than one page is named {spec:?}: {}",
                    names.join(", ")
                ));
            }
        }
        if let Ok(n) = spec.parse::<usize>()
            && n >= 1
            && let Some(p) = pages.get(n - 1)
        {
            return Ok(p.id.clone());
        }
        Err(format!("no page {spec:?}"))
    }
}

impl App {
    /// The pages the window of `fence` shows on (`[]`: every page), and the fences of the pages
    /// that just left the screen fade out.
    pub(super) fn set_fence_pages(
        &mut self,
        fence: FenceId,
        pages: Vec<String>,
        reason: &'static str,
    ) -> bool {
        let before = self.state.fence(fence).map(|f| f.pages.clone());
        if before.as_ref() == Some(&pages) {
            return false;
        }
        self.state.set_fence_pages(fence, pages.clone());
        tracing::info!(%fence, ?pages, reason, "fence pages set");
        self.apply_desktop_visibility(reason);
        self.push_settings_state();
        true
    }
}

impl App {
    /// Registers / drops the 桌面分页 shortcuts to match the settings (`pages.prevHotkey` and
    /// `pages.nextHotkey`). A combination another program holds is reported once and tried again
    /// at the next sync, as 「临时显示 Windows 桌面」 does.
    pub(super) fn sync_page_hotkeys(&mut self) {
        // The settings page is recording a shortcut: `resume_hotkeys` syncs once it ends.
        if self.hotkeys_paused {
            return;
        }
        let want = [
            (
                super::HOTKEY_PAGE_PREV,
                self.state.config.settings.pages_prev_hotkey(),
                "previous page",
            ),
            (
                super::HOTKEY_PAGE_NEXT,
                self.state.config.settings.pages_next_hotkey(),
                "next page",
            ),
        ];
        let hwnd = self.control.hwnd();
        for (id, desired, label) in want {
            let have = self.page_hotkeys.get(&id).copied();
            if have == desired {
                continue;
            }
            if have.is_some() {
                pecofence_platform::hotkey::unregister(hwnd, id);
                self.page_hotkeys.remove(&id);
            }
            let Some(h) = desired else { continue };
            if pecofence_platform::hotkey::register(
                hwnd,
                id,
                h.mods | pecofence_platform::hotkey::mods::NOREPEAT,
                h.vk,
            ) {
                self.page_hotkeys.insert(id, h);
                tracing::info!(hotkey = %h, label, "desktop page hotkey registered");
            } else {
                tracing::warn!(hotkey = %h, label, "desktop page hotkey taken");
            }
        }
    }
}

impl App {
    /// 桌面分页: the wheel turned, or the wheel was pressed, on the bare desktop. One flip per
    /// [`PAGE_GESTURE_GAP`]: a free-spinning mouse sends many reports for one flick, and the
    /// fences take a quarter of a second to come and go.
    pub(super) fn page_gesture(&mut self, delta: isize) {
        if !self.state.pages_active() || !self.state.config.settings.pages_wheel {
            return;
        }
        let now = std::time::Instant::now();
        if let Some(last) = self.last_page_gesture
            && now.duration_since(last) < PAGE_GESTURE_GAP
        {
            return;
        }
        if self.state.config.pages.is_empty() {
            return;
        }
        self.last_page_gesture = Some(now);
        tracing::info!(delta, "desktop page flipped from the desktop");
        self.step_page(delta, "hotkey");
    }
}

/// The least time between two flips of the desktop's wheel ([`App::page_gesture`]).
const PAGE_GESTURE_GAP: std::time::Duration = std::time::Duration::from_millis(300);

impl App {
    /// 桌面分页: slide the whole page sideways, as Fences does — the fences of the page left
    /// behind travel off the monitor and the ones of the page coming back travel in, both
    /// kept, not hidden. `from` / `to` are page ids (`None`: no page).
    ///
    /// The windows are only moved: their saved geometry is untouched, so a later relayout
    /// (a display change, a restore) puts them back without the page asking for it — and the
    /// next flip out of that page moves them again from where they stand.
    pub(super) fn slide_pages(
        &mut self,
        from: Option<&str>,
        to: Option<&str>,
        direction_hint: Option<isize>,
        reason: &'static str,
    ) {
        if !self.state.config.settings.pages_enabled {
            return;
        }
        let pages = self.state.config.pages.clone();
        let index = |id: Option<&str>| {
            id.and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(id)))
        };
        // A carousel: the page leaving goes on the way the hand pushed it, and the page coming
        // in arrives from behind the hand. `out` is the leaving page's direction; the arriving
        // one starts at `-out` and both travel the same way, so they are never seen crossing.
        // Next page (`hint > 0`) means the hand went left, so the old page leaves left.
        let out: i32 = match direction_hint {
            Some(d) if d > 0 => -1,
            Some(d) if d < 0 => 1,
            _ => match (index(from), index(to)) {
                (Some(a), Some(b)) if b != a => {
                    if b > a {
                        -1
                    } else {
                        1
                    }
                }
                _ => return,
            },
        };
        let direction = out;
        let on = |pages_of: &[String], page: Option<&str>| match page {
            None => true,
            Some(page) => {
                pages_of.is_empty() || pages_of.iter().any(|p| p.eq_ignore_ascii_case(page))
            }
        };
        let gap = self.state.config.settings.snapping.gap_px;
        let mut moved = 0usize;
        let mut travel = 0i32;
        for fence in self.state.host_fences() {
            let was = on(&fence.pages, from);
            let now = on(&fence.pages, to);
            // A fence on both pages stays where it is. A fence on neither is only moved if it
            // is standing on the monitor: one made or bound while another page was showing was
            // never put away, and would otherwise stay on every page.
            if was && now {
                continue;
            }
            let Some(w) = self.fences.get(&fence.id) else {
                continue;
            };
            if !was && !now && !on_screen_now(w) {
                continue;
            }
            let px = self.state.fence_px_rect(&fence);
            let home = pecofence_platform::RECT {
                left: px.left,
                top: px.top,
                right: px.right,
                bottom: px.bottom,
            };
            // Far enough that the whole page leaves the monitor: the monitor's own width plus
            // the fence's, so a fence at either edge is off screen too (moving a fence by its
            // own width left it standing in the middle of a wide monitor).
            let width = page_travel_px(&home, gap);
            let away = pecofence_platform::RECT {
                left: home.left + direction * width,
                top: home.top,
                right: home.right + direction * width,
                bottom: home.bottom,
            };
            travel = width;
            // 像桌面一样排列 lays its own window out (the loose icons), and a glide is
            // refused for it: it hides and shows with the page instead, so the icons of the
            // desktop are part of the page like everything else.
            if w.is_desktop_arranged() {
                if !w.set_off_desktop(!now) {
                    continue;
                }
                // 快速隐藏: the double-click puts every fence away, the icons of 「桌面」 too.
                // Showing it here brought the whole icon layer back on every turn.
                let held = self
                    .anchor
                    .borrow()
                    .as_ref()
                    .is_some_and(|a| a.quick_hides(w.hwnd(), self.windows_desktop));
                if now && !held {
                    w.show(false);
                }
                moved += 1;
                continue;
            }
            // A fence that is not on the page on screen is also marked off this desktop: the
            // anchor shows any fence it finds hidden unless it is in that set, so a slide to
            // the side of the monitor alone came back on the next re-anchor.
            w.mark_off_desktop(!now);
            if now {
                // 快速隐藏: a turn only moves the page; whether its fences are seen is the
                // double-click's business. Sliding a hidden one in showed it anyway.
                let held = self
                    .anchor
                    .borrow()
                    .as_ref()
                    .is_some_and(|a| a.quick_hides(w.hwnd(), self.windows_desktop));
                if held {
                    // Where its page has it, so the next double-click shows it in the right
                    // place — without being seen meanwhile. No `set_off_desktop`: that registers
                    // the window with the anchor as "away for another reason" and a later
                    // 显示 would skip it. 快速隐藏 has its own way of showing them again.
                    w.settle_for_drag();
                    w.place_now(home);
                    moved += 1;
                    continue;
                }
                // Dragged in, it stands near its place and glides home from there. Parked off
                // the monitor, it first goes to the edge it should come in from — the side the
                // hand did not go — and only then travels in, so both pages move the same way.
                let near = w.rect();
                let on_screen = near.left < home.right && near.right > home.left;
                if !on_screen {
                    let entry = pecofence_platform::RECT {
                        left: home.left - out * width,
                        top: home.top,
                        right: home.right - out * width,
                        bottom: home.bottom,
                    };
                    w.restore_geometry(
                        entry,
                        fence.rolled_up,
                        self.state.fence_expanded_px(&fence),
                    );
                }
                if !w.glide_to(home) {
                    w.restore_geometry(home, fence.rolled_up, self.state.fence_expanded_px(&fence));
                }
            } else {
                // The glide is refused for a window the system already has hidden, for one
                // whose size changes, and with animations off — and a refused glide leaves the
                // window exactly where it was, which is on screen. Put it there outright then.
                if !w.glide_to(away) {
                    w.place_now(away);
                }
            }
            moved += 1;
        }
        if moved > 0 {
            self.page_slide_until =
                Some(std::time::Instant::now() + std::time::Duration::from_millis(600));
        }
        tracing::info!(
            moved,
            direction,
            travel,
            reason,
            "desktop pages slide (travel px per fence)"
        );
    }
}

impl App {
    /// 桌面分页: the dots of the page on screen, at the bottom of the monitor under the
    /// pointer, for a moment. Called after each flip.
    pub(super) fn show_page_dots(&mut self) {
        if !self.state.pages_active() || !self.state.config.settings.pages_dots {
            self.hide_page_dots();
            return;
        }
        let pages = self.state.config.pages.clone();
        if pages.len() < 2 {
            self.hide_page_dots();
            return;
        }
        let Some(current) = self
            .state
            .config
            .current_page
            .as_deref()
            .and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(id)))
        else {
            self.hide_page_dots();
            return;
        };
        if self.page_dots.is_none() {
            self.page_dots = crate::page_dots::PageDots::new();
        }
        let at = pecofence_platform::window::cursor_pos();
        if let Some(dots) = self.page_dots.as_mut()
            && let Err(e) = dots.show(pages.len(), current, (at.x, at.y))
        {
            tracing::warn!(error = %e, "page dots not shown");
            return;
        }
        pecofence_platform::window::set_timer(self.control.hwnd(), super::TIMER_PAGE_DOTS, 1400);
    }

    /// 桌面分页: the dots go away (the timer, or a flip with no page to show).
    pub(super) fn hide_page_dots(&mut self) {
        if let Some(dots) = self.page_dots.as_mut()
            && let Err(e) = dots.hide()
        {
            tracing::debug!(error = %e, "page dots not hidden");
        }
    }
}

impl App {
    /// 桌面分页: at start-up, the fences of the pages that are not on screen stand off the
    /// monitor, where a slide would have left them, without an animation.
    pub(super) fn place_pages_at_start(&mut self) {
        if !self.state.pages_active() {
            return;
        }
        let pages = self.state.config.pages.clone();
        let current = self.state.config.current_page.clone();
        if pages.len() < 2 || current.is_none() {
            return;
        }
        let gap = self.state.config.settings.snapping.gap_px;
        let mut placed = 0usize;
        for fence in self.state.host_fences() {
            let shows = fence.pages.is_empty()
                || current
                    .as_deref()
                    .is_some_and(|c| fence.pages.iter().any(|p| p.eq_ignore_ascii_case(c)));
            if shows {
                continue;
            }
            let Some(w) = self.fences.get(&fence.id) else {
                continue;
            };
            let px = self.state.fence_px_rect(&fence);
            let home = pecofence_platform::RECT {
                left: px.left,
                top: px.top,
                right: px.right,
                bottom: px.bottom,
            };
            let width = page_travel_px(&home, gap);
            let away = pecofence_platform::RECT {
                left: home.left + width,
                top: home.top,
                right: home.right + width,
                bottom: home.bottom,
            };
            w.restore_geometry(away, fence.rolled_up, self.state.fence_expanded_px(&fence));
            placed += 1;
        }
        if placed > 0 {
            self.page_slide_until =
                Some(std::time::Instant::now() + std::time::Duration::from_millis(900));
            tracing::info!(placed, "fences of other pages placed off the monitor");
        }
    }
}

/// 桌面分页: how far a fence travels for a page turn, in the pixels of the monitor it stands
/// on. A fence at the left edge of a 2560 px monitor needs 2560 + its own width to clear the
/// right edge, and the other way round: the travel is the monitor's width plus the fence's,
/// so no fence of the page is left standing on screen whatever its place. Never a fixed
/// number: every monitor, every DPI, and every fence width gets its own.
/// Whether the window stands where it can be seen: its rect meets the monitor it is on.
fn on_screen_now(w: &crate::fence_window::FenceWindow) -> bool {
    let r = w.rect();
    let monitor = pecofence_platform::monitors::monitor_from_point(
        (r.left + r.right) / 2,
        (r.top + r.bottom) / 2,
    );
    pecofence_platform::monitors::query(monitor)
        .is_some_and(|m| r.left < m.bounds.right && r.right > m.bounds.left)
}

fn page_travel_px(home: &pecofence_platform::RECT, gap: i32) -> i32 {
    let cx = (home.left + home.right) / 2;
    let cy = (home.top + home.bottom) / 2;
    let monitor = pecofence_platform::monitors::monitor_from_point(cx, cy);
    let screen = pecofence_platform::monitors::query(monitor)
        .map(|m| m.bounds.right - m.bounds.left)
        .unwrap_or(home.right - home.left);
    let own = home.right - home.left;
    screen + own + gap
}

/// 桌面分页: the hand is down, and how far it has gone sideways.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PageDrag {
    /// How far the hand has travelled from where the wheel went down, in px.
    pub dx: i32,
    /// How far a page has to travel to be off screen, in px.
    pub travel: i32,
}

/// 桌面分页: how far the hand must travel before the pages start to follow it (below this a
/// press is a press), and how much of a whole page it must cover to turn the page when let go.
/// A fraction, not a fixed number of pixels: on a 2560 px monitor a turn takes most of a
/// swipe, on a small one the same gesture.
const PAGE_DRAG_SLOP_PX: i32 = 16;
const PAGE_DRAG_COMMIT_PERCENT: i32 = 22;
const PAGE_DRAG_COMMIT_MIN_PX: i32 = 160;

impl App {
    /// 桌面分页: a press of the wheel on the desktop or on a fence. The pages that are not on
    /// screen are brought to the edge they will slide in from, so the drag can show them.
    pub(super) fn page_drag_start(&mut self) {
        if !self.state.pages_active() || !self.state.config.settings.pages_drag {
            return;
        }
        // How far a page has to travel here: the widest fence on screen decides, so the
        // commit threshold below is a share of a real swipe and not of a guessed number.
        let gap = self.state.config.settings.snapping.gap_px;
        let current = self.state.config.current_page.clone();
        let travel = self
            .state
            .host_fences()
            .iter()
            .filter(|f| {
                f.pages.is_empty()
                    || current
                        .as_deref()
                        .is_some_and(|c| f.pages.iter().any(|p| p.eq_ignore_ascii_case(c)))
            })
            .map(|f| {
                let px = self.state.fence_px_rect(f);
                let home = pecofence_platform::RECT {
                    left: px.left,
                    top: px.top,
                    right: px.right,
                    bottom: px.bottom,
                };
                page_travel_px(&home, gap)
            })
            .max()
            .unwrap_or(0);
        tracing::info!(travel, "page drag started");
        self.page_drag = Some(PageDrag { dx: 0, travel });
    }

    /// 桌面分页: the hand moved `dx` px. The page follows it: every fence that shows on the
    /// page on screen and every fence of the page next to it moves by `dx`, so the two pages
    /// are seen side by side while the hand is down, as Fences does.
    /// 桌面分页: the hand moved `dx` px. The place goes into the shared slot both entries write
    /// and the frames read (`apply_page_drag`), so ten reports inside one frame are one move.
    pub(super) fn page_drag(&mut self, dx: i32) {
        self.ctx.behavior.page_drag_dx.set(Some(dx));
        if let Some(drag) = self.page_drag.as_mut() {
            drag.dx = dx;
        }
        self.ctx.frames.request();
    }

    /// Inside a frame: move the page to the hand's latest place, once. The slot is emptied
    /// every frame, so ten reports inside one frame are one move.
    pub(super) fn apply_page_drag(&mut self) {
        let Some(dx) = self.ctx.behavior.page_drag_dx.take() else {
            return;
        };
        let Some(drag) = self.page_drag.as_mut() else {
            return;
        };
        drag.dx = dx;
        let dx = drag.dx;
        let travel = drag.travel;
        if dx.abs() < PAGE_DRAG_SLOP_PX {
            return;
        }
        let Some(next) = self.neighbour_page(dx) else {
            return;
        };
        self.place_drag_pair(dx, travel, &next);
    }

    /// 桌面分页: the hand let go. Far enough turns the page; a press without a drag turns to
    /// the next one; otherwise everything goes back where it was.
    pub(super) fn page_drag_end(&mut self, dx: i32) {
        let Some(drag) = self.page_drag.take() else {
            return;
        };
        // A place still owed by the frame must not be drawn after the release: the pages would
        // jump back to the drag for one frame and then settle.
        self.ctx.behavior.page_drag_dx.set(None);
        // A turn takes a real swipe: a short drag peeks at the next page and goes back.
        let commit = if drag.travel > 0 {
            (drag.travel * PAGE_DRAG_COMMIT_PERCENT / 100).max(PAGE_DRAG_COMMIT_MIN_PX)
        } else {
            PAGE_DRAG_COMMIT_MIN_PX
        };
        // The release carries the pointer's real place: a last move just under the threshold
        // followed by a release just over it would be read as a cancel, and a drag that went
        // far and came back would be read from where it started.
        let released = if dx != 0 { dx } else { drag.dx };
        let committed = released.abs() >= commit;
        tracing::info!(
            dx = released,
            last_move = drag.dx,
            commit,
            committed,
            travel = drag.travel,
            "page drag released"
        );
        let delta: isize = if committed {
            if released < 0 { 1 } else { -1 }
        } else if released.abs() < PAGE_DRAG_SLOP_PX {
            // A press of the wheel: the next page, as before.
            1
        } else {
            0
        };
        if delta == 0 {
            // Not far enough: the page that peeped in goes back out on the side it came from,
            // at once, and the one on screen comes home.
            self.restore_pages_after_drag(released);
            return;
        }
        self.step_page(delta, "drag");
    }

    /// 桌面分页: the page `dx` px of drag would bring in — the one before for a drag to the
    /// right, the one after for a drag to the left. `None` at the ends: no wrap-around.
    fn neighbour_page(&self, dx: i32) -> Option<String> {
        let pages = &self.state.config.pages;
        let current = self
            .state
            .config
            .current_page
            .as_deref()
            .and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(id)))?;
        let index = if dx < 0 {
            current.checked_add(1)?
        } else {
            current.checked_sub(1)?
        };
        pages.get(index).map(|p| p.id.clone())
    }

    /// 桌面分页: put the page on screen and its neighbour `dx` px apart, the neighbour on the
    /// side the hand came from.
    fn place_drag_pair(&mut self, dx: i32, travel: i32, neighbour: &str) {
        let _ = travel;
        let current = self.state.config.current_page.clone();
        let gap = self.state.config.settings.snapping.gap_px;
        let mut moved = 0usize;
        for fence in self.state.host_fences() {
            let Some(w) = self.fences.get(&fence.id) else {
                continue;
            };
            let here = fence.pages.is_empty()
                || current
                    .as_deref()
                    .is_some_and(|c| fence.pages.iter().any(|p| p.eq_ignore_ascii_case(c)));
            let next = fence.pages.is_empty()
                || fence
                    .pages
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(neighbour));
            if !here && !next {
                continue;
            }
            if w.is_desktop_arranged() {
                continue;
            }
            let px = self.state.fence_px_rect(&fence);
            let home = pecofence_platform::RECT {
                left: px.left,
                top: px.top,
                right: px.right,
                bottom: px.bottom,
            };
            // A fence on both pages stays where it is: it is on screen before and after, so
            // moving it with the hand would leave it off its place once the page lands.
            if here && next {
                continue;
            }
            let width = page_travel_px(&home, gap);
            // A carousel: both pages travel the way the hand went. The page on screen follows
            // the hand (`dx`), and the one coming in waits off the far edge, so dragging left
            // brings it in from the right — `-sign(dx) * W`, which with `+ dx` is `W - |dx|`
            // for a left drag. Putting it on the hand's own side (the old `sign(dx) * W`)
            // stacked it behind the page being pushed and made it fly across on release.
            let shift = if here { dx } else { -dx.signum() * width + dx };
            let to = pecofence_platform::RECT {
                left: home.left + shift,
                top: home.top,
                right: home.right + shift,
                bottom: home.bottom,
            };
            // No glide: the hand is the clock. A glide still running (a bounce caught again)
            // is ended first, or it pulls the window back a frame later.
            w.settle_for_drag();
            // Inside a frame the move joins the frame's batch, so every fence and its shadow
            // land in the same composed frame instead of each SetWindowPos reaching the screen
            // on its own.
            let pos = pecofence_platform::window::WindowPos {
                hwnd: w.hwnd(),
                x: to.left,
                y: to.top,
                size: None,
            };
            if !self.ctx.behavior.defer_position(pos) {
                w.place_now(to);
            }
            moved += 1;
        }
        if moved > 0 {
            self.page_slide_until =
                Some(std::time::Instant::now() + std::time::Duration::from_millis(600));
        }
        // What the windows really have: a drag is only visible if these moved.
        let live: Vec<(String, i32)> = self
            .fences
            .iter()
            .filter(|(_, w)| !w.is_desktop_arranged())
            .filter_map(|(id, w)| Some((format!("{id:.8}"), w.rect().left)))
            .collect();
        tracing::info!(dx, moved, ?live, "page drag placed the pair");
    }

    /// 桌面分页: a drag that did not turn the page: every fence glides back to its saved place,
    /// so a short drag shows the peek and then settles instead of jumping.
    fn restore_pages_after_drag(&mut self, dx: i32) {
        let gap = self.state.config.settings.snapping.gap_px;
        let current = self.state.config.current_page.clone();
        let pages = self.state.config.pages.clone();
        // Only the two pages the hand actually moved: the page on screen and its neighbour.
        // Every other page was already parked off the monitor and must not be touched — a
        // second monitor beside this one would show it moving.
        let neighbour = self.neighbour_page(dx);
        for fence in self.state.host_fences() {
            let Some(w) = self.fences.get(&fence.id) else {
                continue;
            };
            if w.is_desktop_arranged() {
                continue;
            }
            let px = self.state.fence_px_rect(&fence);
            let home = pecofence_platform::RECT {
                left: px.left,
                top: px.top,
                right: px.right,
                bottom: px.bottom,
            };
            let width = page_travel_px(&home, gap);
            let shows = fence.pages.is_empty()
                || current
                    .as_deref()
                    .is_some_and(|c| fence.pages.iter().any(|p| p.eq_ignore_ascii_case(c)));
            let known = fence
                .pages
                .iter()
                .any(|p| pages.iter().any(|q| q.id.eq_ignore_ascii_case(p)));
            let previewed = neighbour
                .as_deref()
                .is_some_and(|n| fence.pages.iter().any(|p| p.eq_ignore_ascii_case(n)));
            // A fence on some third page never moved with the hand: leave it where it stands.
            if !shows && !previewed {
                continue;
            }
            // Both go at once, in one frame: the neighbour off the monitor and the page on
            // screen home. A glide on this page alone left it sliding while the other had
            // already vanished, which read as the page moving by itself.
            let target = if shows || !known {
                home
            } else {
                // Back to the far edge it came in from — the same place the drag put it
                // (`place_drag_pair`): the side opposite the hand. Sending it to the hand's own
                // side moved it across the whole screen, which is the ghost that flashed.
                let side = if dx < 0 { width } else { -width };
                pecofence_platform::RECT {
                    left: home.left + side,
                    top: home.top,
                    right: home.right + side,
                    bottom: home.bottom,
                }
            };
            // One batch, as the drag itself moves them: every window lands in the same composed
            // frame, so no window is seen travelling across the screen. Any glide still running
            // ends first.
            w.settle_for_drag();
            let pos = pecofence_platform::window::WindowPos {
                hwnd: w.hwnd(),
                x: target.left,
                y: target.top,
                size: None,
            };
            if !self.ctx.behavior.defer_position(pos) {
                w.place_now(target);
            }
        }
        self.page_slide_until =
            Some(std::time::Instant::now() + std::time::Duration::from_millis(600));
    }
}

impl App {
    /// `pages` of the settings state: the pages, the one on screen, and the shortcuts.
    pub(super) fn pages_settings_json(&self) -> serde_json::Value {
        let current = self.state.config.current_page.clone();
        let pages: Vec<serde_json::Value> = self
            .state
            .config
            .pages
            .iter()
            .map(|p| {
                serde_json::json!({
                    "id": p.id,
                    "name": p.name,
                    "current": current
                        .as_deref()
                        .is_some_and(|c| c.eq_ignore_ascii_case(&p.id)),
                    "fenceCount": self
                        .state
                        .fences()
                        .iter()
                        .filter(|f| f.pages.iter().any(|q| q.eq_ignore_ascii_case(&p.id)))
                        .count(),
                })
            })
            .collect();
        let hotkey = |h: Option<pecofence_core::hotkey::Hotkey>| {
            h.map(|h| serde_json::json!({ "text": h.to_string() }))
                .unwrap_or(serde_json::Value::Null)
        };
        serde_json::json!({
            "pages": pages,
            "current": current,
            "prevHotkey": hotkey(self.state.config.settings.pages_prev_hotkey()),
            "nextHotkey": hotkey(self.state.config.settings.pages_next_hotkey()),
        })
    }

    /// The settings page asked for a new page (`pageAdd`).
    pub(super) fn settings_add_page(&mut self, name: &str) {
        let name = if name.trim().is_empty() {
            pecofence_core::i18n::format(
                "页 {0}",
                &[(self.state.config.pages.len() + 1).to_string()],
            )
        } else {
            name.to_string()
        };
        match self.state.add_page(&name) {
            Some(page) => {
                if self.state.config.pages.len() == 1 {
                    self.state.switch_page(Some(&page.id));
                }
                tracing::info!(page = %page.id, name = %page.name, "settings: page created");
                self.apply_desktop_visibility("page created");
                self.schedule_save();
            }
            None => tracing::warn!(name, "settings: page not created"),
        }
        self.push_settings_state();
    }

    /// The settings page switched to a page (`pageSwitch`).
    pub(super) fn settings_switch_page(&mut self, id: &str) {
        self.switch_page(Some(id), None, "settings");
    }

    /// The settings page deleted a page (`pageDelete`).
    pub(super) fn settings_delete_page(&mut self, id: &str) {
        if self.state.delete_page(id).is_some() {
            tracing::info!(page = %id, "settings: page deleted");
            self.apply_desktop_visibility("page deleted");
            self.schedule_save();
        }
        self.push_settings_state();
    }

    /// The settings page renamed a page (`pageRename`).
    pub(super) fn settings_rename_page(&mut self, id: &str, name: &str) {
        if self.state.rename_page(id, name) {
            self.schedule_save();
        }
        self.push_settings_state();
    }
}

impl App {
    /// The settings page recorded a shortcut for `which` ("prev" or "next"), or cleared it.
    pub(super) fn set_pages_hotkey_from_page(
        &mut self,
        which: &str,
        hotkey: Option<pecofence_core::hotkey::Hotkey>,
    ) {
        let text = hotkey.map(|h| h.to_string());
        if which == "prev" {
            self.state.config.settings.pages_prev_hotkey = text;
        } else {
            self.state.config.settings.pages_next_hotkey = text;
        }
        self.state.mark_dirty();
        self.sync_page_hotkeys();
        self.push_settings_state();
        tracing::info!(which, ?hotkey, "settings: page hotkey set");
    }
}
