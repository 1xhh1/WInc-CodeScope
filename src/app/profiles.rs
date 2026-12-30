use super::*;
use crate::index::conditions::{Conditions, Task};
#[derive(Default)]
pub struct Profiles {
    pub values: [String; 3],
    pub selected: usize,
    pub linked: bool,
    pub unknown: bool,
    pub map: Option<std::sync::Arc<Conditions>>,
    pub due: Option<Instant>,
    job: Option<Task>,
    filter_changed: bool,
    snapshots: Vec<(u64, u64, String)>,
}
impl App {
    pub(super) fn update_conditions(&mut self) {
        let p = &mut self.profiles;
        p.map = None;
        p.unknown = false;
        p.job = None;
        p.filter_changed = false;
        p.due = None;
        p.snapshots.clear();
        self.overlay_conditions();
    }
    pub(super) fn overlay_conditions(&mut self) {
        let p = &mut self.profiles;
        if !p.linked || !self.opened || p.job.is_some() {
            return;
        }
        let docs = || {
            self.docs
                .iter()
                .filter(|(_, d)| d.lang != "rust")
                .map(|(&id, d)| (id, d.revision, d.path.as_str()))
        };
        if p.map.is_some()
            && docs().eq(p
                .snapshots
                .iter()
                .map(|(id, rev, path)| (*id, *rev, path.as_str())))
        {
            return;
        }
        p.snapshots = docs()
            .map(|(id, rev, path)| (id, rev, path.to_owned()))
            .collect();
        p.job = Some(
            self.index
                .conditions(&self.docs, self.defines.clone(), p.map.as_deref()),
        );
        p.due = Some(Instant::now() + Duration::from_millis(65));
    }
    pub(super) fn poll_conditions(&mut self) {
        if let Some(map) = self.profiles.job.as_ref().and_then(Task::poll) {
            self.profiles.filter_changed |= self
                .profiles
                .map
                .as_ref()
                .is_none_or(|old| !map.same_filter(old));
            self.profiles.map = Some(std::sync::Arc::new(map));
            self.profiles.job = None;
            self.profiles.due = None;
            // Coalesce edits made while the background scan was in flight.
            self.overlay_conditions();
            if self.profiles.job.is_none() {
                if std::mem::take(&mut self.profiles.filter_changed)
                    && let Some(center) = self.graph.center.clone()
                {
                    self.reset_preserving_graph(Some(center.clone()), Refresh::Filter);
                    self.start_query(center, None, false);
                    if self.locked {
                        self.observe_cursor();
                    }
                }
                self.render();
            }
        } else {
            self.profiles.due = Some(Instant::now() + Duration::from_millis(90));
        }
    }
    pub(super) fn switch_profile(&mut self, i: usize) {
        self.profiles.selected = i;
        self.defines.clone_from(&self.profiles.values[i]);
        self.branch_version = None;
        self.show_branches = true;
        self.inspect_macros(None, true);
        self.update_conditions();
        self.render();
    }
}
