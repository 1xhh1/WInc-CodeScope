use super::*;
use crate::source::{MAX_TEXT, is_header, source_text};
use std::io::Read;
use std::sync::Arc;
const MAX_CHARS: usize = 8192;
const MAX_NODES: usize = 4096;

#[derive(Clone)]
struct Definition {
    raw: String,
    params: Option<Vec<String>>,
    body: Vec<String>,
}
fn parse(line: &str, name: &str) -> Option<Definition> {
    let mut block = false;
    let code = clean(&line.replace("\\\r\n", "").replace("\\\n", ""), &mut block);
    let (op, rest) = directive(&code);
    if op != "define" {
        return None;
    }
    let mut tail = rest.strip_prefix(name)?;
    if tail.starts_with(|c: char| c == '_' || c.is_alphanumeric()) {
        return None;
    }
    let params = if let Some(args) = tail.strip_prefix('(') {
        let (list, r) = args.split_once(')')?;
        tail = r;
        let mut fields = Vec::new();
        if !list.trim().is_empty() {
            for field in list.split(',').map(str::trim) {
                if !ident(field) && field != "..." {
                    return None;
                }
                fields.push(field.to_owned());
            }
        }
        Some(fields)
    } else {
        None
    };
    Some(Definition {
        raw: line.trim().to_owned(),
        params,
        body: tokens(tail)?,
    })
}

fn read_definition(text: &str, p: &Place) -> Option<Definition> {
    let mut lines = text
        .trim_start_matches('\u{feff}')
        .lines()
        .skip(p.line.checked_sub(1)?);
    let mut line = String::new();
    for _ in 0..100 {
        let current = lines.next()?;
        if line.len() + current.len() > MAX_CHARS {
            return None;
        }
        line.push_str(current);
        if !current.ends_with('\\') {
            return parse(&line, &p.name);
        }
        line.push('\n');
    }
    None
}

fn arguments(t: &[String], at: usize) -> Option<(Vec<Vec<String>>, usize)> {
    if t.get(at)? != "(" {
        return None;
    }
    let mut depth = 0;
    let mut args = vec![];
    let mut start = at + 1;
    for (i, x) in t.iter().enumerate().skip(start) {
        match x.as_str() {
            "(" => depth += 1,
            ")" if depth > 0 => depth -= 1,
            ")" => {
                if i > start || !args.is_empty() {
                    args.push(t[start..i].to_vec());
                }
                return Some((args, i + 1));
            }
            "," if depth == 0 => {
                args.push(t[start..i].to_vec());
                start = i + 1;
            }
            _ => (),
        }
    }
    None
}
fn display(t: &[String]) -> String {
    let mut out = String::new();
    let mut prev = "";
    for word in t {
        if !prev.is_empty()
            && !matches!(word.as_str(), ")" | "," | "]" | ";" | "." | "->")
            && !matches!(prev, "(" | "[" | "." | "->" | "!" | "~")
            && !(word == "(" && ident(prev))
        {
            out.push(' ');
        }
        out.push_str(word);
        prev = word;
    }
    out
}
fn substitute(
    def: &Definition,
    mut args: Vec<Vec<String>>,
    mut expand_arg: impl FnMut(&[String]) -> Option<Vec<String>>,
) -> Option<Vec<String>> {
    let Some(params) = &def.params else {
        return Some(def.body.clone());
    };
    if args.is_empty() && !params.is_empty() {
        args.push(vec![]);
    }
    let mut binds = HashMap::new();
    for (i, p) in params.iter().enumerate() {
        if p == "..." {
            let mut pack = Vec::new();
            for (j, a) in args.iter().skip(i).enumerate() {
                if j > 0 {
                    pack.push(",".to_owned());
                }
                pack.extend(a.iter().cloned());
            }
            binds.insert("__VA_ARGS__", pack);
        } else {
            binds.insert(p.as_str(), args.get(i)?.clone());
        }
    }
    if args.len() > params.len() && !binds.contains_key("__VA_ARGS__") {
        return None;
    }
    let mut out: Vec<String> = vec![];
    let mut bytes = 0;
    let mut paste = false;
    let mut expanded = HashMap::new();
    let mut it = def.body.iter().peekable();
    while let Some(word) = it.next() {
        if word == "##" {
            paste = true;
            continue;
        }
        let values = if word == "#" {
            let arg = binds.get(it.next()?.as_str())?;
            vec![format!("{:?}", display(arg))]
        } else if let Some(v) = binds.get(word.as_str()) {
            // Prescan ordinary arguments before suppressing recursion in the
            // replacement list. # and ## consume the original spelling.
            if paste || it.peek().is_some_and(|next| next.as_str() == "##") {
                v.clone()
            } else {
                match expanded.entry(word) {
                    std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                    std::collections::hash_map::Entry::Vacant(e) => e.insert(expand_arg(v)?),
                }
                .clone()
            }
        } else {
            vec![word.clone()]
        };
        for v in values {
            bytes += v.len();
            if bytes > MAX_CHARS || out.len() > MAX_NODES {
                return None;
            }
            if paste {
                out.last_mut()?.push_str(&v);
                paste = false;
            } else {
                out.push(v);
            }
        }
    }
    (!paste).then_some(out)
}

