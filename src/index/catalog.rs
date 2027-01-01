//! Compact workspace data. Editor buffers still use Place, but an indexed
//! location shares its path and name with every other use in the catalog.
use super::*;
use crate::symbols::{Extra, Kind};
use hashbrown::HashTable;
use std::hash::{BuildHasher, RandomState};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct SymbolId(u32);

#[derive(Clone, Copy)]
struct FileId(u32);

#[derive(Default)]
struct Names {
    text: String,
    ends: Vec<u32>,
    lookup: HashTable<SymbolId>,
    seed: RandomState,
}
impl SymbolId {
    fn span(self, ends: &[u32]) -> Range<usize> {
        let i = self.0 as usize;
        let start = if i == 0 { 0 } else { ends[i - 1] };
        start as usize..ends[i] as usize
    }
}
impl Names {
    fn get(&self, id: SymbolId) -> &str {
        &self.text[id.span(&self.ends)]
    }
    fn id(&self, name: &str) -> Option<SymbolId> {
        self.lookup
            .find(self.seed.hash_one(name), |&id| self.get(id) == name)
            .copied()
    }
    fn intern(&mut self, name: &str) -> Option<SymbolId> {
        if let Some(id) = self.id(name) {
            return Some(id);
        }
        let id = SymbolId(u32::try_from(self.ends.len()).ok()?);
        let end = u32::try_from(self.text.len().checked_add(name.len())?).ok()?;
        self.text.push_str(name);
        self.ends.push(end);
        let Self {
            text,
            ends,
            lookup,
            seed,
        } = self;
        lookup.insert_unique(seed.hash_one(name), id, |id| {
            seed.hash_one(&text[id.span(ends)])
        });
        Some(id)
    }
}

pub(super) struct File {
    pub stamp: Option<(u64, u64)>,
    pub qualified_calls: Box<[(u32, u32)]>,
    path: Range<usize>,
    normalized: Range<usize>,
    pub functions: Range<usize>,
    pub macros: Range<usize>,
    pub declarations: Range<usize>,
    pub extras: Range<usize>,
}
#[derive(Clone, Copy)]
pub(super) struct Site {
    name: SymbolId,
    file: FileId,
    line: u32,
    column: u32,
}
impl Site {
    fn pack(p: Place, file: FileId, names: &mut Names) -> Option<Self> {
        Some(Self {
            name: names.intern(&p.name)?,
            file,
            line: p.line.try_into().ok()?,
            column: p.column.try_into().ok()?,
        })
    }
}

pub(super) struct ExtraSite {
    pub at: Site,
    pub kind: Kind,
    pub file_local: bool,
    ty: Option<SymbolId>,
}
pub(super) struct Entry {
    pub at: Site,
    pub file_local: bool,
    pub role: FunctionRole,
    pub start: u32,
    pub end: u32,
    pub calls: Range<u32>,
}
pub(super) struct Prototype {
    pub at: Site,
    pub file_local: bool,
}

// Each lookup is a contiguous sorted array. In particular, a macro with a
// single definition no longer requires its own heap-allocated vector.
#[derive(Default)]
struct Lookup(Vec<(SymbolId, u32)>);
impl Lookup {
    fn matching(&self, id: Option<SymbolId>) -> impl Iterator<Item = usize> + '_ {
        let from = self.0.partition_point(|&(key, _)| Some(key) < id);
        self.0[from..]
            .iter()
            .take_while(move |&&(key, _)| Some(key) == id)
            .map(|&(_, i)| i as usize)
    }
    fn finish(&mut self) {
        self.0.sort_unstable();
        self.0.dedup();
        self.0.shrink_to_fit();
    }
}

