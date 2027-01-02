use super::*;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct GraphOptions {
    #[serde(skip)]
    pub visible: bool,
    pub exclude: String,
    #[serde(default)]
    pub file_filter: String,
    #[serde(default)]
    pub hide_generated: bool,
    #[serde(default)]
    pub max_depth: usize,
    #[serde(default)]
    pub hide_center_file: bool,
    #[serde(default)]
    pub group_by: GroupBy,
    #[serde(default)]
    pub prefixes: String,
    pub hide_macros: bool,
    pub resolved_only: bool,
    pub levels: usize,
    pub unique: bool,
}
impl GraphOptions {
    pub fn active(&self) -> bool {
        self.hide_macros
            || self.resolved_only
            || !self.exclude.trim().is_empty()
            || !self.file_filter.trim().is_empty()
            || self.hide_generated
            || self.max_depth > 0
            || self.levels > 0
    }
}
pub fn generated_path(path: &str) -> bool {
    let file = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
        .to_ascii_lowercase();
    file.starts_with("rte_")
        || file.contains("_generated")
        || file.contains("generated_")
        || file.contains(".generated.")
        || file.ends_with("_cfg.c")
        || file.ends_with("_cfg.h")
        || file.ends_with("_config.c")
        || file.ends_with("_config.h")
}
impl App {
    fn file_filter_accepts(&self, p: &Place) -> bool {
        let terms: Vec<String> = self
            .options
            .file_filter
            .split([',', ';', ' ', '\n', '，'])
            .map(|s| s.trim().replace('\\', "/").to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        if terms.is_empty() {
            return true;
        }
        let path = p.path.replace('\\', "/").to_ascii_lowercase();
        terms
            .iter()
            .any(|term| path.contains(term.trim_matches('*')))
    }
    pub(super) fn accept_call(&self, p: &Place, is_macro: bool, unresolved: bool) -> bool {
        !(self.options.hide_macros && is_macro
            || self.options.resolved_only && unresolved
            || self.options.hide_generated && generated_path(&p.path)
            || !self.file_filter_accepts(p)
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
        self.graph.clipped = false;
        self.graph.expanding = None;
        if !open {
            self.trace.reset_path();
        }
        self.graph.expansion = if open {
            Expansion::All
        } else {
            Expansion::Manual
        };
        self.graph.auto_expanded = false;
        self.chooser = None;
        self.selected = None;
        // Both whole-graph commands expose every direct call, including
        // members of a previously folded display group.
        self.reset_groups(true);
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
        let batch_size = if self.graph.nodes.len() > 128 { 64 } else { 12 };
        while i < self.graph.nodes.len() {
            if reads >= batch_size || start.elapsed() >= Duration::from_millis(8) {
                self.graph.expanding = Some((i, Instant::now() + Duration::from_millis(1)));
                break;
            }
            let n = &self.graph.nodes[i];
            if n.depth <= levels
                && (self.options.max_depth == 0 || n.depth < self.options.max_depth)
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
                } else if self.graph.nodes.len() >= MAX_BRANCHES {
                    self.graph.clipped = true;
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
    pub(crate) fn rebuild_graph(&mut self) {
        if let Some(center) = self.graph.center.clone() {
            self.restore.clear();
            self.reset_graph(Some(center.clone()));
            self.start_query(center, None, false);
        }
        self.render();
    }
    pub(super) fn export_graph(&mut self, kind: &str) {
        let Some(root) = self.index.root.clone() else {
            self.send("winc/notify", json!({"message": self.lang.text("Open a workspace folder before exporting.", "请先打开工作区文件夹再导出。")}));
            return;
        };
        let Some(center) = self.graph.center.clone() else {
            self.send("winc/notify", json!({"message": self.lang.text("Open a call graph before exporting.", "请先打开调用图再导出。")}));
            return;
        };
        let id = |index: usize| format!("n{}", index + 1);
        let mut nodes = vec![json!({
            "id":"n0", "name":center.name, "path":center.path, "line":center.line,
            "column":center.column, "direction":"center", "depth":0, "parent":null,
            "via":null
        })];
        let mut edges = Vec::new();
        for (i, node) in self.graph.nodes.iter().enumerate() {
            let place = &node.hit.place;
            nodes.push(json!({
                "id":id(i), "name":place.name, "path":place.path, "line":place.line,
                "column":place.column,
                "direction":if node.dir == Direction::In {"in"} else {"out"},
                "depth":node.depth,
                "parent":node.parent.map(id).unwrap_or_else(|| "n0".to_owned()),
                "via":node.via.as_ref().map(|v| json!({"macros":v.macros,"expansion":v.expansion})),
                "sites":node.sites.iter().map(|s| json!({"path":s.path,"line":s.line,"column":s.column})).collect::<Vec<_>>()
            }));
            let from = node.parent.map(id).unwrap_or_else(|| "n0".to_owned());
            edges.push(json!({
                "from": from, "to": id(i),
                "via": node.via.as_ref().map(|v| v.label()),
                "expansion": node.via.as_ref().map(|v| v.detail()),
            }));
        }
        let text = match kind {
            "mmd" => {
                let mut out = String::from("flowchart LR\n");
                let clean = |s: &str| s.replace('"', "'").replace(['\r', '\n'], " ");
                out.push_str(&format!(
                    "  n0[\"{} ({}:{})\"]\n",
                    clean(&center.name),
                    clean(center.file()),
                    center.line
                ));
                for (i, node) in self.graph.nodes.iter().enumerate() {
                    let p = &node.hit.place;
                    out.push_str(&format!(
                        "  {}[\"{} ({}:{})\"]\n",
                        id(i),
                        clean(&p.name),
                        clean(p.file()),
                        p.line
                    ));
                }
                for edge in &edges {
                    let from = edge["from"].as_str().unwrap_or("n0");
                    let to = edge["to"].as_str().unwrap_or("n0");
                    if let Some(via) = edge["via"].as_str() {
                        out.push_str(&format!("  {from} -->|\"via {}\"| {to}\n", clean(via)));
                    } else {
                        out.push_str(&format!("  {from} --> {to}\n"));
                    }
                }
                out
            }
            "dot" => {
                let mut out = String::from(
                    "digraph CallGraph {\n  graph [rankdir=LR];\n  node [shape=box, fontname=\"Consolas\"];\n",
                );
                let clean = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
                out.push_str(&format!(
                    "  n0 [label=\"{}\\n{}:{}\"];\n",
                    clean(&center.name),
                    clean(center.file()),
                    center.line
                ));
                for (i, node) in self.graph.nodes.iter().enumerate() {
                    let p = &node.hit.place;
                    out.push_str(&format!(
                        "  {} [label=\"{}\\n{}:{}\"];\n",
                        id(i),
                        clean(&p.name),
                        clean(p.file()),
                        p.line
                    ));
                }
                for edge in &edges {
                    let from = edge["from"].as_str().unwrap_or("n0");
                    let to = edge["to"].as_str().unwrap_or("n0");
                    if let Some(via) = edge["via"].as_str() {
                        out.push_str(&format!(
                            "  {from} -> {to} [label=\"via {}\", style=dashed];\n",
                            clean(via)
                        ));
                    } else {
                        out.push_str(&format!("  {from} -> {to};\n"));
                    }
                }
                out.push_str("}\n");
                out
            }
            _ => serde_json::to_string_pretty(&json!({
                "version": 1, "center": center, "nodes": nodes, "edges": edges
            }))
            .unwrap_or_default(),
        };
        let path = root.join(format!(".codescope-callgraph.{kind}"));
        let path_text = path.to_string_lossy().into_owned();
        self.ask(
            "winc/writeFile",
            json!({"path": path.to_string_lossy(), "text": text}),
            Waiting::GraphExport(path),
        );
        let message = localized!(
            self.lang,
            "Exporting call graph to {}",
            "正在导出调用图到 {}",
            path_text
        );
        self.send("winc/notify", json!({"message": message}));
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
            "graph-options" | "group-options" => {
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
            "graph-generated" => self.options.hide_generated ^= true,
            "graph-unique" => self.options.unique ^= true,
            "graph-levels" => self.options.levels = (self.options.levels + 1) % 4,
            "graph-depth" => {
                self.options.max_depth = match self.options.max_depth {
                    0 => 1,
                    1 => 2,
                    2 => 3,
                    3 => 4,
                    4 => 6,
                    6 => 8,
                    _ => 0,
                }
            }
            "graph-export-mermaid" => {
                self.export_graph("mmd");
                return true;
            }
            "graph-export-dot" => {
                self.export_graph("dot");
                return true;
            }
            "graph-export-json" => {
                self.export_graph("json");
                return true;
            }
            "graph-apply" => {}
            "graph-clear" => {
                self.options = GraphOptions {
                    visible: true,
                    hide_center_file: self.options.hide_center_file,
                    group_by: self.options.group_by,
                    prefixes: self.options.prefixes.clone(),
                    ..Default::default()
                }
            }
            _ => return false,
        }
        self.rebuild_graph();
        true
    }
}
