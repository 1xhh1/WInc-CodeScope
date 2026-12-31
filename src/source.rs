use serde_json::{Value, json};
use std::collections::BTreeMap;
use tree_sitter::{Node, Parser};

pub type Docs = BTreeMap<u64, Doc>;

#[derive(Clone, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Place {
    pub path: String,
    pub name: String,
    pub line: usize,
    pub column: usize,
}

impl Place {
    pub fn file(&self) -> &str {
        self.path.rsplit(['/', '\\']).next().unwrap_or("")
    }
    pub fn same(&self, other: &Self) -> bool {
        same_path(&self.path, &other.path)
            && self.name == other.name
            && self.line == other.line
            && self.column == other.column
    }
    pub fn detail(&self) -> String {
        format!("{}  ·  L{}", self.file(), self.line)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FunctionRole {
    #[default]
    Normal,
    Task,
    Isr,
    Alarm,
    Runnable,
}
impl FunctionRole {
    pub fn label(self, lang: crate::locale::Lang) -> &'static str {
        match self {
            Self::Normal => lang.text("Function", "函数"),
            Self::Task => lang.text("Task", "任务"),
            Self::Isr => lang.text("ISR", "中断服务"),
            Self::Alarm => lang.text("Alarm", "闹钟回调"),
            Self::Runnable => lang.text("Runnable", "可运行实体"),
        }
    }
    pub fn code(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Task => 1,
            Self::Isr => 2,
            Self::Alarm => 3,
            Self::Runnable => 4,
        }
    }
    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Task,
            2 => Self::Isr,
            3 => Self::Alarm,
            4 => Self::Runnable,
            _ => Self::Normal,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Function {
    pub place: Place,
    pub file_local: bool,
    pub role: FunctionRole,
    pub start: usize,
    pub end: usize,
    pub calls: Vec<Place>,
}

#[derive(Debug)]
pub struct Declaration {
    pub place: Place,
    pub file_local: bool,
}

#[derive(Debug)]
pub struct Doc {
    pub revision: u64,
    pub path: String,
    pub lang: String,
    pub text: String,
    pub functions: Vec<Function>,
    pub macros: Vec<Place>,
    pub declarations: Vec<Declaration>,
    pub symbols: Vec<crate::symbols::Extra>,
    pub locals: Vec<crate::symbols::Local>,
    fields: Vec<usize>,
    // Only call sites whose final name collides with libc need qualification metadata.
    pub(crate) qualified_calls: Vec<(u32, u32)>,
    guards: Vec<(usize, i32)>,
    pub(crate) lines: Vec<usize>,
    // UTF-8 byte ranges into the current snapshot.
    pub(crate) writes: BTreeMap<usize, crate::index::references::Access>,
    pub(crate) names: Vec<(usize, usize)>,
    pub dirty: bool,
}
pub const MAX_TEXT: usize = 2 * 1024 * 1024;
// Legacy embedded headers often contain typographic punctuation in comments.
// Do not guess an encoding for code, identifiers or string literals. Only
// tolerate invalid UTF-8 inside comments, preserving all ASCII code columns.
pub fn source_text(bytes: Vec<u8>, header: bool) -> Option<String> {
    if bytes.len() > MAX_TEXT || bytes.contains(&0) {
        return None;
    }
    let mut text = match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) if header => {
            let src = e.as_bytes();
            if src
                .iter()
                .any(|&b| b.is_ascii_control() && !b.is_ascii_whitespace())
            {
                return None;
            }
            let mut i = 0;
            let mut quote = None;
            while i < src.len() {
                let b = src[i];
                if !b.is_ascii() {
                    return None;
                }
                if let Some(q) = quote {
                    if b == b'\\' && src.get(i + 1).is_some_and(u8::is_ascii) {
                        i += 1;
                    } else if b == q {
                        quote = None;
                    }
                } else if matches!(b, b'\'' | b'"') {
                    quote = Some(b);
                } else if src[i..].starts_with(b"//") {
                    i += src[i..]
                        .iter()
                        .position(|&b| b == b'\n')
                        .unwrap_or(src.len() - i);
                    continue;
                } else if src[i..].starts_with(b"/*") {
                    i += src[i + 2..].windows(2).position(|w| w == b"*/")? + 4;
                    continue;
                }
                i += 1;
            }
            // One placeholder per legacy byte. No physical file is rewritten.
            let mut data = e.into_bytes();
            for byte in &mut data {
                if !byte.is_ascii() {
                    *byte = b'?';
                }
            }
            String::from_utf8(data).ok()?
        }
        _ => return None,
    };
    if text.starts_with('\u{feff}') {
        text.drain(..3);
    }
    Some(text)
}
// Winc caps non-page messages at 1 MiB. Each four-number entry is at most 26 bytes.
pub const MAX_HIGHLIGHTS: usize = 36_000;
pub const KINDS: [&str; 4] = ["string", "keyword", "number", "type"];
pub type Marks = [String; 4];