#[derive(Default)]
pub(super) struct Catalog {
    pub scope: Vec<String>,
    pub files: Vec<File>,
    pub functions: Vec<Entry>,
    pub calls: Vec<Site>,
    pub macros: Vec<Site>,
    pub declarations: Vec<Prototype>,
    pub extras: Vec<ExtraSite>,
    extra_names: Lookup,
    pub missing_extras: bool,
    pub legacy: bool,
    pub missing_declarations: bool,
    pub missing_roles: bool,
    pub skipped: usize,
    pub skipped_reasons: std::collections::BTreeMap<String, usize>,
    pub macro_count: usize,
    // Keep small, long-lived path strings out of the parser's temporary heap.
    paths: String,
    path_lookup: HashTable<FileId>,
    names: Names,
    definitions: Lookup,
    callers: Lookup,
    macro_names: Lookup,
    declaration_names: Lookup,
}
impl Catalog {
    pub fn new(scope: Vec<String>, skipped: usize) -> Self {
        Self {
            scope,
            skipped,
            ..Default::default()
        }
    }
    pub fn insert(
        &mut self,
        path: String,
        functions: Vec<Function>,
        macros: Vec<Place>,
        declarations: Vec<Declaration>,
        extras: Vec<Extra>,
    ) -> Option<()> {
        let file = FileId(self.files.len().try_into().ok()?);
        let normalized = key(&path);
        if self.file_id(&normalized).is_some() {
            return None;
        }
        let path_start = self.paths.len();
        self.paths.push_str(&path);
        let path = path_start..self.paths.len();
        let lookup = if self.paths[path.clone()] == normalized {
            path.clone()
        } else {
            let start = self.paths.len();
            self.paths.push_str(&normalized);
            start..self.paths.len()
        };
        let seed = &self.names.seed;
        self.path_lookup
            .insert_unique(seed.hash_one(&normalized), file, |id| {
                let span = self.files[id.0 as usize].normalized.clone();
                seed.hash_one(&self.paths[span])
            });
        let (start_f, start_m, start_d) = (
            self.functions.len(),
            self.macros.len(),
            self.declarations.len(),
        );
        for f in functions {
            let i = self.functions.len().try_into().ok()?;
            let at = Site::pack(f.place, file, &mut self.names)?;
            self.definitions.0.push((at.name, i));
            let first = self.calls.len().try_into().ok()?;
            for call in f.calls {
                let site = Site::pack(call, file, &mut self.names)?;
                self.callers.0.push((site.name, i));
                self.calls.push(site);
            }
            self.functions.push(Entry {
                at,
                file_local: f.file_local,
                role: f.role,
                start: f.start.try_into().ok()?,
                end: f.end.try_into().ok()?,
                calls: first..self.calls.len().try_into().ok()?,
            });
        }
        for m in macros {
            let at = Site::pack(m, file, &mut self.names)?;
            self.macro_names
                .0
                .push((at.name, self.macros.len().try_into().ok()?));
            self.macros.push(at);
        }
        for d in declarations {
            let at = Site::pack(d.place, file, &mut self.names)?;
            self.declaration_names
                .0
                .push((at.name, self.declarations.len().try_into().ok()?));
            self.declarations.push(Prototype {
                at,
                file_local: d.file_local,
            });
        }
        let start_x = self.extras.len();
        for x in extras {
            let at = Site::pack(x.place, file, &mut self.names)?;
            let ty = match x.ty {
                Some(name) => Some(self.names.intern(&name)?),
                None => None,
            };
            self.extra_names
                .0
                .push((at.name, self.extras.len().try_into().ok()?));
            self.extras.push(ExtraSite {
                at,
                kind: x.kind,
                file_local: x.file_local,
                ty,
            });
        }
        self.files.push(File {
            stamp: None,
            qualified_calls: Box::default(),
            path,
            normalized: lookup,
            functions: start_f..self.functions.len(),
            macros: start_m..self.macros.len(),
            declarations: start_d..self.declarations.len(),
            extras: start_x..self.extras.len(),
        });
        Some(())
    }
    fn add_macro_calls(
        &self,
        file: &File,
        out: &mut Vec<(usize, Place)>,
        macro_names: &HashSet<SymbolId>,
    ) {
        for (i, entry) in self.functions[file.functions.clone()].iter().enumerate() {
            let function = file.functions.start + i;
            for site in self.calls_of(entry) {
                if macro_names.contains(&site.name) {
                    out.push((function, self.place(*site)));
                }
            }
        }
    }
    pub fn prepare_macro_calls(&mut self) {
        self.definitions.finish();
        self.macro_names.finish();
    }
    pub fn has_definition(&self, name: &str) -> bool {
        self.definitions
            .matching(self.names.id(name))
            .next()
            .is_some()
    }
    pub fn macro_call_files(&self) -> Vec<(String, Vec<(usize, Place)>)> {
        let macro_names: HashSet<SymbolId> = self.macro_names.0.iter().map(|&(id, _)| id).collect();
        let mut out = Vec::new();
        for file in &self.files {
            let mut calls = Vec::new();
            self.add_macro_calls(file, &mut calls, &macro_names);
            if !calls.is_empty() {
                out.push((self.file_path(file).to_owned(), calls));
            }
        }
        out
    }
    pub fn apply_macro_expansions(
        &mut self,
        replacements: Vec<(usize, Place, Vec<String>)>,
    ) -> Option<()> {
        if replacements.is_empty() {
            return Some(());
        }
        let mut by_function: HashMap<usize, HashMap<(u32, u32), Vec<String>>> = HashMap::new();
        for (function, place, targets) in replacements {
            let line = place.line.try_into().ok()?;
            let column = place.column.try_into().ok()?;
            by_function
                .entry(function)
                .or_default()
                .insert((line, column), targets);
        }
        let old_calls = std::mem::take(&mut self.calls);
        let _old_callers = std::mem::take(&mut self.callers.0);
        let mut calls = Vec::with_capacity(old_calls.len());
        let mut callers = Vec::new();
        let Catalog {
            functions, names, ..
        } = self;
        for (function, entry) in functions.iter_mut().enumerate() {
            let start = entry.calls.start as usize;
            let end = entry.calls.end as usize;
            let first = calls.len().try_into().ok()?;
            let table = by_function.get(&function);
            for &site in &old_calls[start..end] {
                callers.push((site.name, function.try_into().ok()?));
                calls.push(site);
                if let Some(targets) = table.and_then(|t| t.get(&(site.line, site.column))) {
                    for name in targets {
                        let target = Site {
                            name: names.intern(name)?,
                            file: site.file,
                            line: site.line,
                            column: site.column,
                        };
                        callers.push((target.name, function.try_into().ok()?));
                        calls.push(target);
                    }
                }
            }
            entry.calls = first..calls.len().try_into().ok()?;
        }
        self.calls = calls;
        self.callers.0 = callers;
        self.callers.finish();
        Some(())
    }
    pub fn finish(&mut self) {
        self.callers.finish();
        self.definitions.finish();
        self.macro_names.finish();
        self.declaration_names.finish();
        self.extra_names.finish();
        self.extras.shrink_to_fit();
        self.macro_count = self.macro_names.0.chunk_by(|a, b| a.0 == b.0).count();
        self.paths.shrink_to_fit();
        self.names.text.shrink_to_fit();
        self.names.ends.shrink_to_fit();
        self.functions.shrink_to_fit();
        self.calls.shrink_to_fit();
        self.macros.shrink_to_fit();
        self.declarations.shrink_to_fit();
    }
    pub fn matching_file(&self, path: &str, stamp: (u64, u64)) -> Option<&File> {
        let f = &self.files[self.file_id(&key(path))?.0 as usize];
        if f.stamp != Some(stamp) || self.file_path(f) != path {
            return None;
        }
        Some(f)
    }
    pub fn reuse(&self, path: &str, stamp: (u64, u64), out: &mut Self) -> Option<()> {
        let f = self.matching_file(path, stamp)?;
        let unpack = |s: Site| Place {
            path: String::new(),
            name: self.names.get(s.name).to_owned(),
            line: s.line as usize,
            column: s.column as usize,
        };
        let functions = self.functions[f.functions.clone()]
            .iter()
            .map(|e| Function {
                place: unpack(e.at),
                file_local: e.file_local,
                role: e.role,
                start: e.start as usize,
                end: e.end as usize,
                // Same-position targets are derived by expand_catalog_macros
                // again. Feeding them back would multiply sites on every sync.
                calls: self
                    .calls_of(e)
                    .chunk_by(|a, b| (a.line, a.column) == (b.line, b.column))
                    .map(|group| unpack(group[0]))
                    .collect(),
            })
            .collect();
        let macros = self.macros[f.macros.clone()]
            .iter()
            .copied()
            .map(unpack)
            .collect();
        let decls = self.declarations[f.declarations.clone()]
            .iter()
            .map(|d| Declaration {
                place: unpack(d.at),
                file_local: d.file_local,
            })
            .collect();
        let extras = self.extras[f.extras.clone()]
            .iter()
            .map(|x| Extra {
                place: unpack(x.at),
                kind: x.kind,
                file_local: x.file_local,
                ty: self.type_of(x).map(str::to_owned),
            })
            .collect();
        out.insert(path.to_owned(), functions, macros, decls, extras)?;
        let reused = out.files.last_mut()?;
        reused.stamp = Some(stamp);
        reused.qualified_calls.clone_from(&f.qualified_calls);
        Some(())
    }
    pub fn type_of(&self, x: &ExtraSite) -> Option<&str> {
        x.ty.map(|id| self.names.get(id))
    }
    pub fn extras(&self, name: &str) -> impl Iterator<Item = Extra> + '_ {
        self.extra_names.matching(self.names.id(name)).map(|i| {
            let x = &self.extras[i];
            Extra {
                place: self.place(x.at),
                kind: x.kind,
                file_local: x.file_local,
                ty: self.type_of(x).map(str::to_owned),
            }
        })
    }
    pub fn location(&self, at: Site) -> (&str, u32, u32) {
        (self.names.get(at.name), at.line, at.column)
    }
    fn file_id(&self, normalized: &str) -> Option<FileId> {
        self.path_lookup
            .find(self.names.seed.hash_one(normalized), |id| {
                self.normalized_path(&self.files[id.0 as usize]) == normalized
            })
            .copied()
    }
    pub fn qualified_calls(&self, path: &str) -> &[(u32, u32)] {
        self.file_id(&key(path))
            .map_or(&[], |id| &self.files[id.0 as usize].qualified_calls)
    }
    pub fn file_path(&self, file: &File) -> &str {
        &self.paths[file.path.clone()]
    }
    pub fn normalized_path(&self, file: &File) -> &str {
        &self.paths[file.normalized.clone()]
    }
    fn path(&self, at: Site) -> &str {
        self.file_path(&self.files[at.file.0 as usize])
    }
    fn place(&self, at: Site) -> Place {
        Place {
            path: self.path(at).to_owned(),
            name: self.names.get(at.name).to_owned(),
            line: at.line as usize,
            column: at.column as usize,
        }
    }
    pub fn calls_of(&self, entry: &Entry) -> &[Site] {
        &self.calls[entry.calls.start as usize..entry.calls.end as usize]
    }
    fn view(&self, entry: &Entry) -> FunctionView<'_> {
        FunctionView {
            place: self.place(entry.at),
            file_local: entry.file_local,
            role: entry.role,
            end: entry.end as usize,
            source_len: self.files[entry.at.file.0 as usize]
                .stamp
                .map(|(len, _)| len as usize),
            calls: Calls::Index(self, self.calls_of(entry)),
        }
    }
    pub fn find(&self, at: &Place) -> Option<FunctionView<'_>> {
        let file = &self.files[self.file_id(&key(&at.path))?.0 as usize];
        let name = self.names.id(&at.name)?;
        self.functions[file.functions.clone()]
            .iter()
            .filter(|f| f.at.name == name)
            .min_by_key(|f| {
                (
                    (f.at.line as usize).abs_diff(at.line),
                    (f.at.column as usize).abs_diff(at.column),
                )
            })
            .map(|f| self.view(f))
    }
    pub fn candidates(&self, name: &str, incoming: bool) -> impl Iterator<Item = FunctionView<'_>> {
        let index = if incoming {
            &self.callers
        } else {
            &self.definitions
        };
        index
            .matching(self.names.id(name))
            .map(|i| self.view(&self.functions[i]))
    }
    pub fn macro_defs(&self, name: &str) -> impl Iterator<Item = Place> + '_ {
        self.macro_names
            .matching(self.names.id(name))
            .map(|i| self.place(self.macros[i]))
    }
    pub fn declarations(&self, name: &str) -> impl Iterator<Item = Declaration> + '_ {
        self.declaration_names
            .matching(self.names.id(name))
            .map(|i| {
                let d = &self.declarations[i];
                Declaration {
                    place: self.place(d.at),
                    file_local: d.file_local,
                }
            })
    }
}

