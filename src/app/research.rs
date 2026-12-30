use super::*;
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
    pub page: usize,
    pub filter: RefFilter,
    pub due: Option<Instant>,
    pub result: Report,
    job: Option<Job>,
}
impl Research {
    pub fn shows(&self, access: Access) -> bool {
        self.path || self.filter.accepts(access)
    }
    pub fn count(&self, filter: RefFilter) -> usize {
        self.result
            .rows
            .iter()
            .filter(|row| filter.accepts(row.access))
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
    fn begin_references(&mut self, found: Option<(String, Job)>) {
        if let Some((title, job)) = found {
            self.next += 1;
            self.research = Research {
                stamp: self.next,
                title,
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
        self.begin_references(found);
    }
    pub(super) fn start_references(&mut self, at: (u64, usize, usize)) {
        let found = self
            .docs
            .get(&at.0)
            .and_then(|doc| self.index.references(&self.docs, doc, (at.1, at.2)));
        self.begin_references(found);
    }
    pub(super) fn start_references_place(&mut self, place: Place) {
        let open = self.docs.values().find(|d| same_path(&d.path, &place.path));
        if let Some(doc) = open {
            let found = self
                .index
                .references(&self.docs, doc, (place.line, place.column));
            self.begin_references(found);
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
    pub(super) fn research_click(&mut self, id: &str, p: &Value) -> bool {
        match id {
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
                self.pending
                    .retain(|_, w| !matches!(w, Waiting::References));
                self.ask("winc/getEditor", json!({"text":true}), Waiting::References);
                return true;
            }
            "preview-references" => {
                if let Some(place) = self.preview.as_ref().map(|v| v.hit.place.clone()) {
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
