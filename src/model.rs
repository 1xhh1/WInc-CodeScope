use crate::source::*;
use serde_json::{Value, json};
use url::Url;

#[derive(Default)]
pub struct Trail {
    pub past: Vec<Place>,
    pub future: Vec<Place>,
    pub items: Vec<(Option<usize>, Place)>,
    pub current: Option<usize>,
}
impl Trail {
    pub fn visit(&mut self, p: &Place) {
        if self.past.last().is_none_or(|x| !x.same(p)) {
            if self.past.len() == 160 {
                self.past.remove(0);
            }
            self.past.push(p.clone());
            self.future.clear();
        }
        let mut cursor = self.current;
        while let Some(i) = cursor {
            let (parent, here) = &self.items[i];
            if here.same(p) {
                self.current = Some(i);
                return;
            }
            cursor = *parent;
        }
        if let Some(i) = self
            .items
            .iter()
            .position(|(parent, x)| *parent == self.current && x.same(p))
        {
            self.current = Some(i);
            return;
        }
        if self.items.len() >= 160 {
            self.items.remove(0);
            for (parent, _) in &mut self.items {
                *parent = parent.and_then(|i| i.checked_sub(1));
            }
            self.current = self.current.and_then(|i| i.checked_sub(1));
        }
        let index = self.items.len();
        self.items.push((self.current, p.clone()));
        self.current = Some(index);
    }
    pub fn step(&mut self, forward: bool) -> Option<Place> {
        if forward {
            self.past.push(self.future.pop()?);
        } else if self.past.len() > 1 {
            self.future.push(self.past.pop()?);
        } else {
            return None;
        }
        let p = self.past.last()?.clone();
        self.current = self.items.iter().rposition(|(_, x)| x.same(&p));
        Some(p)
    }
    #[cfg(test)]
    pub fn parent(&self) -> Option<usize> {
        self.items.get(self.current?)?.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
}
impl Direction {
    pub fn method(self) -> &'static str {
        match self {
            Self::In => "callHierarchy/incomingCalls",
            Self::Out => "callHierarchy/outgoingCalls",
        }
    }
    pub fn field(self) -> &'static str {
        match self {
            Self::In => "from",
            Self::Out => "to",
        }
    }
    pub fn slot(self) -> usize {
        self as usize
    }
}
pub const BOTH: [Direction; 2] = [Direction::In, Direction::Out];

// Winc checks the supplied URI byte-for-byte. Rust-analyzer returns a
// lowercase drive. Only canonicalize a verified match for this document.
pub fn local_item(item: &Value, doc: &Doc) -> Option<Value> {
    use std::fmt::Write;
    let raw = item["uri"].as_str()?;
    let url = Url::parse(raw).ok()?;
    if url.scheme() != "file"
        || url.host().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let path = url.to_file_path().ok()?;
    let original = doc.path.strip_prefix(r"\\?\").unwrap_or(&doc.path);
    if !path
        .to_str()?
        .eq_ignore_ascii_case(&original.replace('/', "\\"))
    {
        return None;
    }
    let mut path = original.replace('\\', "/");
    let drive = path.get_mut(0..1)?;
    drive.make_ascii_uppercase();
    let mut uri = String::from("file:///");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~:".contains(&b) {
            uri.push(b as char);
        } else {
            write!(&mut uri, "%{b:02X}").ok()?;
        }
    }
    let mut copy = item.clone();
    copy["uri"] = Value::String(uri);
    Some(copy)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Via {
    pub macros: Vec<String>,
    pub expansion: String,
}
impl Via {
    pub fn label(&self) -> String {
        self.macros
            .first()
            .cloned()
            .unwrap_or_else(|| "macro".to_owned())
    }
    pub fn detail(&self) -> String {
        if self.macros.is_empty() {
            self.expansion.clone()
        } else {
            format!("{}  =>  {}", self.macros.join(" -> "), self.expansion)
        }
    }
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub place: Place,
    // Raw column retained until the corresponding file has been read.
    pub encoded: Option<(usize, String)>,
}
impl Hit {
    pub fn resolve(&mut self, line: &str) {
        if let Some((raw, enc)) = self.encoded.take() {
            self.place.column = scalar_column(line, raw, &enc);
        }
    }
    pub fn resolve_open(&mut self, docs: &Docs) {
        if let Some(d) = by_path(docs, &self.place.path) {
            self.resolve(d.line(self.place.line));
        }
    }
    pub fn local(place: Place) -> Self {
        Self {
            place,
            encoded: None,
        }
    }
    pub fn lsp(item: &Value, enc: &str, docs: &Docs) -> Option<Self> {
        let uri = Url::parse(item["uri"].as_str()?).ok()?;
        if uri.scheme() != "file" || uri.host().is_some() {
            return None;
        }
        let path = uri.to_file_path().ok()?.to_str()?.to_string();
        if path.len() > 4096 || item["name"].as_str()?.len() > 1024 {
            return None;
        }
        let start = &item["selectionRange"]["start"];
        let line = (start["line"].as_u64()? as usize).checked_add(1)?;
        let column = start["character"].as_u64()? as usize;
        let doc = by_path(docs, &path);
        let place = Place {
            name: item["name"].as_str()?.to_string(),
            path: path.clone(),
            line,
            column: doc.map_or(1, |d| scalar_column(d.line(line), column, enc)),
        };
        Some(Self {
            place,
            encoded: doc.is_none().then(|| (column, enc.to_owned())),
        })
    }
}

