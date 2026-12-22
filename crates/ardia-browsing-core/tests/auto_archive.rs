use ardia_browsing_core::archive::AutoArchiveInterval;
use ardia_browsing_core::tab_lifecycle::{
    LifecyclePolicy, OpenTab, TabCommand, TabLifecycle, TabScope,
};

#[test]
fn overdue_tabs_archive_once_they_are_no_longer_in_use() {
    let mut tabs = TabLifecycle::new(LifecyclePolicy::mobile());
    for id in ["media", "idle", "selected"] {
        tabs.apply(TabCommand::Open(OpenTab {
            id: id.into(),
            scope: TabScope::Regular,
            after: None,
            space_id: None,
            selecting: true,
            now: 1,
        }));
    }

    let last_active_ms = tabs.find("media").unwrap().last_active_ms;
    let interval = AutoArchiveInterval::OneHour;
    let now = interval.duration_ms().unwrap() + 2;
    let first = tabs.apply(TabCommand::AutoArchive {
        interval,
        now,
        in_use_ids: vec!["media".into(), "unknown".into()],
    });
    assert_eq!(first.ended_pages, ["idle"]);
    assert_eq!(tabs.find("media").unwrap().last_active_ms, last_active_ms);

    let second = tabs.apply(TabCommand::AutoArchive {
        interval,
        now,
        in_use_ids: vec![],
    });
    assert_eq!(second.ended_pages, ["media"]);
    assert!(tabs.find("selected").is_some());
}
