use super::*;
use crate::index::references::{Job, Report};

#[derive(Default)]
pub struct Research {
    pub title: String,
    pub path: bool,
    pub page: usize,
    pub due: Option<Instant>,
    pub result: Report,
    job: Option<Job>,
}
impl App {
    pub(super) fn no_symbol(&mut self) {
        self.send("winc/notify",json!({"message":self.lang.text("Select an identifier first.","请先将光标放在标识符上。")}));
    }
    pub(super) fn start_references(&mut self, at: (u64, usize, usize)) {
        if let Some((title, job)) = self.index.references(&self.docs, at) {
            self.research = Research {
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
                self.pending
                    .retain(|_, w| !matches!(w, Waiting::References));
                self.ask("winc/getEditor", json!({"text":true}), Waiting::References);
                return true;
            }
            "report-close" => self.research = Research::default(),
            "report-prev" => self.research.page = self.research.page.saturating_sub(1),
            "report-next" if (self.research.page + 1) * 32 < self.research.result.rows.len() => {
                self.research.page += 1
            }
            "report-tree" => {
                if let Some((at, _)) = p["item"]
                    .as_str()
                    .and_then(|v| v.parse().ok())
                    .and_then(|i: usize| self.research.result.rows.get(i))
                {
                    self.open_hit(Hit::local(at.clone()));
                }
                return true;
            }
            _ => return false,
        }
        self.render();
        true
    }
}