#[derive(Debug)]
pub struct Branch {
    pub hit: Hit,
    pub parent: Option<usize>,
    pub depth: usize,
    pub dir: Direction,
    pub children: Vec<usize>,
    pub expanded: bool,
    pub loaded: bool,
    pub looped: bool,
    pub origin: String,
    pub call_site: bool,
    pub is_macro: bool,
    pub role: FunctionRole,
    pub via: Option<Via>,
    pub indexed: bool,
    pub sites: Vec<Place>,
    pub alternatives: Vec<Place>,
}
impl Branch {
    pub fn expandable(&self, docs: &Docs) -> bool {
        !self.looped
            && !self.is_macro
            && !self.call_site
            && self.depth < MAX_DEPTH
            && (!self.loaded || !self.children.is_empty())
            && (self.indexed || by_path(docs, &self.hit.place.path).is_some())
    }
    pub fn note(&self, docs: &Docs, lang: crate::locale::Lang) -> &'static str {
        if self.is_macro {
            return "#define";
        }
        if self.looped {
            lang.text("Recursive", "递归")
        } else if !self.alternatives.is_empty() {
            lang.text("Multiple definitions", "多处定义")
        } else if self.call_site {
            lang.text("Call site", "调用点")
        } else if self.depth >= MAX_DEPTH {
            lang.text("Depth limit", "层数上限")
        } else if self.loaded && self.children.is_empty() {
            lang.text("Leaf", "无下一层")
        } else if !self.loaded && !self.origin.is_empty() {
            lang.text("Loading", "查询中")
        } else if !self.indexed && by_path(docs, &self.hit.place.path).is_none() {
            lang.text("Open to expand", "先打开再展开")
        } else {
            ""
        }
    }
}
pub const MAX_DEPTH: usize = 8;
pub const MAX_BRANCHES: usize = 420;

// The preset is the initial view for a new center. Manual edits and
// whole-tree commands belong to this graph, never to the saved preset.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Expansion {
    #[default]
    Preset,
    Manual,
    All,
}

