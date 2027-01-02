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

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
// Bound automatic traversal, never the set of results for one function.
// Stop between complete sibling groups. Manual exploration remains available.
pub const MAX_BRANCHES: usize = 8192;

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
        let mut seen = std::collections::HashSet::new();
        for hit in hits {
            let p = &hit.place;
            if !seen.insert((
                p.path.replace('/', "\\").to_ascii_lowercase(),
                p.line,
                p.column,
                p.name.clone(),
            )) {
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

// Keep a function preview bounded even for generated files with huge bodies.
pub const MAX_PREVIEW_LINES: usize = 400;

fn conditional(op: &str) -> bool {
    matches!(
        op,
        "if" | "ifdef" | "ifndef" | "elif" | "elifdef" | "elifndef" | "else" | "endif"
    )
}

// A #define's physical line range, including backslash continuation lines.
// Conditional directives end the scan so a stray continuation cannot pull a
// #if/#else/#endif block into the preview.
fn macro_extent(text: &str, starts: &[usize], p: &Place) -> Option<(usize, usize)> {
    let line = row(text, starts, p.line)?.trim_start_matches('\u{feff}');
    let (op, rest) = crate::preproc::directive(line);
    if op != "define" {
        return None;
    }
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    if rest.get(..end) != Some(p.name.as_str()) {
        return None;
    }
    let total = starts.len();
    let mut end = p.line;
    while end < total
        && end - p.line + 1 < MAX_PREVIEW_LINES
        && row(text, starts, end).is_some_and(|line| line.ends_with('\\'))
    {
        let next = end + 1;
        let (op, _) = crate::preproc::directive(
            row(text, starts, next)
                .unwrap_or_default()
                .trim_start_matches('\u{feff}')
                .trim_start(),
        );
        if conditional(op) {
            break;
        }
        end = next;
    }
    Some((p.line, end))
}

// Innermost enclosing #if/#ifdef/#ifndef/#elif/#else branch for a line,
// returning the opening directive's inclusive physical line span.
fn enclosing_condition(text: &str, target: usize) -> Option<(usize, usize)> {
    let mut lines = text.split('\n').peekable();
    let mut block = false;
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut at = 0usize;
    while let Some(first) = lines.next() {
        let start = at + 1;
        let mut logical = first.trim_end_matches('\r').to_owned();
        let mut end = start;
        while logical.ends_with('\\') {
            let Some(&next) = lines.peek() else { break };
            let trimmed = next
                .trim_end_matches('\r')
                .trim_start_matches('\u{feff}')
                .trim_start();
            let (op, _) = crate::preproc::directive(trimmed);
            if conditional(op) {
                break;
            }
            logical.pop();
            logical.push_str(next.trim_end_matches('\r'));
            lines.next();
            end += 1;
        }
        at = end;
        let trimmed = logical.trim_start_matches('\u{feff}').trim_start();
        let code;
        let source = if block || logical.contains("/*") {
            code = crate::preproc::clean(&logical, &mut block);
            code.as_str()
        } else if trimmed.starts_with('#') {
            trimmed
        } else {
            ""
        };
        let (op, _) = crate::preproc::directive(source);
        match op {
            "if" | "ifdef" | "ifndef" => stack.push((start, end)),
            "elif" | "elifdef" | "elifndef" | "else" => {
                if let Some(top) = stack.last_mut() {
                    *top = (start, end);
                }
            }
            "endif" => {
                stack.pop();
            }
            _ => (),
        }
        if target >= start && target <= end {
            return stack.last().copied();
        }
    }
    None
}

// The branch-switching or closing directive group directly after a line.
fn closing_directive(text: &str, starts: &[usize], line: usize) -> Option<(usize, usize)> {
    let total = starts.len();
    let line = (line <= total).then_some(line)?;
    let (op, _) = crate::preproc::directive(
        row(text, starts, line)
            .unwrap_or_default()
            .trim_start_matches('\u{feff}')
            .trim_start(),
    );
    if !matches!(op, "elif" | "elifdef" | "elifndef" | "else" | "endif") {
        return None;
    }
    let mut end = line;
    while end < total
        && end - line + 1 < MAX_PREVIEW_LINES
        && row(text, starts, end).is_some_and(|line| line.ends_with('\\'))
    {
        let next = end + 1;
        let (op, _) = crate::preproc::directive(
            row(text, starts, next)
                .unwrap_or_default()
                .trim_start_matches('\u{feff}')
                .trim_start(),
        );
        if conditional(op) {
            break;
        }
        end = next;
    }
    Some((line, end))
}

// An eye can show a different file than the active editor. Keep the
// workspace snapshot scoped to this preview, never in the editor overlay.
pub enum PreviewSource {
    Buffer { id: u64, revision: u64 },
    File { doc: Box<Doc>, editor: Option<u64> },
}

pub struct SelectedSymbol {
    pub at: Place,
    pub offset: usize,
    pub matches: Vec<usize>,
    pub kind: &'static str,
    pub ty: Option<String>,
    pub target: Option<Place>,
    pub owner: Option<Place>,
    pub stamp: u64,
}

pub struct Preview {
    pub selection: Option<SelectedSymbol>,
    pub target: Option<PreviewTarget>,
    pub target_byte: Option<usize>,
    ui_lang: crate::locale::Lang,
    pub hit: Hit,
    pub snippet: String,
    pub source: Option<PreviewSource>,
    pub info: String,
    pub start: usize,
    pub kind: &'static str,
}
impl Preview {
    pub fn new(hit: Hit, ui_lang: crate::locale::Lang) -> Self {
        Self {
            ui_lang,
            target: None,
            selection: None,
            target_byte: None,
            hit,
            source: None,
            snippet: String::new(),
            info: ui_lang.text("Reading…", "正在读取…").into(),
            start: 0,
            kind: "symbol",
        }
    }
    pub fn function_end(&self, doc: &Doc) -> Option<usize> {
        let p = &self.hit.place;
        let f = doc
            .functions
            .iter()
            .filter(|f| f.place.name == p.name && f.place.line == p.line)
            .min_by_key(|f| f.place.column.abs_diff(p.column))?;
        Some(doc.line_number(f.end.saturating_sub(1)))
    }

    pub fn document<'a>(&'a self, docs: &'a Docs) -> Option<&'a Doc> {
        let path = &self.hit.place.path;
        let doc = match self.source.as_ref()? {
            PreviewSource::Buffer { id, revision } => {
                let d = docs.get(id)?;
                (d.revision == *revision && same_path(path, &d.path)).then_some(d)?
            }
            PreviewSource::File { doc: d, .. } => {
                // An editor snapshot that arrived after readFile takes precedence.
                match by_path(docs, path) {
                    Some(open) => (open.text == d.text).then_some(open)?,
                    None => d.as_ref(),
                }
            }
        };
        (!doc.dirty && doc.lang != "rust").then_some(doc)
    }

    // Excerpts preserve raw tabs. Only the target line may have a leading
    // ellipsis. Align it using the original and displayed UTF-8 target offsets.
    pub fn line_origin(&self, doc: &Doc, line: usize) -> Option<usize> {
        if line == self.hit.place.line
            && let Some(target) = self.target_byte
        {
            doc.offset(line, self.hit.place.column)?.checked_sub(target)
        } else {
            doc.lines.get(line.checked_sub(1)?).copied()
        }
    }

    pub fn symbol(&self, doc: &Doc, offset: usize) -> Option<Place> {
        let i = doc.names.binary_search_by_key(&offset, |&(a, _)| a).ok()?;
        let (start, end) = doc.names[i];
        let line = doc.line_number(start);
        let shown = self.snippet.lines().nth(line.checked_sub(self.start)?)?;
        let relative = start.checked_sub(self.line_origin(doc, line)?)?;
        let name = doc.text.get(start..end)?;
        (shown.get(relative..relative + name.len())? == name).then(|| Place {
            path: doc.path.clone(),
            name: name.to_owned(),
            line,
            column: doc.text[doc.lines[line - 1]..start].chars().count() + 1,
        })
    }

    pub fn fill(&mut self, text: &str, source: &str, end_line: Option<usize>) {
        let starts = line_starts(text);
        if let Some(s) = row(text, &starts, self.hit.place.line) {
            self.hit.resolve(s);
            let p = &self.hit.place;
            let (mut start, mut end) = (
                p.line.saturating_sub(2).max(1),
                p.line.saturating_add(13).min(starts.len()),
            );
            if let Some((def_start, def_end)) = macro_extent(text, &starts, p) {
                start = def_start;
                end = def_end;
                let guard = enclosing_condition(text, p.line)
                    .filter(|&(_, open_end)| open_end + 1 == def_start);
                if let Some((open_start, _)) = guard {
                    start = open_start;
                    if let Some((_, close_end)) = closing_directive(text, &starts, def_end + 1) {
                        end = close_end;
                    }
                }
            } else if let Some(last) = end_line
                && last >= p.line
            {
                end = end.max(last.min(starts.len()));
            }
            let requested = end;
            end = end.min(start.saturating_add(MAX_PREVIEW_LINES - 1));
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
            self.info = format!(
                "{source}  ·  L{start}–{end}{}",
                if end < requested { "…" } else { "" }
            );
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
