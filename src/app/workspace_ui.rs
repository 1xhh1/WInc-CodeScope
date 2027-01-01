//! Navigation inside the dock is independent of editor history and graph locking.
use super::*;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    #[default]
    Calls,
    Analysis,
    Bookmarks,
    Project,
}

#[derive(Default)]
pub struct Trace {
    pub active: bool,
    // Store identities, never indices from an earlier graph generation.
    pub(super) path: Vec<Place>,
    pub(super) direction: Option<Direction>,
}

impl Trace {
    pub(super) fn reset_path(&mut self) {
        self.path.clear();
        self.direction = None;
    }
}

impl App {
    pub(super) fn switch_task(&mut self, task: Task) {
        if self.reader.visible() {
            self.dismiss_reader();
        }
        self.close_context();
        self.scenes.open = false;
        self.scenes.removing = None;
        self.scenes.replacing = None;
        self.scenes.details = None;
        self.research = Research::default();
        // A late response must not open a report over a newly selected page.
        self.pending.retain(|_, w| {
            !matches!(
                w,
                Waiting::Flow
                    | Waiting::FlowNext(..)
                    | Waiting::Scene(_)
                    | Waiting::SceneCursor(_)
                    | Waiting::SceneCapture(_)
                    | Waiting::References
                    | Waiting::ReferencesAt(_)
                    | Waiting::Path(_)
                    | Waiting::Sites(_)
            )
        });
        self.project.confirm_clear = false;
        self.task = task;
    }

    pub fn trace_path(&self) -> Vec<usize> {
        let mut path = Vec::new();
        let Some(dir) = self.trace.direction else {
            return path;
        };
        if self.focus.is_some_and(|d| d != dir) {
            return path;
        }
        let mut choices = &self.graph.roots[dir.slot()];
        for at in &self.trace.path {
            let Some(&i) = choices
                .iter()
                .find(|&&i| self.graph.nodes[i].hit.place.same(at))
            else {
                break;
            };
            path.push(i);
            choices = &self.graph.nodes[i].children;
        }
        path
    }

    // Loading one hop must not open or collapse branches in the diagram.
    // The ordinary query path also applies macro profiles and graph filters.
    fn load_hop(&mut self, i: usize) {
        let b = &mut self.graph.nodes[i];
        if b.loaded
            || !b.origin.is_empty()
            || !b.expandable(&self.docs)
            || !b.alternatives.is_empty()
            || self.options.max_depth != 0 && b.depth >= self.options.max_depth
        {
            return;
        }
        b.origin = self.lang.text("Looking up…", "查询中…").into();
        let mut hit = b.hit.clone();
        hit.resolve_open(&self.docs);
        self.start_query(hit.place, Some(i), false);
    }

    pub(super) fn reconcile_trace(&mut self) {
        if self.loading || !self.trace.active || self.trace.path.is_empty() {
            return;
        }
        // Rebuild only the selected chain after an asynchronous graph refresh.
        // Stop at an unresolved hop and resume on the next server response.
        loop {
            let path = self.trace_path();
            if let Some(&i) = path.last() {
                self.load_hop(i);
                let b = &self.graph.nodes[i];
                if !b.loaded && !b.origin.is_empty() {
                    return;
                }
            }
            if path.len() == self.trace.path.len() {
                return;
            }
            if self.trace_path().len() == path.len() {
                self.trace.path.truncate(path.len());
                if path.is_empty() {
                    self.trace.direction = None;
                }
                return;
            }
        }
    }

    fn trace_preview(&mut self, idx: Option<usize>) {
        let hit = if let Some(i) = idx {
            let node = &self.graph.nodes[i];
            if !node.alternatives.is_empty() {
                self.choice_offset = 0;
                self.chooser = Some((i, false));
                self.render();
                return;
            }
            node.hit.clone()
        } else if let Some(c) = &self.graph.center {
            Hit::local(c.clone())
        } else {
            return;
        };
        self.peek(idx, hit, None);
    }

    pub(super) fn workspace_click(&mut self, id: &str) -> bool {
        match id {
            "tab-calls" | "tab-analysis" | "tags" | "tab-project" => {
                let task = match id {
                    "tab-analysis" => Task::Analysis,
                    "tags" if self.task != Task::Bookmarks => Task::Bookmarks,
                    "tab-project" => Task::Project,
                    _ => Task::Calls,
                };
                self.switch_task(task);
                // Reopening a tab must not discard an unfinished note. The
                // manual refresh button still explicitly reads the cursor.
                if task == Task::Bookmarks
                    && !self.bookmark_busy()
                    && self.bookmark_edit.is_none()
                    && !self.bookmark_has_draft()
                {
                    self.request_bookmark(BookmarkAction::Refresh);
                }
            }
            "trace" if self.graph.center.is_some() => {
                self.trace.active ^= true;
                self.chooser = None;
                if self.trace.active {
                    self.reconcile_trace();
                    self.trace_preview(self.trace_path().last().copied());
                    return true;
                }
            }
            "layout" if self.trace.active => {
                self.trace.active = false;
                self.show_list = true;
            }
            _ if self.trace.active
                && (id.starts_with("step-")
                    || id.starts_with("hop-")
                    || id.starts_with("return-")) =>
            {
                let mut fields = id.split('-');
                let action = fields.next();
                if fields.next().and_then(|s| s.parse().ok()) != Some(self.epoch) {
                    return true;
                }
                let Some(n) = fields.next().and_then(|s| s.parse::<usize>().ok()) else {
                    return true;
                };
                if self.task != Task::Calls || fields.next().is_some() {
                    return true;
                }
                let path = self.trace_path();
                if matches!(action, Some("hop" | "return")) {
                    if n > path.len() {
                        return true;
                    }
                    self.trace.path.truncate(n);
                    if n == 0 {
                        self.trace.direction = None;
                    }
                    self.trace_preview(path[..n].last().copied());
                } else if let Some(node) = self.graph.nodes.get(n)
                    && node.parent == path.last().copied()
                    && self.focus.is_none_or(|d| node.dir == d)
                    && !node.looped
                {
                    if node.alternatives.is_empty() {
                        self.trace.direction = Some(node.dir);
                        self.trace.path.truncate(path.len());
                        self.trace.path.push(node.hit.place.clone());
                        self.load_hop(n);
                    }
                    self.trace_preview(Some(n));
                }
                return true;
            }
            _ => return false,
        }
        self.render();
        true
    }
}
