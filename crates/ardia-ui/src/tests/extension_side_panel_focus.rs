use std::time::Duration;

use ardia_state::{Action, TabId};
use gpui::TestAppContext;

use super::support::{
    Browser, SteppedClock, activate, advance_frames, handle_of, outlast_page_focus_wait,
    page_full_screen, page_holds_focus, retry_frames,
};
use crate::host_data::SidePanelView;
use crate::mock::HostCall;
use crate::sidebar::motion_clock;

fn panel_view(id: &str, raw: Option<usize>) -> SidePanelView {
    SidePanelView {
        opened: 1,
        extension_id: id.into(),
        title: id.into(),
        icon: None,
        view: raw.map(handle_of),
    }
}

fn show(browser: &Browser, cx: &mut TestAppContext, panel: Option<(&str, usize)>) {
    browser.host.set_side_panel(
        browser.window.clone(),
        panel.map(|(id, raw)| panel_view(id, Some(raw))),
    );
    browser.redraw(cx);
    motion_clock::advance(Duration::from_millis(200));
    browser.redraw(cx);
    advance_frames(browser, cx, 4);
}

fn assert_requests(browser: &Browser, expected: &[usize]) {
    let calls = browser.host.calls();
    let mut requests = calls.iter().filter_map(|call| match call {
        HostCall::FocusSidePanel(window, token) if *window == browser.window => Some(*token),
        _ => None,
    });
    for &raw in expected {
        assert_eq!(requests.next(), Some(handle_of(raw).token()));
    }
    assert_eq!(requests.next(), None);
}

fn assert_panel_focus(browser: &Browser, cx: &mut TestAppContext) {
    let slot = browser
        .handle
        .update(cx, |view, window, cx| {
            view.popup_natives.focused_slot(window, cx)
        })
        .expect("the window is open");
    assert_eq!(slot, Some((TabId::new("extension-side-panel"), false)));
}

fn open_panel(cx: &mut TestAppContext) -> (Browser, TabId) {
    let browser = Browser::open(cx);
    activate(cx, browser.handle.into());
    let tab = browser.new_tab(cx, "https://first.example/");
    browser
        .host
        .set_native_views(tab.clone(), Some(handle_of(0x4100)), None);
    browser.redraw(cx);
    browser.settle_rows(cx);
    outlast_page_focus_wait(cx);
    advance_frames(&browser, cx, 12);
    assert!(page_holds_focus(&browser, cx, &tab));

    show(&browser, cx, Some(("first", 0x5100)));
    assert_panel_focus(&browser, cx);
    assert_requests(&browser, &[0x5100]);
    (browser, tab)
}

#[gpui::test]
fn a_side_panel_takes_focus_once_and_returns_it_on_close(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let (browser, tab) = open_panel(cx);
    show(&browser, cx, None);
    assert!(page_holds_focus(&browser, cx, &tab));
    assert_requests(&browser, &[0x5100]);
}

#[gpui::test]
fn switching_a_focused_panel_transfers_focus_when_the_new_view_arrives(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let (browser, _) = open_panel(cx);
    show(&browser, cx, Some(("second", 0x5200)));
    assert_panel_focus(&browser, cx);
    assert_requests(&browser, &[0x5100, 0x5200]);

    browser
        .host
        .set_side_panel(browser.window.clone(), Some(panel_view("third", None)));
    browser.redraw(cx);
    show(&browser, cx, Some(("third", 0x5300)));
    assert_panel_focus(&browser, cx);
    assert_requests(&browser, &[0x5100, 0x5200, 0x5300]);
}

#[gpui::test]
fn a_full_screen_page_takes_focus_back_and_keeps_it_on_exit(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let (browser, tab) = open_panel(cx);
    page_full_screen(&browser, cx, &tab, true);
    assert!(page_holds_focus(&browser, cx, &tab));
    page_full_screen(&browser, cx, &tab, false);
    advance_frames(&browser, cx, 4);
    assert!(page_holds_focus(&browser, cx, &tab));
    assert_requests(&browser, &[0x5100]);
}

fn switch_panel_from_page(cx: &mut TestAppContext) -> (Browser, TabId) {
    let (browser, tab) = open_panel(cx);
    browser
        .handle
        .update(cx, |view, window, cx| view.refocus_page(window, cx))
        .expect("the window is open");
    advance_frames(&browser, cx, 4);
    assert!(page_holds_focus(&browser, cx, &tab));

    show(&browser, cx, Some(("second", 0x5200)));
    (browser, tab)
}

#[gpui::test]
fn switching_side_panels_leaves_focus_on_the_page(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let (browser, tab) = switch_panel_from_page(cx);
    assert!(page_holds_focus(&browser, cx, &tab));
    assert_requests(&browser, &[0x5100]);
}

#[gpui::test]
fn returning_to_a_tab_with_a_kept_panel_leaves_focus_on_the_page(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let (browser, tab) = open_panel(cx);
    let other = browser.new_tab(cx, "https://second.example/");
    browser
        .host
        .set_native_views(other, Some(handle_of(0x4200)), None);
    show(&browser, cx, None);
    browser.act(cx, Action::ActivateTab { tab: tab.clone() });
    browser.redraw(cx);
    advance_frames(&browser, cx, retry_frames());
    assert!(page_holds_focus(&browser, cx, &tab));

    show(&browser, cx, Some(("first", 0x5100)));
    assert!(page_holds_focus(&browser, cx, &tab));
    assert_requests(&browser, &[0x5100]);
}

#[gpui::test]
fn closing_a_manually_focused_panel_returns_focus_to_the_page(cx: &mut TestAppContext) {
    let _clock = SteppedClock::start();
    let (browser, tab) = switch_panel_from_page(cx);
    assert!(page_holds_focus(&browser, cx, &tab));
    browser
        .handle
        .update(cx, |view, window, cx| {
            assert!(
                view.popup_natives
                    .focus(&TabId::new("extension-side-panel"), window, cx)
            );
        })
        .expect("the window is open");
    browser.redraw(cx);
    assert!(!page_holds_focus(&browser, cx, &tab));

    show(&browser, cx, None);
    assert!(page_holds_focus(&browser, cx, &tab));
    assert_requests(&browser, &[0x5100]);
}