pub(crate) trait MacroEnv {
    fn macro_defs(&self, name: &str, origin: &str) -> Vec<Place>;
    fn read_source(&self, path: &str) -> Option<Arc<str>>;
}

pub(crate) struct IndexEnv<'a> {
    pub index: &'a Index,
    pub docs: &'a Docs,
}
impl MacroEnv for IndexEnv<'_> {
    fn macro_defs(&self, name: &str, origin: &str) -> Vec<Place> {
        self.index.search(self.docs).macro_defs(name, origin)
    }
    fn read_source(&self, path: &str) -> Option<Arc<str>> {
        if let Some(doc) = by_path(self.docs, path) {
            return Some(Arc::from(doc.text.as_str()));
        }
        let file = self.index.jump_path(path)?;
        let mut bytes = Vec::new();
        std::fs::File::open(&file)
            .ok()?
            .take(MAX_TEXT as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        source_text(bytes, is_header(path)).map(Arc::from)
    }
}

struct Resolver<'a> {
    env: &'a dyn MacroEnv,
    origin: &'a str,
    files: HashMap<String, Arc<str>>,
    known: HashMap<String, Option<Definition>>,
    stack: HashSet<String>,
    chain: Vec<String>,
    budget: usize,
    partial: bool,
}
impl Resolver<'_> {
    fn read(&mut self, p: &Place) -> Option<Definition> {
        if !self.files.contains_key(&p.path) {
            if self.files.len() >= 8 {
                return None;
            }
            let text = self.env.read_source(&p.path)?;
            self.files.insert(p.path.clone(), text);
        }
        read_definition(self.files.get(&p.path)?, p)
    }
    fn resolve(&mut self, name: &str) -> Option<Definition> {
        if let Some(def) = self.known.get(name) {
            return def.clone();
        }
        if self.known.len() > 128 {
            self.partial = true;
            return None;
        }
        let defs = self.env.macro_defs(name, self.origin);
        let def = match defs.as_slice() {
            [] => None,
            [p] => {
                let d = self.read(p);
                if d.is_none() {
                    self.partial = true;
                }
                d
            }
            _ => {
                self.partial = true;
                None
            }
        };
        self.known.insert(name.to_owned(), def.clone());
        def
    }
    fn expand(&mut self, words: &[String], depth: usize) -> Option<Vec<String>> {
        if depth > 16 {
            return None;
        }
        let mut out = vec![];
        let mut bytes = 0;
        let mut i = 0;
        while i < words.len() {
            let word = &words[i];
            i += 1;
            self.budget = self.budget.checked_sub(1)?;
            let mut replacement = None;
            if ident(word)
                && let Some(def) = self.resolve(word)
            {
                let args = if def.params.is_some() {
                    arguments(words, i)
                } else {
                    Some((vec![], i))
                };
                if let Some((args, end)) = args {
                    if self.stack.contains(word) {
                        self.partial = true;
                    } else {
                        let body = substitute(&def, args, |arg| self.expand(arg, depth + 1))?;
                        self.stack.insert(word.clone());
                        if !self.chain.contains(word) {
                            self.chain.push(word.clone());
                        }
                        replacement = Some(self.expand(&body, depth + 1)?);
                        self.stack.remove(word);
                        i = end;
                    }
                }
            }
            if let Some(replacement) = replacement {
                bytes += replacement.iter().map(String::len).sum::<usize>();
                out.extend(replacement);
            } else {
                bytes += word.len();
                out.push(word.clone());
            }
            if bytes > MAX_CHARS {
                return None;
            }
        }
        Some(out)
    }
}

fn invocation_tokens(
    doc: &Doc,
    name: &str,
    def: &Definition,
    offset: usize,
) -> Option<Vec<String>> {
    if def.params.is_none() {
        return Some(vec![name.to_owned()]);
    }
    let part = &doc.text[offset..];
    let mut end = part.len().min(MAX_CHARS);
    while !part.is_char_boundary(end) {
        end -= 1;
    }
    let mut source = String::new();
    let mut block = false;
    for row in part[..end].lines().take(60) {
        source.push_str(&clean(row.trim_end_matches('\\'), &mut block));
        source.push(' ');
        if let Some(t) = tokens(&source)
            && let Some((_, n)) = arguments(&t, 1)
        {
            return Some(t[..n].to_vec());
        }
    }
    None
}