enum Calls<'a> {
    Editor(&'a [Place]),
    Index(&'a Catalog, &'a [Site]),
}
pub(crate) struct FunctionView<'a> {
    pub place: Place,
    pub file_local: bool,
    pub role: FunctionRole,
    pub end: usize,
    pub source_len: Option<usize>,
    calls: Calls<'a>,
}
impl<'a> FunctionView<'a> {
    pub fn editor(f: &'a Function) -> Self {
        Self {
            place: f.place.clone(),
            file_local: f.file_local,
            role: f.role,
            end: f.end,
            source_len: None,
            calls: Calls::Editor(&f.calls),
        }
    }
    /// Indexing appends each resolved target immediately after the original
    /// invocation, at the same source coordinates. Ordinary direct calls
    /// have no such companion and need no source I/O at query time.
    pub(super) fn wrappers(&self, target: Option<&str>) -> Vec<(Place, String)> {
        let Calls::Index(table, sites) = self.calls else {
            return vec![];
        };
        let mut found = Vec::new();
        for group in sites.chunk_by(|a, b| (a.line, a.column) == (b.line, b.column)) {
            let (original, targets) = group.split_first().unwrap();
            for site in targets {
                let name = table.names.get(site.name);
                if original.name != site.name && target.is_none_or(|t| name == t) {
                    found.push((table.place(*original), name.to_owned()));
                }
            }
        }
        found
    }