pub fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(text.match_indices('\n').map(|(n, _)| n + 1))
        .collect()
}

pub fn row<'a>(text: &'a str, starts: &[usize], line: usize) -> Option<&'a str> {
    let from = *starts.get(line.checked_sub(1)?)?;
    let end = starts.get(line).copied().unwrap_or(text.len());
    Some(text[from..end].trim_end_matches(['\r', '\n']))
}

// Center a bounded display window on the actual occurrence in generated code.
// Locations and jump columns always refer to the unabridged buffer.
pub(crate) fn source_excerpt(line: &str, byte: usize) -> String {
    excerpt_with_offset(line, byte).0
}

pub(crate) fn excerpt_with_offset(line: &str, byte: usize) -> (String, usize) {
    const LIMIT: usize = 120;
    if line.chars().nth(LIMIT).is_none() {
        return (line.to_owned(), byte);
    }
    let before = line.get(..byte).unwrap_or_default();
    let start = if before.chars().nth(80).is_some() {
        before.char_indices().rev().nth(32).map_or(0, |(i, _)| i)
    } else {
        0
    };
    let mut chars = line[start..].chars();
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(chars.by_ref().take(LIMIT));
    if chars.next().is_some() {
        out.push('…');
    }
    let offset = byte - start + if start > 0 { '…'.len_utf8() } else { 0 };
    (out, offset)
}

pub(crate) fn byte_in_line(s: &str, col: usize) -> Option<usize> {
    let n = col.checked_sub(1)?;
    if s.is_ascii() {
        return (n <= s.len()).then_some(n);
    }
    s.char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(s.len()))
        .nth(n)
}

// Index byte offsets were taken from the file on disk. The host may hand us
// the same buffer with CRLF or LF normalized, so map the offset back to a
// line in the received text before trusting it.
pub(crate) fn indexed_end_line(
    text: &str,
    end_byte: usize,
    indexed_len: Option<usize>,
) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = indexed_len?;
    if end_byte == 0 {
        return None;
    }
    if len == bytes.len() {
        return (end_byte <= bytes.len())
            .then(|| 1 + bytes[..end_byte].iter().filter(|&&b| b == b'\n').count());
    }
    if !text.contains('\r') && len == bytes.len() + text.bytes().filter(|&b| b == b'\n').count() {
        let mut indexed = 0usize;
        let mut lines = 1usize;
        for &b in bytes {
            indexed += if b == b'\n' { 2 } else { 1 };
            if indexed >= end_byte {
                return Some(lines);
            }
            if b == b'\n' {
                lines += 1;
            }
        }
        return None;
    }
    if text.contains("\r\n") && len == bytes.len() - text.matches("\r\n").count() {
        let mut indexed = 0usize;
        let mut lines = 1usize;
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
                i += 1;
                continue;
            }
            indexed += 1;
            if indexed >= end_byte {
                return Some(lines);
            }
            if bytes[i] == b'\n' {
                lines += 1;
            }
            i += 1;
        }
        return None;
    }
    None
}

pub fn coords(point: &Value) -> Option<(usize, usize)> {
    let line = point["line"].as_u64()? as usize;
    let col = point["column"].as_u64()? as usize;
    (line > 0 && col > 0).then_some((line, col))
}

