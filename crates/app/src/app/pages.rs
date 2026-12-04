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
    pub(super) fn switch_page(&mut self, page: Option<&str>, reason: &'static str) -> bool {
        let before = self.state.config.current_page.clone();
        if !self.state.switch_page(page) {
            tracing::warn!(?page, reason, "desktop page switch: no such page");
            return false;
        }
        let after = self.state.config.current_page.clone();
        tracing::info!(?before, ?after, reason, "desktop page switched");
        self.apply_desktop_visibility(reason);
        self.push_settings_state();
        // The fences simply change: say which page came up, so a flip with the hotkey is not a
        // guess. The CLI gets the answer in its reply instead.
        if reason == "hotkey"
            && let Some(page) = after.as_deref().and_then(|id| {
                self.state
                    .config
                    .pages
                    .iter()
                    .find(|p| p.id.eq_ignore_ascii_case(id))
            })
            && let Some(t) = &self.tray
        {
            let total = self.state.config.pages.len();
            let number = self
                .state
                .config
                .pages
                .iter()
                .position(|p| p.id == page.id)
                .map(|i| i + 1)
                .unwrap_or(0);
            t.show_info(
                "PecoFence",
                &format!("{} · {number}/{total}", page.name),
                false,
            );
        }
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
            Some(id) => self.switch_page(Some(&id), reason),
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
