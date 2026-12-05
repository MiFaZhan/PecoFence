//! 桌面分页: a named set of fences the desktop shows as one page (Fences "Pages").
//!
//! A fence belongs to no page (it shows on every page), one page, or several; only the fences of
//! the current page are on screen, the others fade out as they do for another virtual desktop
//! (see [`crate::vdesk`]). The pages themselves are PecoFence's own, so unlike a Windows desktop
//! a page cannot disappear behind the app's back: a fence bound to a page that no longer exists
//! is the one case to look after (see [`shows_on`]).

use serde::{Deserialize, Serialize};

/// A page of fences, as the user named it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Page {
    /// Stable id (`uuid`): a fence keeps pointing at it when the page is renamed.
    pub id: String,
    pub name: String,
}

impl Page {
    /// A new page called `name`, with an id no other page has.
    pub fn new(name: &str) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
        }
    }
}

/// Whether a fence bound to `bound` (the pages it was given; empty: every page) shows on the
/// page `current`.
///
/// `current` is `None` when there is no current page (no page exists yet, or the file was
/// written by a version without pages): every fence shows, as Windows listing no virtual
/// desktop means one desktop. `listed` is every page that exists: a binding none of whose pages
/// exists (a fence from a snapshot taken before its page was deleted, or one whose page was
/// renamed by another program) counts as every page rather than staying hidden everywhere, and
/// with no page at all the feature is off.
pub fn shows_on(bound: &[String], current: Option<&str>, listed: &[Page]) -> bool {
    // No page at all: the feature is off.
    if listed.is_empty() {
        return true;
    }
    let Some(current) = current else {
        return true;
    };
    bound.is_empty()
        || bound.iter().any(|p| p.eq_ignore_ascii_case(current))
        || !bound.iter().any(|p| listed.iter().any(|l| l.is(p)))
}

impl Page {
    fn is(&self, id: &str) -> bool {
        self.id.eq_ignore_ascii_case(id)
    }
}

/// The page `current` and its index, `None` when there is no such page (every page is a
/// candidate then: the caller starts at the first or the last one).
pub fn position<'a>(pages: &'a [Page], current: Option<&str>) -> Option<(usize, &'a Page)> {
    let current = current?;
    pages.iter().enumerate().find(|(_, p)| p.is(current))
}

/// The page `delta` steps from `current`, **stopping at the ends**: the first page has nothing
/// before it and the last nothing after it, as the edge of a row of pages does. `None` when
/// there is no page to go to.
///
/// A `current` that names no page, and `None`, both start from the first page going forward and
/// from the last one going back, so the first press always lands on a page that exists.
pub fn step<'a>(pages: &'a [Page], current: Option<&str>, delta: isize) -> Option<&'a Page> {
    let len = pages.len();
    if len == 0 {
        return None;
    }
    let len_i = len as isize;
    let step = if delta == 0 { 1 } else { delta.signum() };
    let from = match position(pages, current) {
        Some((i, _)) => i as isize,
        None if step > 0 => -1,
        None => len_i,
    };
    let to = (from + step).clamp(0, len_i - 1);
    // Already at the end the hand is pushing against: nothing to show.
    if to == from {
        return None;
    }
    pages.get(to as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages() -> Vec<Page> {
        vec![
            Page {
                id: "a".into(),
                name: "游戏".into(),
            },
            Page {
                id: "b".into(),
                name: "工作".into(),
            },
            Page {
                id: "c".into(),
                name: "日常".into(),
            },
        ]
    }

    #[test]
    fn no_current_page_shows_everything() {
        let p = pages();
        assert!(shows_on(&[], None, &p));
        assert!(shows_on(&["a".into()], None, &p));
    }

    #[test]
    fn unbound_fence_shows_on_every_page() {
        let p = pages();
        for current in ["a", "b", "c"] {
            assert!(shows_on(&[], Some(current), &p));
        }
    }

    #[test]
    fn bound_fence_shows_on_its_pages_only() {
        let p = pages();
        assert!(shows_on(&["b".into()], Some("b"), &p));
        assert!(!shows_on(&["b".into()], Some("a"), &p));
        assert!(shows_on(&["a".into(), "c".into()], Some("c"), &p));
    }

    #[test]
    fn id_case_is_ignored() {
        let p = pages();
        assert!(shows_on(&["B".into()], Some("b"), &p));
    }

    #[test]
    fn a_fence_whose_page_is_gone_shows_everywhere() {
        let p = pages();
        // The page was deleted (or the fence came from a snapshot): do not hide it everywhere.
        assert!(shows_on(&["deleted".into()], Some("a"), &p));
        // A page that still exists is still honoured next to the gone one.
        assert!(shows_on(&["deleted".into(), "b".into()], Some("b"), &p));
        assert!(!shows_on(&["deleted".into(), "b".into()], Some("a"), &p));
    }

    #[test]
    fn a_fence_whose_page_is_gone_shows_when_there_is_no_page_at_all() {
        assert!(shows_on(&["deleted".into()], Some("a"), &[]));
    }

    #[test]
    fn step_moves_one_page_and_stops_at_the_ends() {
        let p = pages();
        assert_eq!(
            step(&p, Some("a"), 1).map(|p| p.name.as_str()),
            Some("工作")
        );
        assert_eq!(
            step(&p, Some("b"), -1).map(|p| p.name.as_str()),
            Some("游戏")
        );
        // 到头就停住：最后一页再往后、第一页再往前都没有页。
        assert_eq!(step(&p, Some("c"), 1).map(|p| p.name.as_str()), None);
        assert_eq!(step(&p, Some("a"), -1).map(|p| p.name.as_str()), None);
    }

    #[test]
    fn step_starts_at_a_page_that_exists() {
        let p = pages();
        assert_eq!(step(&p, None, 1).map(|p| p.name.as_str()), Some("游戏"));
        assert_eq!(step(&p, None, -1).map(|p| p.name.as_str()), Some("日常"));
        assert_eq!(
            step(&p, Some("gone"), 1).map(|p| p.name.as_str()),
            Some("游戏")
        );
        assert_eq!(step(&[], Some("a"), 1).map(|p| p.name.as_str()), None);
    }

    #[test]
    fn step_never_stays_on_the_same_page() {
        let p = pages();
        assert_eq!(
            step(&p, Some("a"), 0).map(|p| p.name.as_str()),
            Some("工作")
        );
        assert_eq!(
            step(&p, Some("a"), 3).map(|p| p.name.as_str()),
            Some("工作")
        );
    }
}

#[cfg(test)]
mod page_id_tests {
    use super::*;

    fn pages() -> Vec<Page> {
        vec![Page::new("工作"), Page::new("游戏")]
    }

    /// 桌面分页: a loose icon belongs to the page it was let go on, and shows only there.
    #[test]
    fn a_loose_icon_shows_on_its_own_page() {
        let listed = pages();
        let work = listed[0].id.clone();
        let game = listed[1].id.clone();
        assert!(shows_on(&[work.clone()], Some(&work), &listed));
        assert!(!shows_on(&[work.clone()], Some(&game), &listed));
        // An icon with no page (the Windows desktop's own) shows everywhere.
        assert!(shows_on(&[], Some(&game), &listed));
        // A page that was deleted does not take its icons with it.
        assert!(shows_on(&["gone".into()], Some(&game), &listed));
    }
}
