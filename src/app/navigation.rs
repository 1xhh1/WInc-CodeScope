use super::*;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct GraphOptions {
    #[serde(skip)]
    pub visible: bool,
    pub exclude: String,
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
    pub(super) fn expand_levels(&mut self) {
        if self.options.levels == 0 {
            return;
        }
        let mut i = 0;
        while i < self.graph.nodes.len() && i < MAX_BRANCHES {
            let n = &self.graph.nodes[i];
            if n.depth <= self.options.levels
                && !n.loaded
                && n.indexed
                && n.expandable(&self.docs)
                && !(self.options.unique
                    && self.graph.nodes[..i]
                        .iter()
                        .any(|prev| prev.dir == n.dir && prev.hit.place.same(&n.hit.place)))
            {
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
            "graph-options" => {
                self.options.visible = !self.options.visible;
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
                    ..Default::default()
                }
            }
            _ => return false,
        }
        self.rebuild_graph();
        true
    }
}