pub fn units(s: &str, encoding: &str) -> usize {
    match encoding {
        "utf-8" => s.len(),
        "utf-32" => s.chars().count(),
        _ => s.encode_utf16().count(),
    }
}

pub fn scalar_column(line: &str, encoded: usize, encoding: &str) -> usize {
    let mut n = 0;
    line.chars()
        .take_while(|c| {
            n += match encoding {
                "utf-8" => c.len_utf8(),
                "utf-32" => 1,
                _ => c.len_utf16(),
            };
            n <= encoded
        })
        .count()
        + 1
}

impl Doc {
    pub fn from(p: &Value) -> Option<Self> {
        let lang = p["language"].as_str()?;
        let text = p["text"].as_str()?;
        let path = p["path"].as_str()?;
        if !matches!(lang, "rust" | "c" | "cpp") || text.len() > MAX_TEXT || path.is_empty() {
            return None;
        }
        Some(Self::new(path, lang, text.into(), p["revision"].as_u64()?))
    }
    pub fn new(path: &str, lang: &str, text: String, revision: u64) -> Self {
        Self {
            revision,
            path: path.strip_prefix(r"\\?\").unwrap_or(path).into(),
            lang: lang.into(),
            lines: line_starts(&text),
            text,
            functions: vec![],
            macros: vec![],
            declarations: vec![],
            symbols: vec![],
            locals: vec![],
            fields: vec![],
            qualified_calls: vec![],
            guards: vec![],
            names: vec![],
            writes: BTreeMap::new(),
            dirty: true,
        }
    }
    pub fn offset(&self, line: usize, col: usize) -> Option<usize> {
        Some(
            self.lines.get(line.checked_sub(1)?)?
                + byte_in_line(row(&self.text, &self.lines, line)?, col)?,
        )
    }
    pub fn prefix(&self, place: &Place) -> &str {
        self.offset(place.line, place.column)
            .map(|n| &self.text[self.lines[place.line - 1]..n])
            .unwrap_or("")
    }
    pub fn line(&self, n: usize) -> &str {
        row(&self.text, &self.lines, n).unwrap_or("")
    }

    // On a failed edit the caller drops this snapshot until a fresh one is available.
    pub fn change(&mut self, p: &Value) -> Option<()> {
        if let Some(text) = p["text"].as_str() {
            if text.len() > MAX_TEXT {
                return None;
            }
            self.text = text.into();
            self.lines = line_starts(text);
        } else {
            if p["baseRevision"].as_u64()? != self.revision {
                return None;
            }
            for edit in p["changes"].as_array()? {
                let at = |k: &str| {
                    let (l, c) = coords(&edit[k])?;
                    self.offset(l, c)
                };
                let (a, b) = (at("start")?, at("end")?);
                let s = edit["text"].as_str()?;
                if b < a || self.text.len() - (b - a) + s.len() > MAX_TEXT {
                    return None;
                }
                self.text.replace_range(a..b, s);
                self.lines = line_starts(&self.text);
            }
        }
        self.revision = p["revision"].as_u64()?;
        self.dirty = true;
        self.names.clear();
        self.writes.clear();
        self.functions.clear();
        self.macros.clear();
        self.declarations.clear();
        self.symbols.clear();
        self.locals.clear();
        self.fields.clear();
        self.qualified_calls.clear();
        self.guards.clear();
        Some(())
    }

    pub(crate) fn place(&self, node: Node, editor: bool) -> Place {
        let pos = node.start_position();
        Place {
            path: if editor {
                self.path.clone()
            } else {
                String::new()
            },
            name: self.text[node.byte_range()].into(),
            line: pos.row + 1,
            column: self.text[self.lines[pos.row]..node.start_byte()]
                .chars()
                .count()
                + 1,
        }
    }
    pub fn parse(&mut self) {
        self.parse_symbols(true);
    }

    /// The catalog owns the path once per file and needs no cursor offsets.
    pub fn parse_index(&mut self) {
        self.parse_symbols(false);
    }

    fn parse_symbols(&mut self, editor: bool) {
        if !self.dirty {
            return;
        }
        let mut parser = Parser::new();
        let language = match self.lang.as_str() {
            "rust" => tree_sitter_rust::LANGUAGE,
            "cpp" => tree_sitter_cpp::LANGUAGE,
            _ => tree_sitter_c::LANGUAGE,
        };
        if parser.set_language(&language.into()).is_err() {
            return;
        }
        let masked = (self.lang != "rust")
            .then(|| crate::c_macros::mask(&self.text))
            .flatten();
        let Some(tree) = parser.parse(masked.as_deref().unwrap_or(self.text.as_bytes()), None)
        else {
            return;
        };
        // Masked AUTOSAR wrappers still need selectable names in the editor.
        if editor && let Some(bytes) = &masked {
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] != self.text.as_bytes()[i]
                    && self.text.as_bytes()[i].is_ascii_uppercase()
                {
                    let start = i;
                    while i < bytes.len()
                        && (self.text.as_bytes()[i].is_ascii_alphanumeric()
                            || self.text.as_bytes()[i] == b'_')
                    {
                        i += 1;
                    }
                    if crate::c_macros::is_wrapper(&self.text[start..i]) {
                        self.names.push((start, i));
                    }
                } else {
                    i += 1;
                }
            }
        }
        self.dirty = false;
        let mut cursor = tree.walk();
        let mut stack: Vec<usize> = Vec::new();
        loop {
            let node = cursor.node();
            while stack
                .last()
                .is_some_and(|i| self.functions[*i].end <= node.start_byte())
            {
                stack.pop();
            }
            if node.is_named() && !node.is_missing() {
                crate::symbols::collect(self, node, editor, !stack.is_empty(), masked.as_deref());
                match node.kind() {
                    "preproc_if" | "preproc_ifdef" if editor && self.lang != "rust" => {
                        self.guards.push((node.start_position().row + 1, 1));
                        self.guards.push((node.end_position().row + 2, -1));
                    }
                    "preproc_def" | "preproc_function_def" if self.lang != "rust" => {
                        if let Some(name) = node.child_by_field_name("name")
                            && (1..=1024).contains(&name.byte_range().len())
                        {
                            self.macros.push(self.place(name, editor));
                        }
                    }
                    "function_declarator" if self.lang != "rust" => {
                        if let Some((name, owner)) = prototype(node)
                            && (1..=1024).contains(&name.byte_range().len())
                            && let Some(name) =
                                crate::c_macros::definition_name(owner, name, &self.text)
                        {
                            self.declarations.push(Declaration {
                                place: self.place(name, editor),
                                file_local: owner.kind() != "field_declaration"
                                    && has_static(
                                        owner,
                                        masked.as_deref().unwrap_or(self.text.as_bytes()),
                                    ),
                            });
                        }
                    }
                    "function_item" | "function_definition" => {
                        if let Some(name) = function_name(node)
                            .and_then(|name| {
                                if self.lang == "rust" {
                                    Some(name)
                                } else {
                                    crate::c_macros::definition_name(node, name, &self.text)
                                }
                            })
                            .filter(|n| {
                                n.end_byte() > n.start_byte() && n.byte_range().len() <= 1024
                            })
                        {
                            // Restrict file-local C/C++ implementations, but keep inline
                            // header definitions visible to including translation units.
                            let file_local = self.lang != "rust"
                                && !is_header(&self.path)
                                && has_static(
                                    node,
                                    masked.as_deref().unwrap_or(self.text.as_bytes()),
                                );
                            let role = if self.lang == "rust" {
                                FunctionRole::Normal
                            } else {
                                crate::c_macros::function_role(
                                    &self.text,
                                    node.start_byte(),
                                    name.start_byte(),
                                )
                            };
                            stack.push(self.functions.len());
                            self.functions.push(Function {
                                place: self.place(name, editor),
                                file_local,
                                role,
                                start: node.start_byte(),
                                end: node.end_byte(),
                                calls: vec![],
                            });
                        }
                    }
                    "call_expression" => {
                        if let Some(&i) = stack.last()
                            && let Some(name) = node
                                .child_by_field_name("function")
                                .and_then(call_name)
                                .filter(|n| {
                                    n.end_byte() > n.start_byte() && n.byte_range().len() <= 1024
                                })
                        {
                            let target = self.place(name, editor);
                            if self.lang != "rust"
                                && name.start_byte() > node.start_byte()
                                && crate::index::c_library::contains(&target.name)
                            {
                                let prefix = self.text[node.start_byte()..name.start_byte()].trim();
                                if name.kind() == "field_identifier"
                                    || (prefix.ends_with("::")
                                        && !matches!(
                                            prefix.trim_end_matches("::").trim(),
                                            "" | "std" | "::std"
                                        ))
                                {
                                    self.qualified_calls
                                        .push((target.line as u32, target.column as u32));
                                }
                            }
                            if self.lang == "rust" || !crate::c_macros::is_wrapper(&target.name) {
                                self.functions[i].calls.push(target);
                            }
                        }
                    }
                    "identifier"
                    | "field_identifier"
                    | "type_identifier"
                    | "shorthand_field_identifier"
                    | "namespace_identifier"
                        if editor
                            && node.end_byte() > node.start_byte()
                            && node.byte_range().len() <= 1024 =>
                    {
                        if matches!(
                            node.kind(),
                            "field_identifier" | "shorthand_field_identifier"
                        ) {
                            self.fields.push(node.start_byte());
                        }
                        self.names.push((node.start_byte(), node.end_byte()));
                        if let Some(access) = write_access(node, &self.text) {
                            self.writes.insert(node.start_byte(), access);
                        }
                    }
                    _ => (),
                }
            }
            if !matches!(
                node.kind(),
                "comment"
                    | "line_comment"
                    | "block_comment"
                    | "string_literal"
                    | "raw_string_literal"
                    | "char_literal"
            ) && cursor.goto_first_child()
            {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    self.qualified_calls.sort_unstable();
                    if editor {
                        self.guards.sort_unstable();
                        let mut depth = 0;
                        for (_, delta) in &mut self.guards {
                            depth += *delta;
                            *delta = depth;
                        }
                    }
                    if editor && masked.is_some() {
                        self.names.sort_unstable();
                        self.names.dedup();
                    }
                    return;
                }
            }
        }
    }
    pub fn condition_depth(&self, line: usize) -> i32 {
        let n = self.guards.partition_point(|&(row, _)| row <= line);
        if n == 0 { 0 } else { self.guards[n - 1].1 }
    }
    pub fn is_field(&self, start: usize) -> bool {
        self.fields.binary_search(&start).is_ok()
    }
    pub fn line_number(&self, offset: usize) -> usize {
        self.lines.partition_point(|&b| b <= offset)
    }
    pub fn enclosing(&self, line: usize, col: usize) -> Option<&Function> {
        let at = self.offset(line, col)?;
        self.functions
            .iter()
            .rev()
            .find(|f| f.start <= at && at <= f.end)
    }
    #[cfg(test)]
    pub fn word(&self, line: usize, col: usize) -> Option<&str> {
        self.word_offset(line, col).map(|(name, _)| name)
    }
    pub fn word_offset(&self, line: usize, col: usize) -> Option<(&str, usize)> {
        let n = self.offset(line, col)?;
        let i = self
            .names
            .partition_point(|(a, _)| *a <= n)
            .checked_sub(1)?;
        let (a, b) = self.names[i];
        (n <= b).then_some((&self.text[a..b], a))
    }
    pub fn colors(&self, id: u64, marks: &Marks) -> Value {
        let mut data = Vec::new();
        if marks.iter().any(|s| !s.is_empty()) {
            let (mut start, mut count, mut current) = (0, 0, 0);
            for &(a, b) in &self.names {
                let word = &self.text[a..b];
                if let Some(kind) = marks.iter().position(|s| s == word) {
                    let line = self.lines.partition_point(|n| *n <= a);
                    if line != current || start > a {
                        start = self.lines[line - 1];
                        count = 0;
                        current = line;
                    }
                    count += self.text[start..a].chars().count();
                    start = a;
                    data.extend([line, count + 1, word.chars().count(), kind]);
                    if data.len() >= 4 * MAX_HIGHLIGHTS {
                        break;
                    }
                }
            }
        }
        json!({"document":id,"revision":self.revision,"kinds":KINDS,"data":data})
    }
}

