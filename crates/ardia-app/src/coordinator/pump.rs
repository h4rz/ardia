use std::sync::atomic::Ordering;

use ardia_state::{Topics, Update, WindowId};

use super::{AppCoordinator, Job, MAX_PUMP_ROUNDS, PumpReport, event_needs_reconcile};
use crate::links::Batch;

impl AppCoordinator {
    pub(crate) fn touch(&self, window: WindowId) {
        self.touched.lock().insert(window, true);
    }

    pub(crate) fn note_store_update(&self, update: &Update) {
        for &id in &update.changes.closed_cast_dialogs {
            if self.side.is_owner() {
                self.close_cast_dialog(id);
            } else {
                self.post(move |coordinator| coordinator.close_cast_dialog(id));
            }
        }
        {
            let mut touched = self.touched.lock();
            let tab_windows = update
                .changes
                .tabs
                .iter()
                .filter_map(|tab| update.state.tab(tab.as_str()))
                .map(|tab| &tab.window_id);
            for window in update.changes.windows.iter().chain(tab_windows) {
                touched.entry(window.clone()).or_insert(false);
            }
        }
        let structural = update.changes.topics.intersects(
            Topics::WINDOWS
                | Topics::TABS
                | Topics::SPLITS
                | Topics::PROFILES
                | Topics::FOCUS
                | Topics::CLOSED,
        );
        let page_details = update.changes.page_details_only
            && (Topics::TABS | Topics::LIVE).contains(update.changes.topics);
        if structural && !page_details {
            self.dirty.store(true, Ordering::Release);
        }
        let progress_only = update.changes.progress_only
            && (Topics::TABS | Topics::LIVE).contains(update.changes.topics);
        if !progress_only
            && update.changes.topics.intersects(
                Topics::PROFILES
                    | Topics::WINDOWS
                    | Topics::TABS
                    | Topics::GROUPS
                    | Topics::SPLITS
                    | Topics::CLOSED
                    | Topics::SETTINGS
                    | Topics::FOCUS
                    | Topics::PINS
                    | Topics::BOOKMARKS
                    | Topics::LIVE
                    | Topics::CHROME,
            )
        {
            self.note_menu_change();
        }
        if !progress_only
            && update.changes.topics.intersects(
                Topics::WINDOWS
                    | Topics::TABS
                    | Topics::SPLITS
                    | Topics::FOCUS
                    | Topics::LIVE
                    | Topics::SETTINGS,
            )
        {
            self.cli_active_tab_due.store(true, Ordering::Release);
        }
        let topics = update.changes.topics;
        if topics.intersects(Topics::SETTINGS) {
            self.post(|coordinator| coordinator.sync_control_server());
            self.post(|coordinator| coordinator.note_lifecycle_settings());
            let hides = update.state.settings.hide_toolbar_while_scrolling;
            self.post(move |coordinator| coordinator.sync_page_scroll_direction(hides));
        }
        if topics.intersects(Topics::SETTINGS | Topics::PROFILES) {
            self.post(|coordinator| coordinator.sync_user_scripts());
        }
        self.sync_app_icon_on_update(topics);
        if topics.intersects(Topics::BOOKMARKS) && self.bookmarks_need_push(&update.state) {
            self.post(|coordinator| coordinator.push_engine_bookmarks());
        }
        if topics.intersects(Topics::TABS) {
            self.note_tabs_for_file_arms(&update.state);
            self.end_closed_handoffs();
        }
        self.wake();
    }

    pub fn has_pending_work(&self) -> bool {
        !self.feed.is_idle() || !self.jobs.lock().is_empty() || self.dirty.load(Ordering::Acquire)
    }

    pub fn pump(&self) -> PumpReport {
        let mut report = PumpReport::default();
        if !self.side.is_owner() {
            return report;
        }
        let mut showing_windows = false;
        for _ in 0..MAX_PUMP_ROUNDS {
            let events = self.feed.take_counted();
            let jobs: Vec<Job> = self.jobs.lock().drain(..).collect();
            let urls: Vec<crate::counted::Counted<(String, Batch)>> = if self.is_started() {
                std::mem::take(&mut *self.pending_urls.lock())
            } else {
                Vec::new()
            };
            let dirty = self.dirty.swap(false, Ordering::AcqRel);
            if events.is_empty() && jobs.is_empty() && urls.is_empty() && !dirty {
                break;
            }
            report.rounds += 1;
            report.events += events.len();
            report.jobs += jobs.len();
            let events_need_reconcile = events
                .iter()
                .any(|event| event_needs_reconcile(event.get()));
            let had_jobs_or_urls = !jobs.is_empty() || !urls.is_empty();
            self.apply_counted_events(events);
            for job in jobs {
                job(self);
            }
            let front_incognito = (!urls.is_empty())
                .then(|| crate::links::front_incognito(&self.store.snapshot()))
                .flatten();
            for url in urls {
                url.run(|(url, batch)| self.open_url_seen(&url, batch, front_incognito.clone()));
            }
            let needs_reconcile = dirty
                || had_jobs_or_urls
                || events_need_reconcile
                || self.dirty.swap(false, Ordering::AcqRel);
            if self.is_started() && needs_reconcile {
                self.reconcile_showing_windows_first();
            }
            if self.windows_waiting_to_show.swap(false, Ordering::AcqRel) {
                showing_windows = true;
                break;
            }
        }
        if self.is_started() && !showing_windows {
            self.run_launch_tail();
            self.tend_readers();
            self.load_engine_history();
            self.watch_engine_downloads();
            self.load_engine_bookmarks();
            crate::sync_engine::ui_bridge::engine(self);
            if self.cli_active_tab_due.swap(false, Ordering::AcqRel) {
                self.report_cli_active_tab();
            }
        }
        if self.has_pending_work() {
            self.wake();
        }
        let touched = std::mem::take(&mut *self.touched.lock());
        report.repaint = touched
            .iter()
            .filter(|(_, repaint)| **repaint)
            .map(|(window, _)| window.clone())
            .collect();
        report.refresh = touched.into_keys().collect();
        report
    }

    pub(crate) fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
}

#[cfg(test)]
mod tests {
    use ardia_state::actions::Action;

    use crate::tab_lifecycle::tests::World;

    #[test]
    fn a_store_change_refreshes_its_window_and_only_an_engine_touch_repaints_it() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(1);
        let window = world.app.store().snapshot().window_order[0].clone();
        world.app.dispatch_quietly(Action::ActivateTab {
            tab: world.hidden[0].clone(),
        });
        let report = world.app.pump();
        assert!(report.refresh.contains(&window));
        assert!(
            report.repaint.is_empty(),
            "the window's own store link redraws what the store changed"
        );
        world.app.touch(window.clone());
        let report = world.app.pump();
        assert_eq!(report.refresh, vec![window.clone()]);
        assert_eq!(report.repaint, vec![window]);
    }

    #[test]
    fn a_reconcile_takes_the_dirt_it_reads_past_so_the_pump_skips_a_second_pass() {
        let _scope = crate::control_scope::ControlScope::isolated();
        let world = World::new(1);
        world.app.mark_dirty();
        let before = world.app.reconcile_runs();
        world.app.reconcile();
        assert_eq!(world.app.reconcile_runs(), before + 1);
        assert!(!world.app.take_dirty());
    }
}
