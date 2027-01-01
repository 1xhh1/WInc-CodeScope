//! Bounded, opt-in Markdown context. Only copy the exact displayed snapshot.
use super::*;
use std::collections::VecDeque;

const MAX_BYTES: usize = 24 * 1024;
const MAX_ITEMS: usize = 24;
#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Center,
    Caller,
    Callee,
    Type,
    Global,
}
#[derive(Clone)]
struct Part {
    at: Place,
    kind: Kind,
}
#[derive(Default)]
pub struct Context {
    pub open: bool,
    pub include: [bool; 6],
    pub depth: usize,
    pub prompt: String,
    pub text: String,
    pub busy: bool,
    pub count: usize,
    pub skipped: usize,
    pub stamp: u64,
    pub copied: Option<bool>,
    pub center: Option<Place>,
    pub epoch: u64,
    queue: VecDeque<Part>,
    targets: Vec<Place>,
}
impl Context {
    fn add(&mut self, p: Place, kind: Kind) {
        if self.targets.iter().any(|t| t.same(&p)) {
            return;
        }
        if self.targets.len() >= MAX_ITEMS {
            self.skipped += 1;
            return;
        }
        self.targets.push(p.clone());
        self.queue.push_back(Part { at: p, kind });
    }
    fn append(&mut self, s: &str) {
        if s.len() + self.text.len() <= MAX_BYTES {
            self.text.push_str(s);
        } else {
            let left = MAX_BYTES - self.text.len();
            let end = s.floor_char_boundary(left.saturating_sub(16));
            if end > 0 {
                self.text.push_str(&s[..end]);
                self.text.push_str("\n[…]\n");
            }
            self.skipped += 1;
        }
    }
    fn invalidate(&mut self) {
        self.text.clear();
        self.busy = false;
        self.queue.clear();
        self.targets.clear();
        self.copied = None;
        self.count = 0;
        self.skipped = 0;
    }
}
fn declaration(d: &Doc, p: &Place, kind: Kind, tree: &tree_sitter::Tree) -> Option<(usize, usize)> {
    let pos = d.offset(p.line, p.column)?;
    // Reject an identically named use where an old declaration used to be.
    if !d.symbols.iter().any(|symbol| symbol.place.same(p)) {
        return None;
    }
    let mut n = tree
        .root_node()
        .named_descendant_for_byte_range(pos, pos + p.name.len())?;
    if d.text.get(n.byte_range())? != p.name {
        return None;
    }
    while let Some(parent) = n.parent() {
        n = parent;
        if match kind {
            Kind::Type => matches!(
                n.kind(),
                "type_definition"
                    | "struct_specifier"
                    | "class_specifier"
                    | "union_specifier"
                    | "enum_specifier"
                    | "alias_declaration"
                    | "struct_item"
                    | "type_item"
                    | "enum_item"
            ),
            Kind::Global => matches!(n.kind(), "declaration" | "static_item" | "const_item"),
            _ => false,
        } {
            if n.has_error() {
                return None;
            }
            let end = n.end_byte();
            return Some((
                n.start_byte(),
                end + usize::from(d.text.as_bytes().get(end) == Some(&b';')),
            ));
        }
    }
    None
}
impl App {
    fn related_declarations(&mut self, d: &Doc, start: usize, end: usize) {
        let [_, _, types, globals, ..] = self.context.include;
        if !types && !globals {
            return;
        }
        let search = self.index.search(&self.docs);
        let mut seen = std::collections::HashSet::new();
        for &(a, b) in &d.names {
            if a < start || b > end || d.is_field(a) {
                continue;
            }
            let s = &d.text[a..b];
            if d.binding(s, a).is_some() || !seen.insert(s) {
                continue;
            }
            if seen.len() > 160 {
                self.context.skipped += 1;
                break;
            }
            for (enabled, kind) in [(types, Kind::Type), (globals, Kind::Global)] {
                if !enabled && !(types && kind == Kind::Global) {
                    continue;
                }
                let mut hits = search.extra_named(&d.path, s, kind == Kind::Type);
                if hits.len() == 1 {
                    let hit = hits.remove(0);
                    if types
                        && kind == Kind::Global
                        && let Some(ty) = &hit.ty
                    {
                        let mut defs = search.extra_named(&hit.place.path, ty, true);
                        if defs.len() == 1 && self.index.includes(&defs[0].place.path) {
                            self.context.add(defs.remove(0).place, Kind::Type);
                        } else if defs.len() > 1 {
                            self.context.skipped += 1;
                        }
                    }
                    if enabled && self.index.includes(&hit.place.path) {
                        self.context.add(hit.place, kind);
                    }
                } else if hits.len() > 1 {
                    self.context.skipped += 1;
                }
            }
        }
    }
    fn context_part(&mut self, d: &Doc, part: Part, tree: &mut Option<tree_sitter::Tree>) {
        let p = part.at;
        let function = d.functions.iter().find(|f| f.place.same(&p));
        let span = if matches!(part.kind, Kind::Type | Kind::Global) {
            if tree.is_none() {
                *tree = crate::index::references::parse_tree(d);
            }
            tree.as_ref().and_then(|t| declaration(d, &p, part.kind, t))
        } else {
            function.map(|f| (f.start, f.end))
        };
        let Some((start, end)) = span else {
            self.context.skipped += 1;
            return;
        };
        if part.kind == Kind::Center {
            self.related_declarations(d, start, end);
        }
        let source = &d.text[start..end];
        let file = self
            .index
            .root
            .as_ref()
            .and_then(|root| std::path::Path::new(&p.path).strip_prefix(root).ok())
            .and_then(|r| r.to_str())
            .unwrap_or(p.file())
            .replace('\\', "/");
        let l = self.lang;
        let role = match part.kind {
            Kind::Center => l.text("Target", "中心函数"),
            Kind::Caller => l.text("Caller", "上游调用者"),
            Kind::Callee => l.text("Callee", "下游函数"),
            Kind::Type => l.text("Type", "类型"),
            Kind::Global => l.text("Global", "全局变量"),
        };
        let lang = &d.lang;
        let mut fence = "~~~".to_owned();
        while source.contains(&fence) && fence.len() < 32 {
            fence.push('~');
        }
        if source.contains(&fence) {
            self.context.skipped += 1;
            return;
        }
        let header = format!(
            "\n## {role} · {}  ({file}:{}–{})\n{fence}{lang}\n",
            p.name,
            d.line_number(start),
            d.line_number(end.saturating_sub(1))
        );
        let suffix = format!("\n{fence}\n");
        let capacity =
            MAX_BYTES.saturating_sub(self.context.text.len() + header.len() + suffix.len() + 48);
        if capacity == 0 || source.contains('\0') {
            self.context.skipped += 1;
            return;
        }
        let cut = source.floor_char_boundary(source.len().min(capacity));
        self.context.text.push_str(&header);
        self.context.text.push_str(&source[..cut]);
        if cut < source.len() {
            self.context.text.push_str("\n/* … truncated … */");
            self.context.skipped += 1;
        }
        self.context.text.push_str(&suffix);
        self.context.count += 1;
    }
    pub(super) fn close_context(&mut self) {
        self.pending
            .retain(|_, w| !matches!(w, Waiting::Context(..)));
        if self.opened && self.context.open && !self.context.prompt.is_empty() {
            self.send(
                "winc/setInput",
                json!({"page":"explore","id":"context-prompt","value":""}),
            );
        }
        self.context = Context::default();
    }
    fn invalidate_context(&mut self) {
        self.pending
            .retain(|_, w| !matches!(w, Waiting::Context(..)));
        self.context.invalidate();
    }
    fn prepare_context(&mut self) {
        let Some(center) = self.graph.center.clone() else {
            return;
        };
        self.invalidate_context();
        self.next += 1;
        let c = &mut self.context;
        c.busy = true;
        c.stamp = self.next;
        c.epoch = self.epoch;
        c.center = Some(center.clone());
        c.add(center.clone(), Kind::Center);
        let prompt = if c.prompt.trim().is_empty() {
            self.lang.text(
                "Explain the code. Cite file and line, separating facts from assumptions.",
                "请解释代码，引用文件和行号，区分已确认事实与推测。",
            )
        } else {
            c.prompt.trim()
        };
        c.text = format!("# CodeScope · {}\n\n{}\n", center.name, prompt);
        if c.include[4] {
            c.append(&format!(
                "\n{} {}: {}\n",
                self.lang.text("Macro profile", "宏配置"),
                ["A", "B", "C"][self.profiles.selected],
                self.defines
            ));
        }
        for layer in 1..=c.depth {
            for dir in BOTH {
                if !c.include[dir.slot()] {
                    continue;
                }
                for i in crate::diagram::visible_nodes(&self.graph, dir) {
                    let b = &self.graph.nodes[i];
                    if b.depth != layer {
                        continue;
                    }
                    if b.call_site
                        || !b.alternatives.is_empty()
                        || b.is_macro
                        || !self.index.includes(&b.hit.place.path)
                    {
                        c.skipped += 1;
                        continue;
                    }
                    c.add(
                        b.hit.place.clone(),
                        if dir == Direction::In {
                            Kind::Caller
                        } else {
                            Kind::Callee
                        },
                    );
                }
            }
        }
        self.next_context();
    }
    fn next_context(&mut self) {
        while let Some(part) = self.context.queue.front().cloned() {
            if self.context.text.len() + 128 >= MAX_BYTES {
                self.context.skipped += self.context.queue.len();
                self.context.queue.clear();
                break;
            }
            let path = &part.at.path;
            if self.index.authorized && self.index.includes(path) && !self.index.denied {
                // Even a pinned cache may lag the host's unsaved editor.
                self.ask(
                    "winc/readFile",
                    json!({"path":path,"unsaved":true}),
                    Waiting::Context(self.context.stamp, path.clone()),
                );
                self.render();
                return;
            }
            if let Some(d) = by_path(&self.docs, path) {
                let mut copy = Doc::new(path, &d.lang, d.text.clone(), d.revision);
                copy.parse();
                self.consume_context(path, Some(&copy));
            } else {
                self.consume_context(path, None);
            }
        }
        let c = &mut self.context;
        if c.count > 0 && c.include[5] {
            for b in &self.project.bookmarks {
                if !b.note.is_empty() && c.targets.iter().any(|p| same_path(&p.path, &b.place.path))
                {
                    c.append(&format!(
                        "\n- {}:{} · {}\n",
                        b.place.file(),
                        b.place.line,
                        b.note
                    ));
                }
            }
        }
        c.busy = false;
        self.render();
    }
    fn consume_context(&mut self, path: &str, d: Option<&Doc>) {
        let mut tree = None;
        // Related types/globals can enqueue new parts for this same file.
        while let Some(i) = self
            .context
            .queue
            .iter()
            .position(|p| same_path(&p.at.path, path))
        {
            let part = self.context.queue.remove(i).unwrap();
            let center = part.kind == Kind::Center;
            if let Some(d) = d {
                self.context_part(d, part, &mut tree);
            } else {
                self.context.skipped += 1;
            }
            if center && self.context.count == 0 {
                self.context.queue.clear();
                self.context.text.clear();
                return;
            }
        }
    }
    pub(super) fn context_reply(&mut self, stamp: u64, path: &str, r: &Value) {
        if !self.context.open
            || !self.context.busy
            || stamp != self.context.stamp
            || self
                .context
                .queue
                .front()
                .is_none_or(|p| !same_path(&p.at.path, path))
        {
            return;
        }
        let d = r["text"]
            .as_str()
            .filter(|s| s.len() <= MAX_TEXT)
            .map(|text| {
                let mut d = Doc::new(
                    path,
                    crate::index::language(std::path::Path::new(path)).unwrap_or("c"),
                    text.trim_start_matches('\u{feff}').into(),
                    0,
                );
                d.parse();
                d
            });
        self.consume_context(path, d.as_ref());
        self.next_context();
    }
    pub(super) fn context_click(&mut self, id: &str) -> bool {
        if id == "context" && self.graph.center.is_some() {
            self.switch_task(Task::Analysis);
            self.context = Context {
                open: true,
                depth: 1,
                include: [true, true, false, false, false, false],
                ..Default::default()
            };
            self.render();
            return true;
        }
        if !self.context.open {
            return false;
        }
        match id {
            "context-close" => self.close_context(),
            "context-build" => {
                self.prepare_context();
                return true;
            }
            "context-depth" => {
                self.invalidate_context();
                self.context.depth = self.context.depth % 4 + 1;
            }
            "context-cancel" => self.invalidate_context(),
            _ if id.starts_with("context-option-") => {
                if let Ok(i) = id[15..].parse::<usize>()
                    && i < 6
                {
                    self.invalidate_context();
                    self.context.include[i] ^= true;
                }
            }
            _ if id.starts_with("context-copy-") => {
                let c = &mut self.context;
                if id[13..].parse().ok() == Some(c.stamp)
                    && !c.busy
                    && c.epoch == self.epoch
                    && c.count > 0
                    && c.center == self.graph.center
                {
                    c.copied = Some(crate::clipboard::write(&c.text));
                }
            }
            _ => return true,
        }
        self.render();
        true
    }
    pub(super) fn context_input(&mut self, p: &Value) {
        self.invalidate_context();
        self.context.prompt = p["value"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .filter(|ch| !ch.is_control())
            .take(512)
            .collect();
        self.render();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(source: &str) -> App {
        let mut a = App::default();
        let mut d = Doc::new(r"D:\repo\demo.c", "c", source.into(), 1);
        d.parse();
        a.graph.center = Some(d.functions[0].place.clone());
        a.docs.insert(1, d);
        a.index.set_root(Some(r"D:\repo".into()));
        a.opened = true;
        a.context_click("context");
        a
    }

    #[test]
    fn local_only_center_excludes_adjacent_source_and_absolute_path() {
        let mut a = app("int entry(void){return 7;}\nvoid unrelated(void){}");
        a.index.denied = true;
        a.context_click("context-build");
        assert_eq!(a.context.count, 1);
        assert!(a.context.text.contains("return 7;"));
        assert!(!a.context.text.contains("unrelated") && !a.context.text.contains("repo"));
        assert!(a.outbox.iter().all(|r| r["method"] != "winc/readFile"));
    }

    #[test]
    fn unicode_limits_preserve_closed_fences_and_clip_notes() {
        let mut a = app(&format!("void Run(){{/* {} */}}", "汉字🚀".repeat(4000)));
        a.context_click("context-build");
        assert_eq!(a.context.skipped, 1);
        assert!(a.context.text.len() <= MAX_BYTES && a.context.text.ends_with("\n~~~\n"));
        assert!(a.context.text.contains("truncated"));
        a.context.append(&"测".repeat(MAX_BYTES));
        assert!(a.context.text.len() <= MAX_BYTES);
        assert_eq!(a.context.skipped, 2);
    }

    #[test]
    fn targets_are_deduplicated_and_bounded() {
        let mut c = Context::default();
        for line in 1..=MAX_ITEMS + 1 {
            let p = Place {
                path: "demo.c".into(),
                name: "f".into(),
                line,
                column: 1,
            };
            c.add(p.clone(), Kind::Caller);
            c.add(p, Kind::Callee);
        }
        assert_eq!(c.queue.len(), MAX_ITEMS);
        assert_eq!(c.targets.len(), MAX_ITEMS);
        assert_eq!(c.skipped, 2);
    }

    #[test]
    fn cancelled_and_superseded_reads_cannot_restore_an_old_preview() {
        let mut a = app("int Run(void){return 1;}");
        a.index.authorized = true;
        let path = a.graph.center.clone().unwrap().path;
        a.context_click("context-build");
        let old = a.context.stamp;
        a.context_click("context-cancel");
        let reply = json!({"text":"int Run(void){return 10;}"});
        a.context_reply(old, &path, &reply);
        assert!(!a.context.busy && a.context.text.is_empty());
        a.context_click("context-build");
        let current = a.context.stamp;
        a.context_reply(old, &path, &reply);
        assert!(a.context.busy && a.context.count == 0);
        a.context_reply(current, &path, &Value::Null);
        assert!(a.context.text.is_empty() && !a.context.busy && a.context.skipped > 0);
    }

    #[test]
    fn only_selected_declarations_and_current_file_notes_are_included() {
        let mut a = app(
            "typedef struct {int limit;} Config; Config cfg; int Other;\nint Run(void){return cfg.limit + cfg.limit;}",
        );
        let p = a.graph.center.clone().unwrap();
        for (path, note) in [
            (p.path.clone(), "当前备注"),
            ("D:/repo/other.c".into(), "其他备注"),
        ] {
            a.project.bookmarks.push(Bookmark {
                place: Place { path, ..p.clone() },
                note: note.into(),
                anchor: String::new(),
                moved: false,
            });
        }
        a.context_click("context-option-2");
        a.context_click("context-option-5");
        a.context_click("context-build");
        assert!(a.context.text.contains("typedef struct"));
        assert!(!a.context.text.contains("Config cfg;") && !a.context.text.contains("Other"));
        assert!(a.context.text.contains("当前备注") && !a.context.text.contains("其他备注"));
        assert_eq!(a.context.count, 2);
    }

    #[test]
    fn changed_graph_options_and_prompt_invalidate_copy() {
        let mut a = app("void entry(){}");
        a.context_click("context-build");
        let id = format!("context-copy-{}", a.context.stamp);
        a.epoch += 1;
        a.context_click(&id);
        assert!(a.context.copied.is_none());
        a.context_click("context-depth");
        assert_eq!(a.context.count, 0);
        a.context_input(&json!({"value":"测".repeat(600)}));
        assert_eq!(a.context.prompt.chars().count(), 512);
        a.context_click("context-close");
        assert!(a.context.prompt.is_empty() && a.context.text.is_empty());
        assert!(
            a.outbox
                .iter()
                .any(|r| r["method"] == "winc/setInput" && r["params"]["value"] == "")
        );
    }
}
