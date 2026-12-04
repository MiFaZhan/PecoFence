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
        let pages = self.state.config.pages.clone();
        let index = |id: Option<&str>| {
            id.and_then(|id| pages.iter().position(|p| p.id.eq_ignore_ascii_case(id)))
        };
        // Backwards through the pages slides right, forwards slides left, as a carousel does.
        // A flip says which way the hand went, so the last page turning round to the first one
        // still slides the way it was dragged.
        // The page travels the way the hand went, as the icons of a fence scroll with the
        // wheel: dragging to the next page takes the old page with the hand.
        let direction: i32 = match direction_hint {
            Some(d) if d > 0 => 1,
            Some(d) if d < 0 => -1,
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
            if was == now {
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
                if now {
                    w.show(false);
                }
                moved += 1;
                continue;
            }
            if now {
                // Standing off the monitor from the flip before: bring it in from that edge.
                w.restore_geometry(away, fence.rolled_up, self.state.fence_expanded_px(&fence));
                w.glide_to(home);
            } else {
                w.glide_to(away);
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
