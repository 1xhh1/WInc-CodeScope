//! Reverse calls from the editor overlay and evidence for packed macro edges.
use super::*;
use std::cell::OnceCell;

/// Invalidated with the graph or any editor snapshot change. Only the
/// function coordinates are retained, never source text or borrowed nodes.
#[derive(Default)]
pub(crate) struct EditorCallers(OnceCell<HashMap<String, Vec<(u64, usize)>>>);

impl EditorCallers {
    pub(super) fn matching<'a>(
        &self,
        search: &Search<'a>,
        target: &Place,
        rust: bool,
    ) -> Vec<FunctionView<'a>> {
        let calls = self.0.get_or_init(|| {
            let mut calls = HashMap::<String, Vec<(u64, usize)>>::new();
            for (&id, doc) in search.docs {
                for (index, f) in doc.functions.iter().enumerate() {
                    let mut add = |name: &str| {
                        let callers = calls.entry(name.to_owned()).or_default();
                        if callers.last() != Some(&(id, index)) {
                            callers.push((id, index));
                        }
                    };
                    for site in &f.calls {
                        add(&site.name);
                        if let Some(expanded) = search.expanded_call(doc, site) {
                            for name in crate::preproc::called_names(&expanded.text) {
                                add(&name);
                            }
                        }
                    }
                }
            }
            calls
        });
        calls
            .get(&target.name)
            .into_iter()
            .flatten()
            .filter_map(|&(id, i)| {
                let doc = search.docs.get(&id)?;
                if (doc.lang == "rust") != rust {
                    return None;
                }
                doc.functions.get(i).map(FunctionView::editor)
            })
            .collect()
    }
}

impl<'a> Search<'a> {
    pub(super) fn new(table: &'a Catalog, docs: &'a Docs) -> Self {
        Self {
            table,
            docs,
            preview: None,
            callers: None,
            macro_files: Default::default(),
        }
    }
    pub(crate) fn with_callers(mut self, callers: &'a EditorCallers) -> Self {
        self.callers = Some(callers);
        self
    }

    /// Only inspect the invocation that produced the indexed edge. Expanding
    /// a macro needs a text offset, not a tree-sitter parse of the caller.
    pub(super) fn indexed_vias(
        &self,
        f: &FunctionView<'_>,
        target: Option<&str>,
        disk: &mut Option<Doc>,
        mut emit: impl FnMut(&Place, String, Via),
    ) {
        let wrappers = f.wrappers(target);
        if wrappers.is_empty() {
            return;
        }
        let path = &f.place.path;
        if disk.as_ref().is_none_or(|d| d.path != *path) {
            let Some(text) = read_macro_file(path) else {
                return;
            };
            let Some(lang) = language(Path::new(path)) else {
                return;
            };
            *disk = Some(Doc::new(path, lang, text, 0));
        }
        let doc = disk.as_ref().unwrap();
        for (call, name) in wrappers {
            // An old index may point to a different token after a file edit.
            let Some(offset) = doc.offset(call.line, call.column) else {
                continue;
            };
            let Some(rest) = doc.text[offset..].strip_prefix(&call.name) else {
                continue;
            };
            if rest.starts_with(|ch: char| ch == '_' || ch.is_alphanumeric()) {
                continue;
            }
            let Some(expanded) = self.expanded_call(doc, &call) else {
                continue;
            };
            if crate::preproc::called_names(&expanded.text).contains(&name) {
                emit(
                    &call,
                    name,
                    Via {
                        macros: expanded.macros,
                        expansion: expanded.text,
                    },
                );
                // The graph labels one representative wrapper per incoming
                // edge. All original sites remain available to the chooser.
                if target.is_some() {
                    break;
                }
            }
        }
    }
}
