//! Explicit, cancellable reference queries over the current index.
//! Never cache source lines or keep parsed trees after scanning a file.
use super::*;
use crate::symbols::Extra;
use std::sync::mpsc::TryRecvError;
use tree_sitter::{Node, Parser, Tree};
pub mod flow;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Access {
    Read,
    Write,
    Both,
    Definition,
    Candidate,
    Call,
    Macro,
    Unresolved,
    Step(usize),
    Entry,
}
pub struct Row {
    pub place: Place,
    pub access: Access,
    pub function: Option<Place>,
    pub site: Option<Place>,
    // The resolved definition may differ from the invocation token (a macro).
    pub call_target: Option<Place>,
    pub evidence: String,
    pub flow: Option<flow::Edge>,
    pub excerpt: String,
}
impl Row {
    pub fn new(place: Place, access: Access) -> Self {
        Self {
            place,
            access,
            function: None,
            site: None,
            call_target: None,
            evidence: String::new(),
            flow: None,
            excerpt: String::new(),
        }
    }
}

#[derive(Default)]
pub struct Report {
    pub rows: Vec<Row>,
    pub partial: bool,
    pub examined: usize,
}
pub struct Job {
    pub(crate) stop: Arc<AtomicBool>,
    pub rx: Receiver<Report>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Job {
    pub fn poll(&self) -> Option<Report> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(_) => Some(Report {
                partial: true,
                ..Default::default()
            }),
        }
    }
}

impl Doc {
    pub(crate) fn binding(&self, name: &str, offset: usize) -> Option<&Extra> {
        self.locals
            .iter()
            .filter(|l| l.scope.contains(&offset) && l.symbol.place.name == name)
            .max_by_key(|l| l.scope.start)
            .map(|l| &l.symbol)
    }
    fn private_name(&self, name: &str) -> bool {
        self.functions
            .iter()
            .any(|f| f.file_local && f.place.name == name)
            || self
                .symbols
                .iter()
                .any(|x| x.file_local && x.place.name == name)
            || self
                .declarations
                .iter()
                .any(|x| x.file_local && x.place.name == name)
    }
    pub fn member_key(&self, name: &str, offset: usize) -> Option<String> {
        self.member_key_in(name, offset, None)
    }
    pub(crate) fn member_key_in(
        &self,
        name: &str,
        offset: usize,
        tree: Option<&Tree>,
    ) -> Option<String> {
        if !self.is_field(offset) {
            return None;
        }
        if let Some(field) = self.symbols.iter().find(|x| {
            x.place.name.ends_with(&format!(".{name}"))
                && self.offset(x.place.line, x.place.column) == Some(offset)
        }) {
            return Some(field.place.name.clone());
        }
        let (owner, fields) = match tree {
            Some(t) => self.member_chain_in(offset, t)?,
            None => self.member_chain(offset)?,
        };
        let mut owner = owner;
        for field in &fields[..fields.len().saturating_sub(1)] {
            let key = format!("{owner}.{field}");
            let ty = self
                .symbols
                .iter()
                .find(|x| x.place.name == key)
                .and_then(|x| x.ty.as_deref())
                .and_then(normalized_type)?;
            owner = ty;
        }
        Some(format!("{owner}.{name}"))
    }

    pub(crate) fn member_chain(&self, offset: usize) -> Option<(String, Vec<String>)> {
        self.member_chain_in(offset, &parse_tree(self)?)
    }
    pub(crate) fn member_chain_in(
        &self,
        offset: usize,
        tree: &Tree,
    ) -> Option<(String, Vec<String>)> {
        let field = tree
            .root_node()
            .named_descendant_for_byte_range(offset, offset + 1)?;
        if field.kind() != "field_identifier" || field.start_byte() != offset {
            return None;
        }
        let expression = field.parent().filter(|n| n.kind() == "field_expression")?;
        expression_chain(self, tree, expression)
    }
}