pub(crate) fn has_static(node: Node, parsed: &[u8]) -> bool {
    node.children(&mut node.walk()).any(|child| {
        child.kind() == "storage_class_specifier"
            && parsed.get(child.byte_range()) == Some(b"static")
    })
}

// Walk outwards from the function's own declarator. A pointer outside it
// belongs to the return type. A pointer inside it declares a variable.
pub(crate) fn prototype(node: Node) -> Option<(Node, Node)> {
    let mut name = node.child_by_field_name("declarator")?;
    for _ in 0..32 {
        match name.kind() {
            "identifier" | "field_identifier" => break,
            "qualified_identifier" | "template_function" | "template_method" => {
                name = name.child_by_field_name("name")?;
            }
            "parenthesized_declarator" => name = name.named_child(0)?,
            _ => return None,
        }
    }
    if !matches!(name.kind(), "identifier" | "field_identifier") || name.is_missing() {
        return None;
    }
    let mut owner = node.parent()?;
    for _ in 0..32 {
        match owner.kind() {
            "declaration" | "field_declaration" => return Some((name, owner)),
            "pointer_declarator"
            | "reference_declarator"
            | "parenthesized_declarator"
            | "attributed_declarator"
            | "function_declarator" => owner = owner.parent()?,
            _ => return None,
        }
    }
    None
}

