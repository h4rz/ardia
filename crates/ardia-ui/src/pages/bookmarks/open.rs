use crate::omnibox::is_bookmarklet;
use std::collections::HashSet;
use std::sync::Arc;

use ardia_state::bookmarks::BookmarkContainer;
use ardia_state::splits::SplitSide;
use ardia_state::windows::WindowKind;
use ardia_state::{
    Action, BookmarkId, BrowserState, ContainerId, NewTab, ProfileId, TabId, WindowId,
};

use super::edits::Link;
use crate::host::UiHost;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenMode {
    Current,
    Background,
    Foreground,
    Window,
    Incognito,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenAll {
    Tabs,
    Window,
    Incognito,
}

fn window_facts(state: &BrowserState, window: &WindowId) -> (bool, Option<ProfileId>) {
    let shown = state.window(window.as_str());
    let private =
        shown.is_some_and(|w| w.kind == WindowKind::Incognito || w.profile_id.is_incognito());
    (private, shown.map(|w| w.profile_id.clone()))
}

fn container_for(state: &BrowserState, window: &WindowId, id: &BookmarkId) -> Option<ContainerId> {
    let shown = state.window(window.as_str())?;
    if shown.kind == WindowKind::Incognito || shown.profile_id.is_incognito() {
        return None;
    }
    match state.bookmark_container(&shown.profile_id, id) {
        BookmarkContainer::In(id) => Some(id),
        BookmarkContainer::Default | BookmarkContainer::Missing(_) => None,
    }
}

fn newest_window(host: &Arc<dyn UiHost>, before: &HashSet<WindowId>) -> Option<WindowId> {
    let state = host.store().snapshot();
    state
        .window_order
        .iter()
        .rev()
        .find(|id| !before.contains(*id))
        .cloned()
}

fn open_window(
    host: &Arc<dyn UiHost>,
    kind: WindowKind,
    profile: Option<ProfileId>,
    url: &str,
) -> Option<WindowId> {
    let before: HashSet<WindowId> = host
        .store()
        .snapshot()
        .window_order
        .iter()
        .cloned()
        .collect();
    host.dispatch(Action::OpenWindow {
        kind,
        profile,
        url: Some(url.to_owned()),
        frame: None,
    });
    let created = newest_window(host, &before)?;
    host.dispatch(Action::FocusWindow {
        window: created.clone(),
    });
    Some(created)
}

pub fn open_url(host: &Arc<dyn UiHost>, window: &WindowId, url: &str, mode: OpenMode) {
    open_url_for(host, window, url, mode, None);
}

pub(crate) fn open_url_for(
    host: &Arc<dyn UiHost>,
    window: &WindowId,
    url: &str,
    mode: OpenMode,
    bookmark: Option<&BookmarkId>,
) {
    if is_bookmarklet(url) {
        log::debug!("bookmarklets run from the bookmarks bar");
        return;
    }
    let state = host.store().snapshot();
    let (private, profile) = window_facts(&state, window);
    let original = profile.as_ref().map(|p| {
        if p.is_incognito() {
            p.incognito_original()
        } else {
            p.clone()
        }
    });
    match mode {
        OpenMode::Incognito => {
            open_window(host, WindowKind::Incognito, original, url);
        }
        OpenMode::Window => {
            if private {
                open_window(host, WindowKind::Incognito, original, url);
            } else {
                open_window(host, WindowKind::Main, profile, url);
            }
        }
        OpenMode::Split => host.dispatch(Action::OpenSplitPane {
            window: window.clone(),
            side: SplitSide::Right,
            url: Some(url.to_owned()),
        }),
        OpenMode::Current | OpenMode::Foreground | OpenMode::Background => {
            let active = state.active_tab(window.as_str());
            let container = bookmark.and_then(|id| container_for(&state, window, id));
            if mode == OpenMode::Current
                && let Some(tab) = active
                && (container.is_none() || container == tab.container_id)
            {
                host.send(crate::HostCommand::Navigate(
                    window.clone(),
                    tab.id.clone(),
                    url.to_owned(),
                ));
                return;
            }
            let background = mode == OpenMode::Background;
            host.dispatch(Action::NewTab {
                window: window.clone(),
                tab: NewTab {
                    url: Some(url.to_owned()),
                    background,
                    container,
                    opener: active.filter(|_| background).map(|tab| tab.id.clone()),
                    ..NewTab::default()
                },
            });
        }
    }
}

fn tab_after(
    host: &Arc<dyn UiHost>,
    window: &WindowId,
    url: &str,
    container: Option<ContainerId>,
    background: bool,
    after: Option<&TabId>,
) -> Option<TabId> {
    let state = host.store().snapshot();
    let ids = &state.window(window.as_str())?.tab_ids;
    let index = after
        .and_then(|after| ids.iter().position(|id| id == after))
        .map(|at| at + 1);
    let before: HashSet<TabId> = ids.iter().cloned().collect();
    host.dispatch(Action::NewTab {
        window: window.clone(),
        tab: NewTab {
            url: Some(url.to_owned()),
            container,
            background,
            index,
            ..NewTab::default()
        },
    });
    let state = host.store().snapshot();
    state
        .window(window.as_str())?
        .tab_ids
        .iter()
        .find(|id| !before.contains(*id))
        .cloned()
}

pub fn open_links(
    host: &Arc<dyn UiHost>,
    window: &WindowId,
    links: &[Link],
    mode: OpenAll,
) -> Vec<TabId> {
    let mut links = links.iter().filter(|link| !is_bookmarklet(&link.url));
    let Some(first) = links.next() else {
        return Vec::new();
    };
    let state = host.store().snapshot();
    let (private, profile) = window_facts(&state, window);
    let existing = mode == OpenAll::Tabs && profile.is_some();
    let (target, mut after) = if existing {
        let container = container_for(&state, window, &first.id);
        (
            window.clone(),
            tab_after(host, window, &first.url, container, false, None),
        )
    } else {
        let incognito = mode == OpenAll::Incognito || private;
        let kind = if incognito {
            WindowKind::Incognito
        } else {
            WindowKind::Main
        };
        let created = open_window(
            host,
            kind,
            if incognito { None } else { profile },
            &first.url,
        );
        let Some(created) = created else {
            return Vec::new();
        };
        let active = host
            .store()
            .snapshot()
            .active_tab(created.as_str())
            .map(|t| t.id.clone());
        (created, active)
    };
    let mut made: Vec<TabId> = after.iter().cloned().collect();
    for link in links {
        let container = if existing {
            container_for(&state, window, &link.id)
        } else {
            None
        };
        if let Some(tab) = tab_after(host, &target, &link.url, container, true, after.as_ref()) {
            made.push(tab.clone());
            after = Some(tab);
        }
    }
    made
}

pub fn copy_text(links: &[(String, String)], markdown: bool) -> String {
    links
        .iter()
        .map(|(url, title)| {
            if markdown {
                format!("[{}]({url})", title.replace(['[', ']'], ""))
            } else {
                url.clone()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_copy_as_lines_or_markdown() {
        let links = vec![
            ("https://a.example/".to_owned(), "A [one]".to_owned()),
            ("https://b.example/".to_owned(), "B".to_owned()),
        ];
        assert_eq!(
            copy_text(&links, false),
            "https://a.example/\nhttps://b.example/"
        );
        assert_eq!(
            copy_text(&links, true),
            "[A one](https://a.example/)\n[B](https://b.example/)"
        );
        assert!(is_bookmarklet("javascript:alert(1)"));
        assert!(!is_bookmarklet("https://x.example/"));
    }
}
