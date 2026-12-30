//! Search a shared, immutable catalog without blocking the plugin event loop.
use super::*;
use crate::symbols::{Extra, Kind};
use regex::RegexBuilder;
use std::collections::BinaryHeap;

pub const LIMIT: usize = 500;
pub const PAGE: usize = 100;
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub at: Place,
    pub kind: Kind,
    pub lines: usize,
    pub ty: Option<String>,
}
#[derive(Default)]
pub struct Results {
    pub rows: Vec<Row>,
    pub total: usize,
    pub error: bool,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matching {
    #[default]
    Exact,
    Prefix,
    Contains,
}
impl Matching {
    pub const ALL: [Self; 3] = [Self::Exact, Self::Prefix, Self::Contains];
}

#[derive(Default, Clone)]
pub struct Filter {
    pub matching: Matching,
    pub text: String,
    pub kind: Option<Kind>,
    pub sort: usize,
}
impl Filter {
    pub fn select_kind(&mut self, kind: Option<Kind>) {
        // A manual picker change supersedes the shorthand in the input.
        let (current, term) = self.expression();
        if current != kind && self.text.trim() != term {
            self.text = term.to_owned();
        }
        self.kind = kind;
    }
    // Strip kind syntax before deciding whether the rest is a regex or literal.
    pub fn expression(&self) -> (Option<Kind>, &str) {
        let s = self.text.trim();
        let (kind, body) = if let Some(s) = s.strip_prefix('#') {
            (Some(Kind::Macro), s)
        } else if let Some(s) = s.strip_prefix('@') {
            (Some(Kind::Type), s)
        } else if let Some(s) = s.strip_prefix('$') {
            (Some(Kind::Variable), s)
        } else if !s.starts_with('?')
            && let Some(s) = s.strip_suffix('(')
        {
            (Some(Kind::Function), s)
        } else {
            (self.kind, s)
        };
        (kind, body.trim())
    }
}

struct Query<'a> {
    literal: Option<(&'a str, Matching)>,
    words: Vec<String>,
    kind: Option<Kind>,
    regex: Option<regex::Regex>,
}
impl<'a> Query<'a> {
    fn parse(f: &'a Filter) -> Option<Self> {
        if f.text.trim().len() > 512 {
            return None;
        }
        let (kind, body) = f.expression();
        let regex = body
            .strip_prefix('?')
            .map(|pattern| {
                RegexBuilder::new(pattern)
                    .size_limit(1 << 20)
                    .dfa_size_limit(1 << 20)
                    .case_insensitive(true)
                    .build()
            })
            .transpose()
            .ok()?;
        let literal = (regex.is_none() && !body.is_empty() && f.matching != Matching::Contains)
            .then_some((body, f.matching));
        let words = if regex.is_some() || literal.is_some() {
            vec![]
        } else {
            body.split_whitespace().map(str::to_lowercase).collect()
        };
        Some(Self {
            kind,
            words,
            regex,
            literal,
        })
    }
    fn score(&self, name: &str, kind: Kind, buf: &mut String) -> Option<u8> {
        if let Some(k) = self.kind
            && k != kind
            && !(k == Kind::Function && kind == Kind::Declaration)
        {
            return None;
        }
        if let Some(re) = &self.regex {
            return re.is_match(name).then_some(0);
        }
        if let Some((term, mode)) = self.literal {
            return if name == term {
                Some(0)
            } else {
                (mode == Matching::Prefix && name.starts_with(term)).then_some(1)
            };
        }
        let Some(first) = self.words.first() else {
            return Some(0);
        };
        buf.clear();
        if name.is_ascii() {
            buf.push_str(name);
            buf.make_ascii_lowercase();
        } else {
            buf.extend(name.chars().flat_map(char::to_lowercase));
        }
        if !self.words.iter().all(|s| buf.contains(s)) {
            return None;
        }
        Some(if buf == first {
            0
        } else if buf.starts_with(first) {
            1
        } else {
            2
        })
    }
}

fn editor_rows(d: &Doc, outline: bool) -> impl Iterator<Item = Row> + '_ {
    let simple = |p: &Place, kind, lines| Row {
        at: p.clone(),
        kind,
        lines,
        ty: None,
    };
    let file = Row {
        at: Place {
            path: d.path.clone(),
            name: d.path.rsplit(['\\', '/']).next().unwrap_or_default().into(),
            line: 1,
            column: 1,
        },
        kind: Kind::File,
        lines: 0,
        ty: None,
    };
    d.functions
        .iter()
        .map(move |f| {
            simple(
                &f.place,
                Kind::Function,
                d.line_number(f.end.saturating_sub(1))
                    .saturating_sub(d.line_number(f.start))
                    + 1,
            )
        })
        .chain(d.macros.iter().map(move |p| simple(p, Kind::Macro, 0)))
        .chain(
            d.declarations
                .iter()
                .map(move |p| simple(&p.place, Kind::Declaration, 0)),
        )
        .chain(d.symbols.iter().map(|s| Row {
            at: s.place.clone(),
            kind: s.kind,
            lines: 0,
            ty: s.ty.clone(),
        }))
        .chain((!outline).then_some(file))
}