fn function_name(mut n: Node) -> Option<Node> {
    for _ in 0..32 {
        match n.kind() {
            "identifier" | "field_identifier" | "operator_name" | "destructor_name" => {
                return Some(n);
            }
            "parenthesized_declarator" => n = n.named_child(0)?,
            _ => {
                n = n
                    .child_by_field_name("name")
                    .or_else(|| n.child_by_field_name("declarator"))?
            }
        }
    }
    None
}

fn call_name(mut n: Node) -> Option<Node> {
    for _ in 0..24 {
        n = match n.kind() {
            "identifier" | "field_identifier" => return Some(n),
            "field_expression" => n.child_by_field_name("field")?,
            "generic_function" => n.child_by_field_name("function")?,
            "scoped_identifier"
            | "qualified_identifier"
            | "template_function"
            | "template_method" => n.child_by_field_name("name")?,
            "parenthesized_expression" => n.named_child(0)?,
            _ => return None,
        };
    }
    None
}
pub fn by_path<'a>(docs: &'a Docs, path: &str) -> Option<&'a Doc> {
    docs.values().find(|d| same_path(&d.path, path))
}
pub fn same_path(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
        || (a.len() == b.len()
            && a.bytes().zip(b.bytes()).all(|(x, y)| {
                x.eq_ignore_ascii_case(&y) || matches!((x, y), (b'/', b'\\') | (b'\\', b'/'))
            }))
}
pub fn is_header(path: &str) -> bool {
    matches!(
        path.rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "h" | "hh" | "hpp" | "hxx" | "inl" | "ipp"
    )
}
#[cfg(test)]
pub fn syntax_calls(docs: &Docs, center: &Place, incoming: bool) -> Vec<Place> {
    crate::index::Index::default()
        .search(docs)
        .calls(center, incoming)
        .into_iter()
        .map(|r| r.place)
        .collect()
}

fn write_access(mut n: Node, text: &str) -> Option<crate::index::references::Access> {
    use crate::index::references::Access;
    for _ in 0..10 {
        let parent = n.parent()?;
        match parent.kind() {
            "parenthesized_expression" => n = parent,
            "field_expression" if parent.child_by_field_name("field") == Some(n) => n = parent,
            "assignment_expression" | "compound_assignment_expr"
                if parent.child_by_field_name("left") == Some(n) =>
            {
                let rhs = parent.child_by_field_name("right")?;
                return Some(if text.get(n.end_byte()..rhs.start_byte())?.trim() == "=" {
                    Access::Write
                } else {
                    Access::Both
                });
            }
            "update_expression" => return Some(Access::Both),
            "pointer_expression" | "reference_expression" => return Some(Access::Candidate),
            _ => return None,
        }
    }
    None
}
