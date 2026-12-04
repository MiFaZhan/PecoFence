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