pub fn outline(d: Option<&Doc>, filter: &Filter) -> Results {
    let Some(q) = Query::parse(filter) else {
        return Results {
            error: true,
            ..Default::default()
        };
    };
    let mut buf = String::new();
    let mut rows: Vec<_> = d
        .into_iter()
        .flat_map(|d| editor_rows(d, true))
        .filter(|r| q.score(&r.at.name, r.kind, &mut buf).is_some())
        .collect();
    rows.sort_by(|a, b| {
        let order = match filter.sort {
            1 => a.at.name.cmp(&b.at.name),
            2 => b.lines.cmp(&a.lines),
            3 => a.kind.cmp(&b.kind),
            _ => std::cmp::Ordering::Equal,
        };
        order.then_with(|| (a.at.line, a.at.column).cmp(&(b.at.line, b.at.column)))
    });
    Results {
        total: rows.len(),
        rows,
        error: false,
    }
}

#[derive(Ord, PartialOrd, Eq, PartialEq)]
struct Hit<'a> {
    score: u8,
    name: &'a str,
    kind: Kind,
    path: &'a str,
    line: usize,
    column: usize,
    ty: Option<&'a str>,
}

fn project<'a>(
    table: &'a Catalog,
    editors: &'a [Row],
    filter: &Filter,
    stop: &AtomicBool,
) -> Option<Results> {
    let Some(q) = Query::parse(filter) else {
        return Some(Results {
            error: true,
            ..Default::default()
        });
    };
    let mut heap = BinaryHeap::with_capacity(LIMIT);
    let mut total = 0;
    let mut buf = String::new();
    let mut offer = |mut hit: Hit<'a>| {
        if let Some(score) = q.score(hit.name, hit.kind, &mut buf) {
            total += 1;
            hit.score = score;
            if heap.len() < LIMIT {
                heap.push(hit);
            } else if let Some(mut top) = heap.peek_mut()
                && hit < *top
            {
                *top = hit;
            }
        }
    };
    for r in editors {
        let p = &r.at;
        offer(Hit {
            score: 0,
            name: &p.name,
            kind: r.kind,
            path: &p.path,
            line: p.line,
            column: p.column,
            ty: r.ty.as_deref(),
        });
    }
    let paths: Vec<_> = editors
        .iter()
        .filter(|r| r.kind == Kind::File)
        .map(|r| key(&r.at.path))
        .collect();
    for f in &table.files {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        if paths.iter().any(|p| p == table.normalized_path(f)) {
            continue;
        }
        let path = table.file_path(f);
        offer(Hit {
            score: 0,
            name: path.rsplit(['\\', '/']).next().unwrap_or(path),
            path,
            kind: Kind::File,
            line: 1,
            column: 1,
            ty: None,
        });
        let mut site = |at, kind, ty: Option<&'a str>| {
            let (name, line, column) = table.location(at);
            offer(Hit {
                score: 0,
                name,
                path,
                kind,
                line: line as usize,
                column: column as usize,
                ty,
            });
        };
        for x in &table.functions[f.functions.clone()] {
            site(x.at, Kind::Function, None);
        }
        for x in &table.macros[f.macros.clone()] {
            site(*x, Kind::Macro, None);
        }
        for x in &table.declarations[f.declarations.clone()] {
            site(x.at, Kind::Declaration, None);
        }
        for x in &table.extras[f.extras.clone()] {
            site(x.at, x.kind, table.type_of(x));
        }
    }
    let rows = heap
        .into_sorted_vec()
        .into_iter()
        .map(|h| Row {
            at: Place {
                name: h.name.into(),
                path: h.path.into(),
                line: h.line,
                column: h.column,
            },
            kind: h.kind,
            ty: h.ty.map(str::to_owned),
            lines: 0,
        })
        .collect();
    Some(Results {
        rows,
        total,
        error: false,
    })
}