pub(crate) fn parse_tree(doc: &Doc) -> Option<Tree> {
    let mut parser = Parser::new();
    let language = match doc.lang.as_str() {
        "cpp" => tree_sitter_cpp::LANGUAGE,
        "rust" => tree_sitter_rust::LANGUAGE,
        _ => tree_sitter_c::LANGUAGE,
    };
    parser.set_language(&language.into()).ok()?;
    parser.parse(doc.text.as_bytes(), None)
}

fn normalized_type(raw: &str) -> Option<String> {
    let mut words = raw
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
        .filter(|w| {
            !matches!(
                *w,
                "const" | "volatile" | "restrict" | "struct" | "class" | "union" | "enum"
            )
        })
        .collect::<Vec<_>>();
    words.pop().map(str::to_owned)
}

fn expression_chain(doc: &Doc, tree: &Tree, node: Node) -> Option<(String, Vec<String>)> {
    match node.kind() {
        "field_expression" => {
            let argument = node.child_by_field_name("argument")?;
            let field = node.child_by_field_name("field")?;
            let (owner, mut fields) = expression_chain(doc, tree, argument)?;
            fields.push(doc.text.get(field.byte_range())?.to_owned());
            Some((owner, fields))
        }
        "subscript_expression" => node
            .child_by_field_name("argument")
            .and_then(|n| expression_chain(doc, tree, n)),
        "parenthesized_expression" => node
            .named_child(0)
            .and_then(|n| expression_chain(doc, tree, n)),
        "cast_expression" => node
            .child_by_field_name("type")
            .and_then(|n| normalized_type(doc.text.get(n.byte_range())?))
            .and_then(|ty| canonical_type(doc, tree, &ty))
            .map(|ty| (ty, Vec::new())),
        "pointer_expression" | "unary_expression" | "update_expression" => node
            .child_by_field_name("argument")
            .and_then(|n| expression_chain(doc, tree, n)),
        "identifier" | "field_identifier" => {
            let name = doc.text.get(node.byte_range())?;
            let ty = doc
                .binding(name, node.start_byte())
                .and_then(|x| x.ty.as_deref())
                .and_then(normalized_type)
                .and_then(|ty| canonical_type(doc, tree, &ty))
                .or_else(|| {
                    doc.symbols
                        .iter()
                        .find(|x| x.place.name == name)
                        .and_then(|x| x.ty.as_deref())
                        .and_then(normalized_type)
                        .and_then(|ty| canonical_type(doc, tree, &ty))
                })
                .or_else(|| {
                    doc.symbols
                        .iter()
                        .any(|x| x.place.name.starts_with(&format!("{name}.")))
                        .then(|| name.to_owned())
                })
                .unwrap_or_else(|| name.to_owned());
            Some((ty, Vec::new()))
        }
        _ => node
            .named_child(0)
            .and_then(|n| expression_chain(doc, tree, n)),
    }
}

fn canonical_type(doc: &Doc, tree: &Tree, ty: &str) -> Option<String> {
    if doc
        .symbols
        .iter()
        .any(|x| x.place.name.starts_with(&format!("{ty}.")))
    {
        return Some(ty.to_owned());
    }
    fn find_alias(doc: &Doc, node: Node, alias: &str) -> Option<String> {
        if node.kind() == "type_definition"
            && node
                .children_by_field_name("declarator", &mut node.walk())
                .any(|n| doc.text.get(n.byte_range()) == Some(alias))
        {
            let ty = node.child_by_field_name("type")?;
            if let Some(name) = ty.child_by_field_name("name") {
                return doc.text.get(name.byte_range()).map(str::to_owned);
            }
            return Some(alias.to_owned());
        }
        for child in node.named_children(&mut node.walk()) {
            if let Some(found) = find_alias(doc, child, alias) {
                return Some(found);
            }
        }
        None
    }
    find_alias(doc, tree.root_node(), ty).or_else(|| Some(ty.to_owned()))
}

