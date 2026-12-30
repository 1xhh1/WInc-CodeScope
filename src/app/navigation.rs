use super::*;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct GraphOptions {
    #[serde(skip)]
    pub visible: bool,
    pub exclude: String,
    #[serde(default)]
    pub hide_center_file: bool,
    pub hide_macros: bool,
    pub resolved_only: bool,
    pub levels: usize,
    pub unique: bool,
}
impl GraphOptions {
    pub fn active(&self) -> bool {
        self.hide_macros || self.resolved_only || !self.exclude.trim().is_empty() || self.levels > 0
    }
}
impl App {
    pub(super) fn accept_call(&self, p: &Place, is_macro: bool, unresolved: bool) -> bool {
        !(self.options.hide_macros && is_macro
            || self.options.resolved_only && unresolved
            || self
                .options
                .exclude
                .split([',', ' ', '，', '\n'])
                .filter(|s| !s.is_empty())
                .any(|s| {
                    s.strip_suffix('*')
                        .map_or(p.name == s, |prefix| p.name.starts_with(prefix))
                }))
    }
    pub(super) fn fold_all(&mut self, open: bool) {
        if !self.opened || self.graph.center.is_none() {
            self.send("winc/notify",json!({"message":self.lang.text("Open the CodeScope call graph first.", "请先打开 CodeScope 调用图。")}));
            return;
        }
        self.restore.clear();
        self.graph.expanding = None;
        self.graph.expansion = if open {
            Expansion::All
        } else {
            Expansion::Manual
        };
        self.graph.auto_expanded = false;
        self.chooser = None;
        self.selected = None;
        self.offsets = [0; 2];
        for node in &mut self.graph.nodes {
            node.expanded = false;
        }
        if !self.loading {
            self.expand_levels();
        }
        self.render();
    }

    pub(super) fn expand_levels(&mut self) {
        if !self.graph.auto_expanded && self.graph.expansion != Expansion::Manual {
            self.graph.auto_expanded = true;
            self.expand_batch(0);
        }
    }

    // Iterate in graph order, including newly populated children. Yield to
    // cursor changes and collapse clicks instead of queuing one LSP call per node.
    pub(super) fn expand_batch(&mut self, mut i: usize) {
        self.graph.expanding = None;
        let levels = match self.graph.expansion {
            Expansion::Preset if self.options.levels > 0 => self.options.levels,
            Expansion::All => MAX_DEPTH - 1,
            _ => return,
        };
        let start = Instant::now();
        let mut reads = 0;
        while i < self.graph.nodes.len() && i < MAX_BRANCHES {
            if reads >= 12 || start.elapsed() >= Duration::from_millis(8) {
                self.graph.expanding = Some((i, Instant::now() + Duration::from_millis(12)));
                break;
            }
            let n = &self.graph.nodes[i];
            if n.depth <= levels
                && self.focus.is_none_or(|dir| dir == n.dir)
                && n.parent.is_none_or(|p| self.graph.nodes[p].expanded)
                && n.expandable(&self.docs)
                && (n.loaded || (n.indexed && n.origin.is_empty()))
                && !(self.options.unique
                    && self.graph.nodes[..i].iter().any(|prev| {
                        prev.dir == n.dir && prev.expanded && prev.hit.place.same(&n.hit.place)
                    }))
            {
                if n.loaded {
                    self.graph.nodes[i].expanded = true;
                } else {
                    let dir = n.dir;
                    let q = Query {
                        id: 0,
                        rev: 0,
                        target: n.hit.place.clone(),
                        server: String::new(),
                        parent: Some(i),
                    };
                    self.graph.nodes[i].expanded = true;
                    self.fallback_one(
                        &q,
                        dir,
                        Fallback::Unavailable(self.lang.text("Workspace index", "工程索引")),
                    );
                    reads += 1;
                }
            }
            i += 1;
        }
    }
    pub(super) fn rebuild_graph(&mut self) {
        if let Some(center) = self.graph.center.clone() {
            self.restore.clear();
            self.reset_graph(Some(center.clone()));
            self.start_query(center, None, false);
        }
        self.render();
    }
    pub(super) fn navigation_click(&mut self, id: &str) -> bool {
        match id {
            "back" | "forward" => {
                if let Some(p) = self.trail.step(id == "forward") {
                    self.open_hit(Hit::local(p));
                }
                return true;
            }
            "collapse-all" | "expand-all" | "close-graph" | "reopen-graph" => {
                self.fold_all(matches!(id, "expand-all" | "reopen-graph"));
                return true;
            }
            "graph-options" => {
                self.options.visible = !self.options.visible;
                self.render();
                return true;
            }
            "graph-file" => {
                self.options.hide_center_file ^= true;
                self.render();
                return true;
            }
            "graph-macros" => self.options.hide_macros ^= true,
            "graph-resolved" => self.options.resolved_only ^= true,
            "graph-unique" => self.options.unique ^= true,
            "graph-levels" => self.options.levels = (self.options.levels + 1) % 4,
            "graph-apply" => {}
            "graph-clear" => {
                self.options = GraphOptions {
                    visible: true,
                    hide_center_file: self.options.hide_center_file,
                    ..Default::default()
                }
            }
            _ => return false,
        }
        self.rebuild_graph();
        true
    }
}