pub struct Job {
    pub rx: Receiver<Results>,
    stop: Arc<AtomicBool>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl Index {
    pub fn browse(&self, docs: &Docs, filter: Filter) -> Option<Job> {
        let table = Arc::clone(&self.table);
        let editors: Vec<_> = docs
            .values()
            .filter(|d| !d.dirty)
            .flat_map(|d| editor_rows(d, false))
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = stop.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("codescope-search".into())
            .spawn(move || {
                if let Some(results) = project(&table, &editors, &filter, &cancel) {
                    let _ = tx.send(results);
                }
            })
            .ok()?;
        Some(Job { rx, stop })
    }
}

impl Search<'_> {
    pub fn extra_named(&self, path: &str, name: &str, types: bool) -> Vec<Extra> {
        let rust = language(Path::new(path)) == Some("rust");
        let mut symbols: Vec<_> = self
            .docs
            .values()
            .flat_map(|d| &d.symbols)
            .filter(|s| s.place.name == name)
            .cloned()
            .chain(
                self.table
                    .extras(name)
                    .filter(|s| by_path(self.docs, &s.place.path).is_none()),
            )
            .filter(|s| {
                let same = same_path(path, &s.place.path);
                (s.kind == Kind::Type) == types
                    && (same
                        || (!s.file_local
                            && (language(Path::new(&s.place.path)) == Some("rust")) == rust
                            && (!types || rust || is_header(&s.place.path))))
            })
            .collect();
        if symbols.iter().any(|s| same_path(&s.place.path, path)) {
            symbols.retain(|s| same_path(&s.place.path, path));
        }
        symbols
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn insert(t: &mut Catalog, path: &str, text: &str) {
        let mut d = Doc::new(path, "c", text.into(), 1);
        d.parse_index();
        assert!(d.locals.is_empty());
        t.insert(d.path, d.functions, d.macros, d.declarations, d.symbols)
            .unwrap()
    }
    #[test]
    fn project_filters_and_editor_overlay() {
        let mut t = Catalog::default();
        insert(
            &mut t,
            "D:/work/Drive.h",
            "#define POWER_ON 1\ntypedef struct { int x; } Power;\nextern Power g_power;\nvoid PowerCycle(void);",
        );
        insert(&mut t, "D:/work/main.c", "void CyclePower(void){}");
        t.finish();
        let q = |s: &str, editors: &[Row]| {
            project(
                &t,
                editors,
                &Filter {
                    text: s.into(),
                    matching: Matching::Contains,
                    ..Default::default()
                },
                &AtomicBool::new(false),
            )
            .unwrap()
        };
        for (text, total) in [
            ("power cycle", 2),
            ("cycle power(", 2),
            ("#pow", 1),
            ("@power", 1),
            ("$power", 2),
            ("?^cycle.*er$", 1),
            ("DRIVE.h", 1),
            ("missing", 0),
        ] {
            assert_eq!(q(text, &[]).total, total, "{text}");
        }
        assert!(q("?[", &[]).error);
        let mut d = Doc::new(r"D:\work\MAIN.c", "c", "int edited;".into(), 2);
        d.parse();
        let snapshot: Vec<_> = editor_rows(&d, false).collect();
        assert_eq!(q("CyclePower", &snapshot).total, 0);
        assert_eq!(q("$edited", &snapshot).total, 1);
        assert_eq!(q("main.c", &snapshot).total, 1);
    }
    #[test]
    fn exact_is_case_sensitive_and_never_falls_back_to_fragments() {
        let mut t = Catalog::default();
        let source = "int Power_gIpaMonitor;\nint Power_gIpaMonitorStartRx;\nint Power_gIpaMonitorStartUs;\nint power_gIpaMonitor;\nint Aux_Power_gIpaMonitor;";
        insert(&mut t, "D:/work/power.c", source);
        insert(&mut t, "D:/work/power.h", "extern int Power_gIpaMonitor;");
        t.finish();
        let mut d = Doc::new("D:/work/power.c", "c", source.into(), 2);
        d.parse();
        for (text, matching, count, project_count) in [
            ("Power_gIpaMonitor", Matching::Exact, 1, 2),
            ("$Power_gIpaMonitor", Matching::Exact, 1, 2),
            ("POWER_gIpaMonitor", Matching::Exact, 0, 0),
            ("Power_gIpaMon", Matching::Exact, 0, 0),
            ("Power_gIpaMonitor", Matching::Prefix, 3, 4),
            ("Power_gIpaMonitor", Matching::Contains, 5, 6),
            ("?^Power_gIpaMonitor$", Matching::Exact, 2, 3),
            ("$?^Power_gIpaMonitorStart", Matching::Prefix, 2, 2),
        ] {
            let f = Filter {
                text: text.into(),
                matching,
                kind: Some(Kind::Variable),
                ..Default::default()
            };
            assert_eq!(outline(Some(&d), &f).total, count, "{text}");
            let found = project(&t, &[], &f, &AtomicBool::new(false)).unwrap();
            assert_eq!(found.total, project_count, "{text}");
        }
        let f = Filter {
            text: "Power_gIpaMonitor".into(),
            ..Default::default()
        };
        let hits = project(&t, &[], &f, &AtomicBool::new(false)).unwrap();
        assert_eq!(hits.total, 2);
        assert!(hits.rows.iter().all(|r| r.at.name == "Power_gIpaMonitor"));
        let mut unsaved = Doc::new(
            "D:/work/power.c",
            "c",
            "int Power_gIpaMonitorStartRx;".into(),
            3,
        );
        unsaved.parse();
        let editors: Vec<_> = editor_rows(&unsaved, false).collect();
        let found = project(&t, &editors, &f, &AtomicBool::new(false)).unwrap();
        assert_eq!(found.total, 1);
        assert_eq!(found.rows[0].at.file(), "power.h");
    }
    #[test]
    fn choosing_a_kind_overrides_search_shorthand() {
        for (text, term) in [
            ("$Monitor", "Monitor"),
            ("#State", "State"),
            ("@Type", "Type"),
            ("Run(", "Run"),
            ("$?^Var", "?^Var"),
        ] {
            let mut filter = Filter {
                text: text.into(),
                ..Filter::default()
            };
            filter.select_kind(Some(Kind::Constant));
            assert_eq!(filter.expression(), (Some(Kind::Constant), term));
        }
    }
    #[test]
    fn query_bounds_and_cancel() {
        let mut t = Catalog::default();
        let mut source = (0..1001)
            .map(|i| format!("int counter{i};\n"))
            .collect::<String>();
        source.push_str("int counter;");
        insert(&mut t, "D:/demo.c", &source);
        t.finish();
        let f = Filter {
            text: "counter".into(),
            matching: Matching::Contains,
            ..Default::default()
        };
        let data = project(&t, &[], &f, &AtomicBool::new(false)).unwrap();
        assert_eq!(data.rows.len(), LIMIT);
        assert_eq!(data.total, 1002);
        assert_eq!(data.rows[0].at.name, "counter");
        assert!(project(&t, &[], &f, &AtomicBool::new(true)).is_none());
    }
}