struct Target {
    path: String,
    name: String,
    local: Option<Place>,
    private: bool,
    field: bool,
    owner: Option<String>,
    ambiguous: bool,
}
impl Target {
    fn at(d: &Doc, line: usize, col: usize) -> Option<Self> {
        let (word, offset) = d.word_offset(line, col)?;
        let field = d.is_field(offset);
        let local = (!field)
            .then(|| d.binding(word, offset))
            .flatten()
            .map(|s| s.place.clone());
        Some(Self {
            path: d.path.clone(),
            name: word.into(),
            local,
            private: !field && d.private_name(word),
            field,
            owner: d.member_key(word, offset),
            ambiguous: false,
        })
    }
    fn accepts(&self, path: &str) -> bool {
        same_path(&self.path, path)
            || (self.local.is_none()
                && !self.private
                && (language(Path::new(&self.path)) == Some("rust"))
                    == (language(Path::new(path)) == Some("rust")))
    }
    #[cfg(test)]
    fn collect(&self, d: &Doc, report: &mut Report) {
        self.scan(d, report, None);
    }
    fn scan(&self, d: &Doc, report: &mut Report, mode: Option<&flow::Options>) {
        if !self.accepts(&d.path)
            || (!same_path(&self.path, &d.path) && !self.field && d.private_name(&self.name))
        {
            return;
        }
        let tree = (mode.is_some() || self.field)
            .then(|| parse_tree(d))
            .flatten();
        if mode.is_some() && tree.is_none() {
            report.partial = true;
            return;
        }
        let conditions = mode
            .and_then(|m| m.flags.as_deref())
            .filter(|_| d.text.contains('#'))
            .map(|f| crate::preproc::Branches::analyze(&d.text, f));
        let defs: HashSet<_> = d
            .symbols
            .iter()
            .map(|x| &x.place)
            .chain(d.macros.iter())
            .chain(d.functions.iter().map(|x| &x.place))
            .chain(d.declarations.iter().map(|x| &x.place))
            .map(|p| (p.line, p.column))
            .collect();
        for &(a, b) in &d.names {
            if d.text[a..b] != self.name || self.field != d.is_field(a) {
                continue;
            }
            let mut uncertain = self.ambiguous;
            let local = if self.field {
                let key = d.member_key_in(&self.name, a, tree.as_ref());
                if key.is_some() && self.owner.is_some() && key != self.owner {
                    continue;
                }
                uncertain |= key.is_none() || self.owner.is_none();
                None
            } else {
                d.binding(&self.name, a)
            };
            if self.local.as_ref() != local.map(|x| &x.place) {
                continue;
            }
            let line = d.line_number(a);
            let column = d.text[d.lines[line - 1]..a].chars().count() + 1;
            let p = Place {
                path: d.path.clone(),
                name: self.name.clone(),
                line,
                column,
            };
            let mut guarded = d.condition_depth(line) > 0;
            if let Some(branches) = &conditions {
                use crate::preproc::State;
                if branches.malformed {
                    guarded = true;
                } else {
                    match branches.lines.get(line - 1) {
                        Some(State::Off) => continue,
                        Some(State::On) => guarded = false,
                        _ => guarded = true,
                    }
                }
            }
            let kind = if uncertain || guarded {
                Access::Candidate
            } else if local.is_some_and(|s| s.place.same(&p)) || defs.contains(&(line, column)) {
                Access::Definition
            } else {
                d.writes.get(&a).copied().unwrap_or(Access::Read)
            };
            let mut row = Row::new(p, kind);
            if mode.is_some()
                && let Some(tree) = &tree
            {
                let Some(node) = tree.root_node().named_descendant_for_byte_range(a, b) else {
                    continue;
                };
                let Some((access, edge)) = flow::describe(d, node) else {
                    continue;
                };
                row.access = if kind == Access::Candidate {
                    Access::Candidate
                } else {
                    access
                };
                row.flow = Some(edge);
            }
            let source = d.line(line);
            let text = source.trim_start();
            let offset = (a - d.lines[line - 1]).saturating_sub(source.len() - text.len());
            row.excerpt = source_excerpt(text.trim_end(), offset);
            row.function = d
                .functions
                .iter()
                .rev()
                .find(|f| f.start <= a && a <= f.end)
                .map(|f| f.place.clone());
            report.rows.push(row);
            if report.rows.len() >= 2048 {
                report.partial = true;
                return;
            }
        }
    }
}
impl Index {
    pub fn references(&self, docs: &Docs, doc: &Doc, at: (usize, usize)) -> Option<(String, Job)> {
        self.query_refs(docs, doc, at, None)
    }
    pub fn query_refs(
        &self,
        docs: &Docs,
        doc: &Doc,
        at: (usize, usize),
        mode: Option<flow::Options>,
    ) -> Option<(String, Job)> {
        let mut target = Target::at(doc, at.0, at.1)?;
        if mode.is_some()
            && (doc.lang == "rust"
                || !target.field
                    && target.local.is_none()
                    && (doc.functions.iter().any(|f| f.place.name == target.name)
                        || doc.macros.iter().any(|m| m.name == target.name)))
        {
            return None;
        }
        if target.local.is_none() && !target.field {
            let search = self.search(docs);
            let p = Place {
                name: target.name.clone(),
                path: doc.path.clone(),
                line: at.0,
                column: at.1,
            };
            target.ambiguous = search.definitions(&p).len() > 1
                || search.extra_named(&doc.path, &target.name, false).len() > 1;
        }
        let name = target.owner.clone().unwrap_or_else(|| target.name.clone());
        let opened: Vec<_> = std::iter::once(doc)
            .chain(docs.values().filter(|d| !same_path(&d.path, &doc.path)))
            .filter(|d| target.accepts(&d.path))
            .map(|d| (d.path.clone(), d.lang.clone(), d.text.clone()))
            .collect();
        let table = self.table.clone();
        let root = self
            .root
            .clone()
            .filter(|_| self.authorized && self.complete);
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let job = Job {
            rx,
            stop: stop.clone(),
        };
        std::thread::spawn(move || {
            let mut report = Report::default();
            let mut shadow = HashSet::new();
            for (path, lang, text) in opened {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                shadow.insert(key(&path));
                let mut d = Doc::new(&path, &lang, text, 0);
                d.parse();
                target.scan(&d, &mut report, mode.as_ref());
                report.examined += 1;
                if report.partial {
                    break;
                }
            }
            if let Some(real) = root.and_then(|r| r.canonicalize().ok()) {
                for file in &table.files {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if report.rows.len() >= 2048 {
                        break;
                    }
                    let path = table.file_path(file);
                    if shadow.contains(table.normalized_path(file)) || !target.accepts(path) {
                        continue;
                    }
                    let p = Path::new(path);
                    let Some(text) = read_source(p, &real) else {
                        report.partial = true;
                        continue;
                    };
                    report.examined += 1;
                    if text.contains(&target.name) {
                        let mut d = Doc::new(path, language(p).unwrap_or("c"), text, 0);
                        d.parse();
                        if d.dirty {
                            report.partial = true;
                        } else {
                            target.scan(&d, &mut report, mode.as_ref());
                        }
                    }
                }
                report.partial |= table.skipped != 0;
            } else if target.local.is_none() && !target.private {
                report.partial = true;
            }
            let _ = tx.send(report);
        });
        Some((name, job))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn refs(text: &str, line: usize, col: usize) -> Vec<Access> {
        let mut d = Doc::new("D:/x.c", "c", text.into(), 0);
        d.parse();
        let target = Target::at(&d, line, col).unwrap();
        let mut r = Report::default();
        target.collect(&d, &mut r);
        r.rows.into_iter().map(|row| row.access).collect()
    }
    #[test]
    fn context_keeps_short_lines_and_the_reference_after_unicode() {
        let short = "void sensor_idleEntryHook(void) { waitForEvent(gPowerSem); }";
        let text = format!(
            "int gPowerSem;\n{short}\nvoid run() {{ /*{}*/ gPowerSem++; }}",
            "\u{6e29}\u{5ea6}".repeat(100)
        );
        let mut d = Doc::new("D:/x.c", "c", text, 0);
        d.parse();
        let mut report = Report::default();
        Target::at(&d, 1, 5).unwrap().collect(&d, &mut report);
        assert_eq!(report.rows.len(), 3);
        assert_eq!(report.rows[1].excerpt, short);
        assert_eq!(
            report.rows[2].function.as_ref().map(|p| p.name.as_str()),
            Some("run")
        );
        assert!(report.rows[2].excerpt.contains("gPowerSem++"));
        assert!(report.rows[2].excerpt.chars().count() <= 122);
    }
    #[test]
    fn member_key_resolves_struct_accesses_from_syntax_tree() {
        let text = r#"typedef struct Foo { int member; struct { int inner; } anon; } Foo;

typedef struct { int value; } Bar;

typedef struct Foo FooAlias;

void f(Foo *ptr, Foo items[4]) {
    FooAlias alias;
    alias.member = 6;
    Foo local;
    local.member = 1;
    ptr->member = 2;
    items[2].member = 3;
    local.anon.inner = 4;
    ((Foo*)ptr)->member = 5;
}
"#;
        let mut d = Doc::new("D:/x.c", "c", text.into(), 0);
        d.parse();
        let key = |needle: &str, occurrence: usize| {
            let start = d
                .text
                .match_indices(needle)
                .nth(occurrence)
                .map(|(n, _)| n)
                .unwrap();
            d.member_key(needle, start)
        };
        assert_eq!(key("member", 1).as_deref(), Some("Foo.member"));
        assert_eq!(key("member", 2).as_deref(), Some("Foo.member"));
        assert_eq!(key("member", 3).as_deref(), Some("Foo.member"));
        assert_eq!(key("member", 4).as_deref(), Some("Foo.member"));
        assert_eq!(key("member", 5).as_deref(), Some("Foo.member"));
        assert_eq!(key("inner", 0).as_deref(), Some("Foo.anon.inner"));
    }

    #[test]
    fn cpp_field_access_uses_the_same_owner_resolution() {
        let text = "struct Foo { int member; };\nvoid f() { Foo local; local.member = 1; }";
        let mut d = Doc::new("D:/x.cpp", "cpp", text.into(), 0);
        d.parse();
        let offset = d.text.rfind("member").unwrap();
        assert_eq!(
            d.member_key("member", offset).as_deref(),
            Some("Foo.member")
        );
    }

    #[test]
    fn same_named_fields_are_isolated_by_owner_type() {
        let text = r#"typedef struct { int value; } Left;
typedef struct { int value; } Right;
void f(Left *left, Right *right) {
    left->value = 1;
    right->value = 2;
}
"#;
        let mut d = Doc::new("D:/x.c", "c", text.into(), 0);
        d.parse();
        let offset = d.text.find("left->value").unwrap() + "left->".len();
        let (word, _) = d.word_offset(4, 11).unwrap();
        assert_eq!(word, "value");
        let target = Target::at(&d, 4, 11).unwrap();
        assert_eq!(target.owner.as_deref(), Some("Left.value"));
        let mut report = Report::default();
        target.collect(&d, &mut report);
        assert!(report.rows.iter().all(|row| row.place.line != 2));
        assert!(report.rows.iter().any(|row| row.place.line == 1));
        assert!(report.rows.iter().any(|row| row.place.line == 4));
        assert!(offset > 0);
    }

    #[test]
    fn lexical_writes_and_fields() {
        use Access::*;
        let s =
            "int v;\nvoid x(int v){ v=2; { int v; v++; } v+=1; f(v); /* v */ }\nvoid z(){ v++; }";
        assert_eq!(refs(s, 2, 12), [Definition, Write, Both, Read]);
        assert_eq!(refs(s, 1, 5), [Definition, Both]);
        let m = "typedef struct {int n;} A;\ntypedef struct {int n;} B;\nA a; B b;\nvoid f(){a.n=1;b.n=2;a.n++;}";
        assert_eq!(refs(m, 4, 12), [Definition, Write, Both]);
    }
}

impl Index {
    pub fn paths(
        &self,
        docs: &Docs,
        origin: Place,
        goal: String,
        conditions: Option<Arc<conditions::Conditions>>,
    ) -> Job {
        let table = self.table.clone();
        let mut view = Docs::new();
        for (id, d) in docs {
            let mut copy = Doc::new(&d.path, &d.lang, String::new(), d.revision);
            copy.functions = d.functions.clone();
            copy.macros = d.macros.clone();
            view.insert(*id, copy);
        }
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let partial = !self.complete || self.partial();
        std::thread::spawn(move || {
            let callers = EditorCallers::default();
            let search = Search::new(&table, &view).with_callers(&callers);
            let mut result = trace(&search, origin, &goal, &cancel, conditions.as_deref());
            result.partial |= partial;
            let _ = tx.send(result);
        });
        Job { stop, rx }
    }
}
fn trace(
    search: &Search,
    origin: Place,
    goal: &str,
    cancel: &AtomicBool,
    conditions: Option<&conditions::Conditions>,
) -> Report {
    let incoming = goal.is_empty();
    // The vector doubles as a FIFO and parent table. Materialize only paths
    // being displayed. Enqueue a location once even with high fan-in.
    let mut seen = HashSet::from([(key(&origin.path), origin.line, origin.column)]);
    let mut result = Report::default();
    let mut nodes = vec![(origin, None::<usize>, 1usize, None::<Place>)];
    while result.examined < nodes.len() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let i = result.examined;
        result.examined += 1;
        let (p, _, depth, _) = &nodes[i];
        let depth = *depth;
        let found = !incoming && p.name == goal;
        let mut edges = if found {
            vec![]
        } else {
            search.calls(p, incoming)
        };
        if let Some(map) = conditions {
            result.partial |= map.filter(&mut edges);
        }
        if found || incoming && edges.is_empty() {
            let mut route = Vec::with_capacity(depth);
            let mut at = Some(i);
            while let Some(j) = at {
                route.push(j);
                at = nodes[j].1;
            }
            if found {
                route.reverse();
            }
            for (step, j) in route.into_iter().enumerate() {
                let access = if incoming && step == 0 {
                    Access::Entry
                } else {
                    Access::Step(step + 1)
                };
                let mut row = Row::new(nodes[j].0.clone(), access);
                row.site.clone_from(&nodes[j].3);
                result.rows.push(row);
            }
            if found {
                break;
            }
            if result.rows.len() >= 512 {
                result.partial = true;
                break;
            }
            continue;
        }
        if depth >= 24 || edges.len() > 80 {
            result.partial = true;
        }
        if depth >= 24 {
            continue;
        }
        for edge in edges {
            if edge.unresolved || edge.is_macro || !edge.alternatives.is_empty() {
                result.partial = true;
                continue;
            }
            let next = edge.place;
            if nodes.len() >= 4096 {
                result.partial = true;
                break;
            }
            if seen.insert((key(&next.path), next.line, next.column)) {
                nodes.push((next, Some(i), depth + 1, edge.sites.into_iter().next()));
            }
        }
    }
    result
}
#[cfg(test)]
#[test]
fn shortest_path_and_entries_survive_a_cycle() {
    let mut d = Doc::new(
        "D:/a.c",
        "c",
        "void A(){B();C();} void B(){A();D();} void C(){D();} void D(){} void Start(){A();}".into(),
        0,
    );
    d.parse();
    let p = d.functions[0].place.clone();
    let docs = Docs::from([(1, d)]);
    let index = Index::default();
    let search = index.search(&docs);
    let cancel = AtomicBool::new(false);
    let path = trace(&search, p.clone(), "D", &cancel, None);
    assert_eq!(path.rows.len(), 3);
    assert_eq!(path.rows[2].place.name, "D");
    assert_eq!(path.examined, 4);
    assert_eq!(path.rows[0].place.name, "A");
    assert!(matches!(path.rows[1].place.name.as_str(), "B" | "C"));
    let entry = trace(&search, p.clone(), "", &cancel, None);
    assert_eq!(entry.rows[0].place.name, "Start");
    assert_eq!(entry.rows[1].place.name, "A");
    assert!(trace(&search, p, "Missing", &cancel, None).rows.is_empty());
}