#[derive(Default)]
pub struct Graph {
    pub center: Option<Place>,
    pub nodes: Vec<Branch>,
    pub roots: [Vec<usize>; 2],
    pub source: [String; 2],
    pub inferred: [bool; 2],
    pub clipped: bool,
    pub expansion: Expansion,
    pub auto_expanded: bool,
    pub expanding: Option<(usize, std::time::Instant)>,
}
impl Graph {
    pub fn populate(&mut self, parent: Option<usize>, dir: Direction, hits: Vec<Hit>, label: &str) {
        let mut children: Vec<usize> = vec![];
        let depth = parent.map_or(1, |i| self.nodes[i].depth + 1);
        for hit in hits {
            if self.nodes.len() >= MAX_BRANCHES || children.len() >= 80 {
                self.clipped = true;
                break;
            }
            if children
                .iter()
                .any(|&i| self.nodes[i].hit.place.same(&hit.place))
            {
                continue;
            }
            let mut cursor = parent;
            let mut looped = self.center.as_ref().is_some_and(|x| x.same(&hit.place));
            while let Some(i) = cursor {
                looped |= self.nodes[i].hit.place.same(&hit.place);
                cursor = self.nodes[i].parent;
            }
            children.push(self.nodes.len());
            self.nodes.push(Branch {
                hit,
                dir,
                parent,
                depth,
                children: vec![],
                expanded: false,
                loaded: false,
                looped,
                origin: String::new(),
                call_site: false,
                is_macro: false,
                role: FunctionRole::Normal,
                via: None,
                indexed: false,
                sites: vec![],
                alternatives: vec![],
            });
        }
        if let Some(i) = parent {
            let node = &mut self.nodes[i];
            if children.is_empty() {
                node.expanded = false;
            }
            node.children = children;
            node.loaded = true;
            node.origin = label.into();
        } else {
            self.roots[dir.slot()] = children;
            self.inferred[dir.slot()] = false;
            self.source[dir.slot()] = label.into();
        }
    }
}

// A definition can occur on several paths, even on both sides of a cycle.
// Node numbers are valid only until the next graph rebuild.
#[derive(Clone)]
pub enum PreviewTarget {
    Center,
    Branch {
        dir: Direction,
        path: Vec<Place>,
        site: Option<Place>,
    },
}

impl Graph {
    pub fn branch_path(&self, i: usize) -> Vec<Place> {
        let mut path = Vec::new();
        let mut current = Some(i);
        while let Some(i) = current {
            let node = &self.nodes[i];
            path.push(node.hit.place.clone());
            current = node.parent;
        }
        path
    }

    pub fn preview_target(&self, idx: Option<usize>) -> PreviewTarget {
        match idx {
            None => PreviewTarget::Center,
            Some(i) => PreviewTarget::Branch {
                dir: self.nodes[i].dir,
                path: self.branch_path(i),
                site: None,
            },
        }
    }
}

pub struct Preview {
    pub target: Option<PreviewTarget>,
    pub target_byte: Option<usize>,
    ui_lang: crate::locale::Lang,
    pub hit: Hit,
    pub snippet: String,
    pub lang: String,
    pub info: String,
    pub start: usize,
    pub kind: &'static str,
}
impl Preview {
    pub fn new(hit: Hit, ui_lang: crate::locale::Lang) -> Self {
        let lang = match hit.place.path.rsplit('.').next().unwrap_or_default() {
            "rs" => "rust",
            "c" | "h" => "c",
            _ => "cpp",
        };
        Self {
            ui_lang,
            target: None,
            target_byte: None,
            hit,
            lang: lang.into(),
            snippet: String::new(),
            info: ui_lang.text("Reading…", "正在读取…").into(),
            start: 0,
            kind: "symbol",
        }
    }
    pub fn fill(&mut self, text: &str, source: &str) {
        let starts = line_starts(text);
        if let Some(s) = row(text, &starts, self.hit.place.line) {
            self.hit.resolve(s);
            let p = &self.hit.place;
            let start = p.line.saturating_sub(2).max(1);
            let end = p.line.saturating_add(13).min(starts.len());
            self.start = start;
            let lines: Vec<String> = (start..=end)
                .map(|n| {
                    let line = row(text, &starts, n).unwrap_or_default();
                    if n == p.line
                        && let Some(at) = byte_in_line(line, p.column)
                    {
                        let (excerpt, offset) = excerpt_with_offset(line, at);
                        self.target_byte = Some(offset);
                        excerpt
                    } else {
                        source_excerpt(line, 0)
                    }
                })
                .collect();
            self.snippet = lines.join("\n");
            self.info = format!("{source}  ·  L{start}–{end}");
        } else {
            self.info = self
                .ui_lang
                .text(
                    "Location changed. Refresh the graph.",
                    "位置已变更，请刷新调用图",
                )
                .into();
        }
    }
}

pub fn event(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","method":method,"params":params})
}
