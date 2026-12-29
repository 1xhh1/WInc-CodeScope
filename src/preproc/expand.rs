use super::*;
use crate::source::{MAX_TEXT, is_header, source_text};
use std::io::Read;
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

struct Resolver<'a> {
    index: &'a Index,
    docs: &'a Docs,
    origin: &'a str,
    files: HashMap<String, String>,
    known: HashMap<String, Option<Definition>>,
    stack: HashSet<String>,
    budget: usize,
    partial: bool,
}
impl Resolver<'_> {
    fn read(&mut self, p: &Place) -> Option<Definition> {
        if let Some(d) = by_path(self.docs, &p.path) {
            return read_definition(&d.text, p);
        }
        if !self.files.contains_key(&p.path) {
            if self.files.len() >= 8 {
                return None;
            }
            let path = self.index.jump_path(&p.path)?;
            let mut bytes = Vec::new();
            std::fs::File::open(path)
                .ok()?
                .take(MAX_TEXT as u64 + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            let text = source_text(bytes, is_header(&p.path))?;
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
        let defs = self.index.search(self.docs).macro_defs(name, self.origin);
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
        let sites = index.search(docs).macro_defs(name, &doc.path);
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
            index,
            docs,
            origin: &doc.path,
            known: HashMap::new(),
            files: HashMap::new(),
            stack: HashSet::new(),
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
        let input = if def.params.is_some() {
            let part = &doc.text[offset..];
            let mut end = part.len().min(MAX_CHARS);
            while !part.is_char_boundary(end) {
                end -= 1;
            }
            let mut source = String::new();
            let mut block = false;
            let mut found = None;
            for row in part[..end].lines().take(60) {
                source.push_str(&clean(row.trim_end_matches('\\'), &mut block));
                source.push(' ');
                if let Some(t) = tokens(&source)
                    && let Some((_, n)) = arguments(&t, 1)
                {
                    found = Some(t[..n].to_vec());
                    break;
                }
            }
            let Some(t) = found else {
                return Some(view);
            };
            t
        } else {
            vec![name.to_owned()]
        };
        r.known.insert(name.into(), Some(def));
        view.expanded = r.expand(&input, 0).map(|t| display(&t));
        view.partial = r.partial || view.expanded.is_none();
        Some(view)
    }
}
