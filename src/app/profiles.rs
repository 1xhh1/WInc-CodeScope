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
}
impl App {
    pub(super) fn update_conditions(&mut self) {
        let p = &mut self.profiles;
        p.map = None;
        p.unknown = false;
        p.job = None;
        p.due = None;
        if p.linked && self.opened {
            p.job = Some(self.index.conditions(&self.docs, self.defines.clone()));
            p.due = Some(Instant::now() + Duration::from_millis(65));
        }
    }
    pub(super) fn poll_conditions(&mut self) {
        if let Some(map) = self.profiles.job.as_ref().and_then(Task::poll) {
            self.profiles.map = Some(std::sync::Arc::new(map));
            self.profiles.job = None;
            self.profiles.due = None;
            self.rebuild_graph();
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