    // Only materialize the call sites required by the visible graph.
    pub fn sites(&self, filter: Option<&str>) -> impl Iterator<Item = Place> {
        let (doc, index) = match self.calls {
            Calls::Editor(c) => (Some(c), None),
            Calls::Index(t, c) => (None, Some((t, c))),
        };
        doc.into_iter()
            .flatten()
            .filter(move |p| filter.is_none_or(|name| name == p.name))
            .cloned()
            .chain(index.into_iter().flat_map(move |(t, c)| {
                c.iter()
                    .filter(move |s| filter.is_none_or(|name| name == t.names.get(s.name)))
                    .map(move |&s| t.place(s))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_sites_share_names_across_files_and_keep_coordinates() {
        assert_eq!(size_of::<Site>(), 16);
        let mut table = Catalog::default();
        let mut names = Vec::new();
        for i in 0..300 {
            let path = format!("D:/测试/Mod{i}.h");
            let name = format!("温度_{i}");
            let mut doc = Doc::new(
                &path,
                "c",
                format!("#define LIMIT 3\n#define {name} 4\nint read_value(void);\n"),
                0,
            );
            doc.parse_index();
            assert!(doc.macros.iter().all(|m| m.path.is_empty()));
            assert_eq!(doc.macros.len(), 2);
            table
                .insert(
                    path,
                    doc.functions,
                    doc.macros,
                    doc.declarations,
                    doc.symbols,
                )
                .unwrap();
            names.push(name);
        }
        table.finish();
        assert_eq!(table.names.ends.len(), 302);
        assert_eq!(table.macro_count, 301);
        assert_eq!(table.macro_defs("LIMIT").count(), 300);
        assert_eq!(table.declarations("read_value").count(), 300);
        for (i, name) in names.iter().enumerate() {
            let p = table.macro_defs(name).next().unwrap();
            assert_eq!((p.line, p.column), (2, 9));
            assert_eq!(p.path, format!("D:/测试/Mod{i}.h"));
            assert_eq!(p.name, *name);
        }
        assert!(table.macro_defs("missing").next().is_none());
    }

    #[test]
    fn packed_reverse_edges_preserve_all_calls_and_unsaved_shadowing() {
        let path = r"D:\src\Unit.c";
        let mut d = Doc::new(
            path,
            "c",
            "static void target(void) {}\nvoid source(void){ target(); target(); }\n".into(),
            0,
        );
        d.parse_index();
        let mut table = Catalog::default();
        table
            .insert(d.path, d.functions, d.macros, d.declarations, d.symbols)
            .unwrap();
        table.finish();
        assert_eq!(table.callers.0.len(), 1);
        let p = Place {
            path: "d:/SRC/unit.c".into(),
            name: "target".into(),
            line: 1,
            column: 13,
        };
        let docs = Docs::default();
        let search = Search::new(&table, &docs);
        let incoming = search.calls(&p, true);
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].sites.len(), 2);
        assert_eq!(incoming[0].sites[0].path, path);
        assert_ne!(incoming[0].sites[0].column, incoming[0].sites[1].column);
        let outgoing = search.calls(&incoming[0].place, false);
        assert_eq!(outgoing[0].sites, incoming[0].sites);
        let edited = Docs::from([(1, Doc::new(path, "c", String::new(), 1))]);
        let search = Search::new(&table, &edited);
        assert!(search.find(&p).is_none());
        assert!(search.definitions(&p).is_empty());
    }
}
