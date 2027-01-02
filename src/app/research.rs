use super::*;
use crate::index::references::flow::{self, Step};
use crate::index::references::{Access, Job, Report};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RefFilter {
    #[default]
    All,
    Read,
    Write,
    Both,
    Definition,
    Ambiguous,
}
impl RefFilter {
    pub fn accepts(self, access: Access) -> bool {
        matches!(
            (self, access),
            (Self::All, _)
                | (Self::Read, Access::Read)
                | (Self::Write, Access::Write)
                | (Self::Both, Access::Both)
                | (Self::Definition, Access::Definition)
                | (Self::Ambiguous, Access::Candidate)
        )
    }
}

#[derive(Default)]
pub struct Research {
    pub stamp: u64,
    pub title: String,
    pub path: bool,
    pub sites: bool,
    pub callbacks: bool,
    pub flow: bool,
    pub include_updates: bool,
    pub previous: Option<Box<Research>>,
    pub depth: usize,
    pub page: usize,
    pub filter: RefFilter,
    pub due: Option<Instant>,
    pub result: Report,
    job: Option<Job>,
}
impl Research {
    pub(super) fn fill_sites(&mut self, text: Option<&str>) {
        let Some(text) = text.filter(|s| s.len() <= MAX_TEXT) else {
            self.result.partial = true;
            return;
        };
        let starts = line_starts(text);
        for entry in &mut self.result.rows {
            let p = &entry.place;
            if let Some(line) = row(text, &starts, p.line)
                && let Some(byte) = byte_in_line(line, p.column)
                && line[byte..].starts_with(&p.name)
            {
                entry.excerpt = source_excerpt(line, byte).trim().to_owned();
            } else {
                self.result.partial = true;
            }
        }
    }
    pub fn shows(&self, access: Access) -> bool {
        self.path
            || self.filter.accepts(access)
            || (self.flow || self.include_updates && self.filter == RefFilter::Write)
                && access == Access::Both
                && matches!(self.filter, RefFilter::Read | RefFilter::Write)
    }
    pub fn count(&self, filter: RefFilter) -> usize {
        self.result
            .rows
            .iter()
            .filter(|row| {
                filter.accepts(row.access)
                    || self.include_updates
                        && filter == RefFilter::Write
                        && row.access == Access::Both
            })
            .count()
    }
    pub fn visible(&self) -> usize {
        self.result
            .rows
            .iter()
            .filter(|row| self.shows(row.access))
            .count()
    }
}
impl App {
    pub(super) fn no_symbol(&mut self) {
        self.send("winc/notify",json!({"message":self.lang.text("Select an identifier first.","请先将光标放在标识符上。")}));
    }
    pub(super) fn begin_references(&mut self, found: Option<(String, Job)>, writes: bool) {
        if let Some((title, job)) = found {
            self.next += 1;
            self.research = Research {
                stamp: self.next,
                title,
                filter: if writes {
                    RefFilter::Write
                } else {
                    RefFilter::All
                },
                include_updates: writes,
                job: Some(job),
                due: Some(Instant::now() + Duration::from_millis(50)),
                ..Default::default()
            };
            self.render();
        } else {
            self.no_symbol();
        }
    }
    pub(super) fn start_references_doc(&mut self, doc: &Doc, line: usize, column: usize) {
        let found = self.index.references(&self.docs, doc, (line, column));
        self.begin_references(found, false);
    }
    pub(super) fn start_references(&mut self, at: (u64, usize, usize)) {
        let found = self
            .docs
            .get(&at.0)
            .and_then(|doc| self.index.references(&self.docs, doc, (at.1, at.2)));
        self.begin_references(found, false);
    }
    pub(super) fn start_references_place(&mut self, place: Place) {
        let open = self.docs.values().find(|d| same_path(&d.path, &place.path));
        if let Some(doc) = open {
            let found = self
                .index
                .references(&self.docs, doc, (place.line, place.column));
            self.begin_references(found, false);
        } else {
            self.ask(
                "winc/readFile",
                json!({"path":place.path,"unsaved":true}),
                Waiting::ReferencesAt(place),
            );
        }
    }
    pub(super) fn start_path(&mut self, origin: Place, goal: String) {
        let title = if goal.is_empty() {
            localized!(self.lang, "Entry points → {}", "入口 → {}", origin.name)
        } else {
            format!("{} → {goal}", origin.name)
        };
        self.research = Research {
            title,
            path: true,
            job: Some(
                self.index
                    .paths(&self.docs, origin, goal, self.profiles.map.clone()),
            ),
            due: Some(Instant::now() + Duration::from_millis(40)),
            ..Default::default()
        };
        self.render();
    }
    pub(super) fn poll_research(&mut self) {
        if let Some(report) = self.research.job.as_ref().and_then(Job::poll) {
            self.research.job = None;
            self.research.due = None;
            let mut report = report;
            if self.research.flow {
                let search = self.index.search(&self.docs);
                for row in &mut report.rows {
                    if let Some(edge) = &mut row.flow
                        && let Some((p, step)) = &edge.next
                        && (row.access == Access::Candidate
                            || (*step != Step::Symbol
                                && (search.definitions(p).len() != 1
                                    || !search.macro_defs(&p.name, &p.path).is_empty())))
                    {
                        edge.next = None;
                    }
                }
            }
            self.research.result = report;
            self.render();
        } else {
            self.research.due = Some(Instant::now() + Duration::from_millis(90));
        }
    }
    fn set_filter(&mut self, filter: RefFilter) {
        self.research.filter = filter;
        self.research.page = 0;
    }
    fn call_sites(&mut self) {
        use crate::index::references::Row;
        let Some(center) = self.graph.center.as_ref() else {
            return;
        };
        let roots = &self.graph.roots[Direction::Out.slot()];
        let mut sites = Vec::new();
        let mut partial = self.graph.clipped;
        for &index in roots {
            let node = &self.graph.nodes[index];
            partial |= node.sites.is_empty();
            let access = if node.is_macro {
                Access::Macro
            } else if node.call_site {
                Access::Unresolved
            } else {
                Access::Call
            };
            let target =
                (!node.call_site && node.alternatives.is_empty()).then_some(&node.hit.place);
            sites.extend(node.sites.iter().map(|p| (p, access, target)));
        }
        // One target can be invoked both directly and through different
        // wrappers. A single graph-edge label cannot describe all these rows.
        let vias = roots
            .iter()
            .any(|&i| self.graph.nodes[i].via.is_some())
            .then(|| {
                self.index
                    .search(&self.docs)
                    .function_vias(&center.path, center)
            });
        sites.sort_by_key(|(p, _, _)| (p.line, p.column));
        const MAX_SITES: usize = 1024;
        partial |= sites.len() > MAX_SITES;
        let rows = sites
            .into_iter()
            .take(MAX_SITES)
            .map(|(p, access, target)| {
                let mut row = Row::new(p.clone(), access);
                row.call_target = target.cloned();
                if target.is_some()
                    && let Some(via) = vias
                        .as_ref()
                        .and_then(|m| m.get(&(p.line, p.column, p.name.clone())))
                {
                    row.place.name = via.label();
                    row.evidence = via.detail();
                }
                row
            })
            .collect();
        self.next += 1;
        self.research = Research {
            stamp: self.next,
            title: center.name.clone(),
            sites: true,
            result: Report {
                rows,
                partial,
                examined: roots.len(),
            },
            ..Default::default()
        };
        if let Some(doc) = by_path(&self.docs, &center.path) {
            self.research.fill_sites(Some(&doc.text));
        } else if !self.research.result.rows.is_empty() {
            self.ask(
                "winc/readFile",
                json!({"path":center.path,"unsaved":true}),
                Waiting::Sites(self.research.stamp),
            );
        }
    }
    fn callbacks(&mut self) {
        let Some(center) = self.graph.center.clone() else {
            self.no_symbol();
            return;
        };
        self.next += 1;
        self.research = Research {
            stamp: self.next,
            title: center.name.clone(),
            callbacks: true,
            job: Some(crate::index::callbacks::start(
                &self.index,
                &self.docs,
                center,
            )),
            due: Some(Instant::now() + Duration::from_millis(50)),
            ..Default::default()
        };
    }
    pub(super) fn flow_unavailable(&mut self) {
        self.send("winc/notify",json!({"message":self.lang.text("Cannot identify one C/C++ variable. Check the definition or the index.","无法确定唯一的 C/C++ 变量，请核对定义和索引。")}));
    }
    pub(super) fn flow_query(&self, doc: &Doc, at: (usize, usize)) -> Option<(String, Job)> {
        let mode = flow::Options {
            flags: self.profiles.linked.then(|| self.defines.clone()),
        };
        self.index.query_refs(&self.docs, doc, at, Some(mode))
    }
    pub(super) fn begin_flow(&mut self, query: Option<(String, Job)>, follow: bool) {
        let Some((title, job)) = query else {
            self.flow_unavailable();
            return;
        };
        self.next += 1;
        let previous = follow.then(|| Box::new(std::mem::take(&mut self.research)));
        self.research = Research {
            flow: true,
            depth: previous.as_ref().map_or(0, |r| r.depth + 1),
            previous,
            title,
            stamp: self.next,
            job: Some(job),
            due: Some(Instant::now() + Duration::from_millis(40)),
            ..Default::default()
        };
        self.render();
    }
    pub(super) fn flow_from_cursor(&mut self, id: u64, line: usize, col: usize) {
        let query = self
            .docs
            .get(&id)
            .and_then(|d| self.flow_query(d, (line, col)));
        self.begin_flow(query, false);
    }
    pub(super) fn follow_flow(&mut self, d: &Doc, place: Place, step: &Step) {
        let query = self.follow_query(d, &place, step);
        self.begin_flow(query, true);
    }
    fn follow_query(&self, d: &Doc, place: &Place, step: &Step) -> Option<(String, Job)> {
        let dest = flow::follow(d, place, step).filter(|p| {
            d.word_offset(p.line, p.column)
                .is_some_and(|(word, _)| word == p.name)
        })?;
        self.flow_query(d, (dest.line, dest.column))
    }
    fn next_flow(&mut self, key: &str) {
        let Some((stamp, n)) = key.split_once('-') else {
            return;
        };
        let r = &self.research;
        if !r.flow || r.depth >= 8 || stamp.parse().ok() != Some(r.stamp) {
            return;
        }
        let Some((mut p, step)) = n
            .parse::<usize>()
            .ok()
            .and_then(|i| r.result.rows.get(i))
            .filter(|row| r.shows(row.access) && row.access != Access::Candidate)
            .and_then(|row| row.flow.as_ref()?.next.clone())
        else {
            return;
        };
        if step != Step::Symbol {
            let search = self.index.search(&self.docs);
            let defs = search.definitions(&p);
            if defs.len() != 1 || !search.macro_defs(&p.name, &p.path).is_empty() {
                self.flow_unavailable();
                return;
            }
            p = defs[0].clone();
        }
        if !self.index.includes(&p.path) {
            self.flow_unavailable();
            return;
        }
        self.pending
            .retain(|_, w| !matches!(w, Waiting::FlowNext(..)));
        if let Some(doc) = by_path(&self.docs, &p.path) {
            let query = self.follow_query(doc, &p, &step);
            self.begin_flow(query, true);
        } else if self.index.authorized {
            self.ask(
                "winc/readFile",
                json!({"path":p.path,"unsaved":true}),
                Waiting::FlowNext(self.research.stamp, p, step),
            );
        } else {
            self.flow_unavailable();
        }
    }
    pub(super) fn research_click(&mut self, id: &str, p: &Value) -> bool {
        match id {
            "flow" => {
                self.pending.retain(|_, w| {
                    !matches!(
                        w,
                        Waiting::References
                            | Waiting::ReferencesAt(_)
                            | Waiting::Flow
                            | Waiting::FlowNext(..)
                    )
                });
                self.ask("winc/getEditor", json!({"text":true}), Waiting::Flow);
                return true;
            }
            "flow-back" if self.research.flow => {
                if let Some(r) = self.research.previous.take() {
                    self.research = *r;
                }
            }
            _ if id.starts_with("flow-next-") => {
                self.next_flow(&id[10..]);
                return true;
            }
            "call-sites" => self.call_sites(),
            "callbacks" => self.callbacks(),
            "call-path" | "entry-points" => {
                let Some(origin) = self.graph.center.clone() else {
                    self.no_symbol();
                    return true;
                };
                if id == "call-path" {
                    self.ask("winc/showInput",json!({"title":self.lang.text("Shortest path to function","搜索到目标函数的最短路径"),"value":"","placeholder":self.lang.text("Exact function name","输入完整函数名")}),Waiting::Path(origin));
                } else {
                    self.start_path(origin, String::new());
                }
                return true;
            }
            "references" => {
                if self.reader.visible()
                    && self.reader.chosen_by_user
                    && let Some(place) = self
                        .reader
                        .chosen
                        .and_then(|i| self.reader.results.rows.get(i))
                        .map(|r| r.at.clone())
                {
                    self.start_references_place(place);
                    return true;
                }
                self.pending.retain(|_, w| {
                    !matches!(
                        w,
                        Waiting::References | Waiting::Flow | Waiting::FlowNext(..)
                    )
                });
                self.ask("winc/getEditor", json!({"text":true}), Waiting::References);
                return true;
            }
            "preview-references" => {
                if let Some(sel) = self.preview.as_ref().and_then(|v| v.selection.as_ref()) {
                    self.preview_action(&format!("sel-{}-refs", sel.stamp));
                } else if let Some(place) = self.preview.as_ref().map(|v| v.hit.place.clone()) {
                    self.start_references_place(place);
                } else {
                    self.no_symbol();
                }
                return true;
            }
            "report-close" => self.research = Research::default(),
            "report-all" => self.set_filter(RefFilter::All),
            "report-read" => self.set_filter(RefFilter::Read),
            "report-write" => self.set_filter(RefFilter::Write),
            "report-both" => self.set_filter(RefFilter::Both),
            "report-definition" => self.set_filter(RefFilter::Definition),
            "report-candidate" => self.set_filter(RefFilter::Ambiguous),
            "report-prev" => {
                self.research.page = self.research.page.saturating_sub(1);
            }
            "report-next" if (self.research.page + 1) * 32 < self.research.visible() => {
                self.research.page += 1;
            }
            "report-tree" if self.research.path => {
                if let Some(row) = p["item"]
                    .as_str()
                    .and_then(|v| v.parse().ok())
                    .and_then(|i: usize| self.research.result.rows.get(i))
                {
                    self.open_hit(Hit::local(row.place.clone()));
                }
                return true;
            }
            _ if id.starts_with("reference-target-") => {
                if self.research.sites
                    && let Some((stamp, index)) = id["reference-target-".len()..].split_once('-')
                    && stamp.parse().ok() == Some(self.research.stamp)
                    && let Ok(index) = index.parse::<usize>()
                    && let Some(target) = self
                        .research
                        .result
                        .rows
                        .get(index)
                        .and_then(|row| row.call_target.clone())
                {
                    self.open_hit(Hit::local(target));
                }
                return true;
            }
            _ if id.starts_with("reference-function-") || id.starts_with("reference-entry-") => {
                let (action, rest) = id
                    .split_once("-function-")
                    .map(|(_, rest)| ("function", rest))
                    .or_else(|| id.split_once("-entry-").map(|(_, rest)| ("entry", rest)))
                    .unwrap_or(("", ""));
                if let Some((stamp, index)) = rest.split_once('-')
                    && stamp.parse().ok() == Some(self.research.stamp)
                    && let Ok(index) = index.parse::<usize>()
                    && let Some(row) = self.research.result.rows.get(index)
                    && let Some(function) = if self.research.callbacks {
                        Some(row.place.clone())
                    } else {
                        row.function.clone()
                    }
                {
                    if action == "entry" {
                        self.start_path(function, String::new());
                    } else {
                        self.open_hit(Hit::local(function));
                    }
                }
                return true;
            }
            _ if id.starts_with("reference-") => {
                let r = &self.research;
                if !r.path
                    && let Some((stamp, index)) = id
                        .strip_prefix("reference-")
                        .and_then(|s| s.split_once('-'))
                    && stamp.parse().ok() == Some(r.stamp)
                    && let Ok(index) = index.parse::<usize>()
                    && let Some(row) = r.result.rows.get(index)
                    && r.shows(row.access)
                {
                    self.open_hit(Hit::local(row.place.clone()));
                }
                return true;
            }
            _ => return false,
        }
        self.render();
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::references::{Access, Row};
    #[test]
    fn reference_filters_count_and_select_access_kinds() {
        let at = |line| Place {
            path: r"D:\work\x.c".into(),
            name: "value".into(),
            line,
            column: 1,
        };
        let report = Report {
            rows: vec![
                Row::new(at(1), Access::Definition),
                Row::new(at(2), Access::Read),
                Row::new(at(3), Access::Write),
                Row::new(at(4), Access::Both),
                Row::new(at(5), Access::Candidate),
            ],
            partial: false,
            examined: 1,
        };
        let mut r = Research {
            result: report,
            ..Default::default()
        };
        assert_eq!(r.visible(), 5);
        assert_eq!(r.count(RefFilter::Read), 1);
        assert_eq!(r.count(RefFilter::Write), 1);
        assert_eq!(r.count(RefFilter::Both), 1);
        assert_eq!(r.count(RefFilter::Definition), 1);
        assert_eq!(r.count(RefFilter::Ambiguous), 1);
        r.filter = RefFilter::Write;
        assert_eq!(r.visible(), 1);
        assert!(r.shows(Access::Write) && !r.shows(Access::Read));
        r.path = true;
        assert!(r.shows(Access::Read));
    }
}