#[derive(Default, Debug, PartialEq)]
pub struct Inspector {
    pub sites: Vec<Place>,
    pub selected: usize,
    pub raw: String,
    pub expanded: Option<String>,
    pub partial: bool,
}
impl Inspector {
    pub fn inspect(
        index: &Index,
        docs: &Docs,
        doc: &Doc,
        line: usize,
        col: usize,
        choice: Option<usize>,
    ) -> Option<Self> {
        if doc.lang == "rust" {
            return None;
        }
        let (name, offset) = doc.word_offset(line, col)?;
        let env = IndexEnv { index, docs };
        let sites = env.macro_defs(name, &doc.path);
        if sites.is_empty() {
            return None;
        }
        let mut view = Self {
            sites,
            ..Default::default()
        };
        if view.sites.len() > 1 && choice.is_none() {
            return Some(view);
        }
        view.selected = choice.unwrap_or_default();
        let mut r = Resolver {
            env: &env,
            origin: &doc.path,
            known: HashMap::new(),
            files: HashMap::new(),
            stack: HashSet::new(),
            chain: Vec::new(),
            budget: MAX_NODES,
            partial: false,
        };
        let def = match r.read(view.sites.get(view.selected)?) {
            Some(d) => d,
            None => {
                view.partial = true;
                return Some(view);
            }
        };
        view.raw.clone_from(&def.raw);
        if view
            .sites
            .iter()
            .any(|p| same_path(&p.path, &doc.path) && p.line == line)
        {
            return Some(view);
        }
        let Some(input) = invocation_tokens(doc, name, &def, offset) else {
            return Some(view);
        };
        r.known.insert(name.into(), Some(def));
        view.expanded = r.expand(&input, 0).map(|t| display(&t));
        view.partial = r.partial || view.expanded.is_none();
        Some(view)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Expansion {
    pub text: String,
    pub macros: Vec<String>,
}

fn expand_named(
    env: &dyn MacroEnv,
    doc: &Doc,
    name: &str,
    offset: usize,
    line: usize,
) -> Option<Expansion> {
    let sites = env.macro_defs(name, &doc.path);
    if sites.len() != 1 || (same_path(&sites[0].path, &doc.path) && sites[0].line == line) {
        return None;
    }
    let mut r = Resolver {
        env,
        origin: &doc.path,
        known: HashMap::new(),
        files: HashMap::new(),
        stack: HashSet::new(),
        chain: Vec::new(),
        budget: MAX_NODES,
        partial: false,
    };
    let def = r.read(&sites[0])?;
    let input = invocation_tokens(doc, name, &def, offset)?;
    r.known.insert(name.to_owned(), Some(def));
    let tokens = r.expand(&input, 0)?;
    if r.chain.is_empty() {
        r.chain.push(name.to_owned());
    }
    Some(Expansion {
        text: display(&tokens),
        macros: r.chain,
    })
}

/// Expand a macro call using its recorded source position without requiring
/// editor-only identifier tables.
pub(crate) fn expand_call(env: &dyn MacroEnv, doc: &Doc, call: &Place) -> Option<Expansion> {
    if doc.lang == "rust" {
        return None;
    }
    let offset = doc.offset(call.line, call.column)?;
    expand_named(env, doc, &call.name, offset, call.line)
}

fn reserved_call_name(name: &str) -> bool {
    matches!(
        name,
        "if" | "else"
            | "for"
            | "while"
            | "do"
            | "switch"
            | "case"
            | "default"
            | "return"
            | "sizeof"
            | "alignof"
            | "decltype"
            | "typeof"
            | "__typeof__"
            | "_Generic"
            | "defined"
            | "offsetof"
            | "__attribute__"
            | "__attribute"
            | "__declspec"
            | "static_assert"
            | "_Static_assert"
    ) || name.starts_with("__builtin_")
}

/// Extract function-like call names from an expanded macro replacement.
pub(crate) fn called_names(expanded: &str) -> Vec<String> {
    let Some(tokens) = tokens(expanded) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for pair in tokens.windows(2) {
        let name = &pair[0];
        if pair[1] == "("
            && ident(name)
            && !reserved_call_name(name)
            && !name.starts_with("__")
            && !out.contains(name)
        {
            out.push(name.clone());
            if out.len() >= 16 {
                break;
            }
        }
    }
    out
}
