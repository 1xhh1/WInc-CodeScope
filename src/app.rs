use crate::index::{Folders, Index, local_root};
use crate::model::*;
use crate::preproc::{Branches, Inspector};
use crate::source::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub mod context;
mod grouping;
pub use grouping::{GroupBy, GroupRow, Grouped};
mod navigation;
mod preview_nav;
mod profiles;
mod project;
mod reader;
pub mod scenes;
mod workspace_ui;
pub use profiles::Profiles;
pub use project::{Bookmark, Project};
pub use workspace_ui::{Task, Trace};
mod research;
pub use navigation::GraphOptions;
pub use reader::{FILTERS, Reader, View};
pub use research::{RefFilter, Research};

enum Fallback {
    Empty,
    Unavailable(&'static str),
}

#[derive(Clone)]
struct Query {
    id: u64,
    rev: u64,
    target: Place,
    server: String,
    parent: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cancel {
    All,
    Preview,
    Graph,
}

#[derive(PartialEq, Eq)]
enum Refresh {
    Source,
    Filter,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BookmarkAction {
    Refresh,
    Save,
    Toggle,
}

enum Waiting {
    Watch,
    Unwatch,
    Defines,
    Editor,
    Mark,
    Bookmark { action: BookmarkAction, full: bool },
    BookmarkExport(PathBuf),
    BookmarkImportChoose,
    BookmarkImport,
    References,
    Flow,
    FlowNext(u64, Place, crate::index::references::flow::Step),
    Scene(Box<scenes::Scene>),
    SceneCursor(Box<scenes::Scene>),
    SceneCapture(Box<scenes::Scene>),
    Context(u64, String),
    ReferencesAt(Place),
    Sites(u64),
    Path(Place),
    Definition { start: Instant, full: bool },
    GraphExport(PathBuf),
    Pick(Vec<Place>),
    Servers(Query),
    Prepare(Query),
    Calls(Query, Direction),
    Read,
    Jump(Hit, Instant),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    #[default]
    Split,
    Graph,
    Details,
}

pub struct Candidates {
    pub title: String,
    pub targets: Vec<Place>,
    pub preview_stamp: Option<u64>,
}

#[derive(Default)]
pub struct App {
    pub panel: Panel,
    pub reader: Reader,
    pub graph_preview: bool,
    pub candidates: Option<Candidates>,
    observed_at: Option<(u64, usize, usize)>,
    pub folders: Option<Folders>,
    folder_generation: u64,
    pub lang: crate::locale::Lang,
    pub inspector: Option<Inspector>,
    pub branches: Option<Branches>,
    branch_version: Option<(u64, u64)>,
    pub defines: String,
    pub profiles: Profiles,
    pub show_branches: bool,
    pub editor_colors: bool,
    pub tint: bool,
    pub painted: Option<(u64, u64)>,
    followed: BTreeMap<u64, u64>,
    pub branch_line: usize,
    pub macro_page: usize,
    pub inspector_epoch: u64,
    pub inspected_at: Option<(u64, usize, usize)>,
    pub outbox: Vec<Value>,
    pub deadline: Option<Instant>,
    pub docs: Docs,
    pub index: Index,
    editor_callers: crate::index::EditorCallers,
    pub focus: Option<Direction>,
    pub chooser: Option<(usize, bool)>,
    pub choice_offset: usize,
    pub follow_call: bool,
    restore: Vec<(Direction, Vec<Place>)>,
    pending_definition: bool,
    pub subscribed: bool,
    pub live: bool,
    once: bool,
    selection_revision: Option<u64>,
    snapshot_needed: bool,
    index_refresh_pending: bool,
    semantic_deadline: Option<Instant>,
    semantic_results: [Option<Value>; 2],
    pub trail: Trail,
    pub positions: preview_nav::Positions,
    pub project: Project,
    pub context: context::Context,
    pub scenes: scenes::Scenes,
    pub research: Research,
    pub options: GraphOptions,
    pub groups: grouping::GroupState,
    pub graph: Graph,
    pub preview: Option<Preview>,
    pub preview_id: u64,
    pub marks: Marks,
    pub locked: bool,
    pub opened: bool,
    pub selected: Option<usize>,
    pub epoch: u64,
    pub active: Option<(u64, usize, usize)>,
    pub loading: bool,
    pub width: usize,
    pub height: usize,
    pub offsets: [usize; 2],
    pub show_list: bool,
    pub show_help: bool,
    pub show_marks: bool,
    pub show_trail: bool,
    pub task: Task,
    pub trace: Trace,
    pub bookmark_draft: String,
    pub bookmark_target: Option<Place>,
    pub bookmark_edit: Option<usize>,
    pub bookmark_edit_draft: String,
    pub bookmark_query: String,
    pub compat_040: bool,
    #[cfg(windows)]
    handoff: Option<crate::winc040::Jump>,
    pending: BTreeMap<u64, Waiting>,
    next: u64,
    force: bool,
}

impl App {
    fn send(&mut self, method: &str, params: Value) {
        self.outbox.push(event(method, params));
    }
    fn ask(&mut self, method: &str, params: Value, w: Waiting) {
        self.next += 1;
        self.pending.insert(self.next, w);
        let mut msg = event(method, params);
        msg["id"] = json!(self.next);
        self.outbox.push(msg);
    }
    fn cancel(&mut self, scope: Cancel) {
        let mut cancel = vec![];
        self.pending.retain(|&id, w| match w {
            Waiting::Mark
            | Waiting::Editor
            | Waiting::Bookmark { .. }
            | Waiting::BookmarkExport(_)
            | Waiting::BookmarkImportChoose
            | Waiting::BookmarkImport
            | Waiting::GraphExport(_)
            | Waiting::Watch
            | Waiting::Unwatch
            | Waiting::Context(..)
            | Waiting::Scene(_)
            | Waiting::SceneCursor(_)
            | Waiting::SceneCapture(_)
            | Waiting::Defines
            | Waiting::Definition { .. }
            | Waiting::Pick(_) => true,
            Waiting::Read if scope == Cancel::Graph => true,
            Waiting::Read => {
                cancel.push(id);
                false
            }
            _ if scope == Cancel::Preview => true,
            Waiting::Servers(_) => false,
            _ => {
                cancel.push(id);
                false
            }
        });
        for id in cancel {
            self.send("$/cancelRequest", json!({"id":id}));
        }
    }
    fn schedule(&mut self, force: bool) {
        if !self.opened {
            return;
        }
        self.force |= force;
        let local = self.active.is_some_and(|(id, ..)| {
            self.docs
                .get(&id)
                .is_some_and(|d| d.lang != "rust" && !d.dirty)
        });
        self.deadline = Some(
            Instant::now()
                + Duration::from_millis(if self.reader.auto && !force {
                    190
                } else if local && !force {
                    55
                } else {
                    170
                }),
        );
    }
    pub fn render(&mut self) {
        if self.opened {
            self.reconcile_trace();
            // A removed/hidden path must not leave an orphaned preview. Wait
            // for the final expansion batch before deciding it disappeared.
            if !self.loading
                && self.graph.expanding.is_none()
                && matches!(
                    self.preview.as_ref().and_then(|v| v.target.as_ref()),
                    Some(PreviewTarget::Branch { .. })
                )
                && self.preview_branch().is_none()
            {
                self.close_preview();
            }
            if self
                .candidates
                .as_ref()
                .and_then(|c| c.preview_stamp)
                .is_some_and(|stamp| !self.preview_is_current(stamp))
            {
                self.candidates = None;
            }
            self.send(
                "winc/render",
                json!({"page":"explore","nodes":crate::ui::render(self)}),
            );
        }
    }
    fn watch(&mut self) {
        // Collapsing a Winc 0.4 dock is not pageClosed. Default to taking
        // exactly one caret sample per explicit refresh, then detach.
        self.once = !self.live && !self.reader.tracking();
        self.send("winc/watchSelection", json!({"enabled":true}));
    }
    fn workspace(&mut self, p: &Value) {
        self.positions = Default::default();
        self.project = Project::default();
        self.scenes = scenes::Scenes::default();
        self.context = context::Context::default();
        self.panel = Panel::Split;
        self.research = Research::default();
        self.reader.reset();
        self.observed_at = None;
        self.folders = None;
        self.index.set_root(local_root(p));
        self.index.lang = self.lang;
        self.defines.clear();
        self.profiles = Profiles::default();
        self.inspector = None;
        self.inspected_at = None;
        self.branches = None;
        self.branch_version = None;
        self.followed.clear();
        self.candidates = None;
        self.show_branches = false;
        self.tint = false;
        self.pending_definition = false;
        self.snapshot_needed = false;
        self.selection_revision = None;
        self.subscribed = false;
        self.live = false;
        self.once = false;
        self.task = Task::Calls;
        self.trace = Trace::default();
        self.bookmark_draft.clear();
        self.bookmark_target = None;
        self.bookmark_edit = None;
        self.bookmark_edit_draft.clear();
        self.bookmark_query.clear();
    }
    // Winc 0.4 has no standalone file permission query. A nonempty filter
    // checks WorkspaceFiles. Queue the unsubscribe immediately, before either
    // reply. Never watch source patterns or act on file notifications.
    fn authorize(&mut self) {
        if self.index.root.is_none() || self.index.authorized || self.index.waiting {
            return;
        }
        self.index.waiting = true;
        self.index.denied = false;
        self.ask(
            "winc/watchFiles",
            json!({"patterns":[".codescope-permission-probe"]}),
            Waiting::Watch,
        );
        self.ask(
            "winc/watchFiles",
            json!({"patterns":null}),
            Waiting::Unwatch,
        );
    }
    pub fn wake_at(&self) -> Option<Instant> {
        let next = self
            .deadline
            .into_iter()
            .chain(self.index.due)
            .chain(self.project.due)
            .chain(self.graph.expanding.map(|(_, due)| due))
            .chain(self.index.save_due)
            .chain(self.reader.due)
            .chain(self.research.due)
            .chain(self.profiles.due)
            .chain(self.semantic_deadline)
            .min();
        #[cfg(windows)]
        let next = next
            .into_iter()
            .chain(self.handoff.as_ref().map(|j| j.due))
            .min();
        next
    }
    pub fn tick(&mut self) {
        let now = Instant::now();
        #[cfg(windows)]
        if let Some(jump) = &mut self.handoff
            && jump.due <= now
            && let Some(accepted) = jump.poll(now)
            && let Some(jump) = self.handoff.take()
        {
            if !accepted {
                self.jump_failed(jump.target, crate::winc040::unavailable(self.lang));
            } else if self.task == Task::Bookmarks {
                self.arrived_at_bookmark(&jump.target);
                self.render();
            }
        }
        if self.semantic_deadline.is_some_and(|due| due <= now) {
            self.stop_semantic();
            self.send(
                "winc/notify",
                json!({"message":self.lang.text("Language server timed out. Showing local results.", "语言服务响应超时，继续显示本地结果")}),
            );
            self.render();
        }
        if let Some((cursor, due)) = self.graph.expanding
            && due <= now
        {
            self.expand_batch(cursor);
            // The start frame already shows progress. Keep serving clicks
            // between batches without flooding Winc's SVG rasterizer.
            if self.graph.expanding.is_none() {
                self.render();
            }
        }
        if self.project.due.is_some_and(|t| t <= now) {
            self.save_project();
        }
        if self.index.save_due.is_some_and(|due| due <= now) {
            self.index.flush_saves();
        }
        if self.index.due.is_some_and(|due| due <= now) {
            if self.index.poll() {
                self.index_updated();
            } else {
                self.render();
            }
        }
        if self.deadline.is_some_and(|at| at <= now) {
            self.refresh();
        }
        if self.profiles.due.is_some_and(|t| t <= now) {
            self.poll_conditions();
        }
        if self.research.due.is_some_and(|t| t <= now) {
            self.poll_research();
        }
        if self.reader.due.is_some_and(|at| at <= now) {
            self.reader_tick();
        }
    }
    fn index_updated(&mut self) {
        self.editor_callers = Default::default();
        self.update_conditions();
        self.reader.invalidate();
        if self.opened
            && (self.graph.center.is_some() || self.active.is_some() && !self.snapshot_needed)
        {
            // One direction may have received [] before indexing finished.
            // Recheck after the other direction or the current jump settles.
            if self.loading
                || self
                    .pending
                    .values()
                    .any(|w| matches!(w, Waiting::Jump(..)))
            {
                self.index_refresh_pending = true;
                self.render();
                return;
            }
            self.force = true;
            self.refresh();
        } else {
            if self.reader.visible() {
                self.refresh_reader(true);
            }
            self.render();
        }
    }
    fn selection(&mut self, p: &Value) {
        let s = &p["selections"][0];
        let point = if s["reversed"] == true {
            &s["start"]
        } else {
            &s["end"]
        };
        let next = p["document"]
            .as_u64()
            .zip(coords(point))
            .map(|(id, (l, c))| (id, l, c));
        let revision = p["revision"].as_u64();
        if self.force || next != self.active || revision != self.selection_revision {
            let doc_changed = next.map(|x| x.0) != self.active.map(|x| x.0)
                || revision != self.selection_revision;
            if doc_changed && self.reader.visible() {
                self.reader.invalidate();
            }
            self.active = next;
            self.selection_revision = revision;
            self.snapshot_needed = next.is_some_and(|(id, ..)| {
                self.docs
                    .get(&id)
                    .is_none_or(|d| revision.is_some_and(|rev| rev != d.revision))
            });
            self.schedule(false);
        }
    }
    // Snapshot-only hosts usually need one editor. Also retain the pinned
    // definition so a jump cannot replace unsaved calls with the disk index.
    fn replace_snapshot(&mut self, r: &Value) {
        if !self.subscribed {
            let path = r["path"]
                .as_str()
                .unwrap_or_default()
                .trim_start_matches(r"\\?\");
            let pinned = self
                .graph
                .center
                .as_ref()
                .filter(|p| self.locked && !same_path(&p.path, path));
            // With the graph pinned to A, a preview of B can jump to C. Move
            // B into the preview before evicting it from the editor overlay.
            // This keeps its links and scroll position without another read.
            if let Some(view) = &mut self.preview
                && let Some(PreviewSource::Buffer { id, revision }) = view.source
                && !same_path(&view.hit.place.path, path)
                && pinned.is_none_or(|p| !same_path(&p.path, &view.hit.place.path))
                && self.docs.get(&id).is_some_and(|d| {
                    !d.dirty && d.revision == revision && same_path(&d.path, &view.hit.place.path)
                })
                && let Some(doc) = self.docs.remove(&id)
            {
                view.source = Some(PreviewSource::File {
                    doc: Box::new(doc),
                    editor: Some(id),
                });
            }
            self.docs
                .retain(|_, d| pinned.is_some_and(|p| same_path(&p.path, &d.path)));
        }
        self.upsert(r);
    }
    fn upsert(&mut self, p: &Value) {
        self.editor_callers = Default::default();
        if let Some(id) = p["document"].as_u64() {
            if let Some(doc) = Doc::from(p) {
                if !self.index.includes(&doc.path) {
                    self.docs.remove(&id);
                    return;
                }
                if self
                    .docs
                    .get(&id)
                    .is_some_and(|old| old.revision > doc.revision)
                {
                    return;
                }
                let new = self.docs.insert(id, doc).is_none();
                // A navigation can open a previously closed LSP target. Keep
                // the existing graph, its expansion state and its selection.
                self.schedule(self.index.complete || !(self.locked && new));
                if self.locked && new {
                    self.render();
                }
            } else {
                self.docs.remove(&id);
            }
        }
    }
    pub fn receive(&mut self, msg: &Value) {
        let p = &msg["params"];
        let id = p["document"].as_u64();
        let Some(method) = msg["method"].as_str() else {
            if let Some(w) = msg["id"].as_u64().and_then(|id| self.pending.remove(&id)) {
                self.reply(w, &msg["result"]);
            }
            return;
        };
        if matches!(
            method,
            "winc/documentOpened" | "winc/documentChanged" | "winc/documentClosed"
        ) {
            self.editor_callers = Default::default();
            if let Some(view) = &mut self.preview
                && let Some(PreviewSource::File {
                    doc,
                    editor: Some(old),
                }) = &view.source
                && id == Some(*old)
                && (method == "winc/documentClosed" || p["revision"] != doc.revision)
            {
                view.source = None;
            }
        }
        match method {
            "winc/initialize" => {
                self.lang = crate::locale::Lang::from_tag(p["locale"].as_str().unwrap_or_default());
                self.compat_040 = p["version"].as_str().is_some_and(|s| {
                    s.trim().trim_start_matches('v').split(['-', '+']).next() == Some("0.4.0")
                });
                self.follow_call = true;
                // Some hosts expose SVG without interactive regions.
                if let Some(fields) = p["capabilities"]["nodeProperties"].as_object() {
                    self.show_list = !fields
                        .get("svg")
                        .and_then(Value::as_array)
                        .is_some_and(|v| v.iter().any(|s| s == "hotspots"));
                }
                self.workspace(&p["workspace"]);
            }
            "winc/workspaceChanged" => {
                if self.index.root.is_some() && self.index.root == local_root(p) {
                    return;
                }
                self.save_project();
                self.cancel_navigation();
                self.cancel(Cancel::All);
                self.clear_tint();
                self.pending.clear();
                self.docs.clear();
                self.active = None;
                self.marks = Marks::default();
                self.trail = Trail::default();
                self.options = GraphOptions::default();
                self.locked = false;
                self.deadline = None;
                self.force = false;
                self.restore.clear();
                self.reset_graph(None);
                self.workspace(p);
                if self.opened {
                    self.send("winc/watchSelection", json!({"enabled":false}));
                    self.render();
                }
            }
            // Optional editor colors require a subscription on Winc 0.4.
            // Do not load/parse or index subscribed text on open/save/change.
            "winc/documentOpened" | "winc/documentChanged" | "winc/documentClosed"
                if self.editor_colors =>
            {
                if let Some(id) = id {
                    if method == "winc/documentClosed" {
                        self.followed.remove(&id);
                        if self.painted.is_some_and(|p| p.0 == id) {
                            self.painted = None;
                        }
                        self.docs.remove(&id);
                    } else if let Some(rev) = p["revision"].as_u64() {
                        self.followed.insert(id, rev);
                        if self.painted.is_some_and(|p| p.0 == id && rev != p.1) {
                            self.clear_tint();
                        }
                        if self.docs.get(&id).is_some_and(|d| d.revision != rev) {
                            self.docs.remove(&id);
                        }
                    }
                }
            }
            "winc/documentOpened" => {
                self.subscribed = true;
                self.upsert(p);
                if self.active.is_some_and(|(id, ..)| {
                    self.docs.get(&id).is_some_and(|d| {
                        self.selection_revision.is_none_or(|rev| d.revision == rev)
                    })
                }) {
                    self.snapshot_needed = false;
                }
            }
            "winc/documentSaved" if p["remote"].is_null() => {
                if let Some(path) = p["path"].as_str() {
                    self.index.saved(path);
                }
            }
            "winc/documentChanged" => {
                if let Some(id) = id {
                    if let Some(d) = self.docs.get_mut(&id)
                        && d.change(p).is_none()
                    {
                        self.docs.remove(&id);
                        if self.opened && self.active.is_some_and(|a| a.0 == id) {
                            self.ask("winc/getEditor", json!({"text":true}), Waiting::Editor);
                        }
                    }
                    if self.docs.contains_key(&id) || self.active.is_some_and(|a| a.0 == id) {
                        self.schedule(true);
                    }
                }
            }
            "winc/documentClosed" => {
                if let Some(id) = id {
                    if let Some(d) = self.docs.remove(&id)
                        && self.graph.center.as_ref().is_some_and(|c| {
                            same_path(&c.path, &d.path)
                                && self.index.search(&self.docs).find(c).is_none()
                        })
                    {
                        self.locked = false;
                    }
                    if self.active.is_some_and(|a| a.0 == id) {
                        self.active = None;
                    }
                    self.schedule(true);
                }
            }
            "winc/selectionChanged"
                if self.opened
                    && (self.once || self.live || self.subscribed || self.reader.tracking()) =>
            {
                if std::mem::take(&mut self.once) && !self.live {
                    self.send("winc/watchSelection", json!({"enabled":false}));
                }
                self.selection(p);
            }
            "winc/pageOpened" if p["page"] == "explore" => {
                self.opened = true;
                if self.index.authorized && self.profiles.linked {
                    self.update_conditions();
                }
                self.authorize();
                self.resize(p);
                self.watch();
                self.render();
                self.schedule(true);
            }
            "winc/pageResized" | "winc/pageMoved" if p["page"] == "explore" => {
                self.resize(p);
                self.render();
            }
            "winc/pageClosed" if self.opened => {
                self.save_project();
                self.opened = false;
                self.positions = Default::default();
                self.close_context();
                self.scenes.open = false;
                self.graph.expanding = None;
                self.update_conditions();
                self.research = Research::default();
                self.candidates = None;
                self.reader.reset();
                self.close_preview();
                self.folders = None;
                self.clear_tint();
                self.inspector = None;
                self.inspected_at = None;
                self.branches = None;
                self.branch_version = None;
                self.tint = false;
                self.live = false;
                self.once = false;
                self.send("winc/watchSelection", json!({"enabled":false}));
                self.index.stop();
                self.deadline = None;
                self.force = false;
                self.active = None;
                self.selection_revision = None;
                self.snapshot_needed = false;
                self.pending.retain(|_, w| {
                    !matches!(
                        w,
                        Waiting::Editor
                            | Waiting::Context(..)
                            | Waiting::Scene(_)
                            | Waiting::SceneCursor(_)
                            | Waiting::SceneCapture(_)
                            | Waiting::Defines
                            | Waiting::Flow
                            | Waiting::FlowNext(..)
                            | Waiting::References
                            | Waiting::ReferencesAt(_)
                    )
                });
                self.stop_semantic();
                self.cancel(Cancel::All);
            }
            "winc/input" | "winc/submit"
                if self.opened
                    && p["page"] == "explore"
                    && p["id"] == "graph-prefixes"
                    && self.options.group_by == GroupBy::Prefix =>
            {
                let prefixes: String = p["value"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(256)
                    .collect();
                if prefixes != self.options.prefixes {
                    self.changed_project();
                    let preview = self.preview_branch();
                    self.options.prefixes = prefixes;
                    self.reset_groups(false);
                    if let Some(i) = preview {
                        crate::diagram::anchor(self, i);
                    }
                }
                if method == "winc/submit" {
                    self.render();
                }
            }
            "winc/input" | "winc/submit"
                if self.opened && p["page"] == "explore" && p["id"] == "exclude-names" =>
            {
                self.changed_project();
                self.options.exclude = p["value"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(512)
                    .collect();
                if method == "winc/submit" {
                    self.rebuild_graph();
                }
            }
            "winc/input" | "winc/submit"
                if self.opened && p["page"] == "explore" && p["id"] == "graph-filter-files" =>
            {
                self.changed_project();
                self.options.file_filter = p["value"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(1024)
                    .collect();
                if method == "winc/submit" {
                    self.rebuild_graph();
                }
            }
            "winc/input" | "winc/submit"
                if self.opened
                    && self.context.open
                    && p["id"] == "context-prompt"
                    && p["page"] == "explore" =>
            {
                self.context_input(p)
            }
            "winc/key"
                if self.opened
                    && self.task == Task::Bookmarks
                    && p["id"]
                        .as_str()
                        .is_some_and(|id| id.starts_with("bookmark-"))
                    && p["page"] == "explore"
                    && p["key"] == "escape" =>
            {
                match p["id"].as_str() {
                    Some("bookmark-search") => {
                        self.bookmark_click("bookmark-filter-clear", p);
                    }
                    Some("bookmark-edit-text") => {
                        self.bookmark_click("bookmark-edit-cancel", p);
                    }
                    _ => (),
                }
            }
            "winc/input" | "winc/key" | "winc/submit" | "winc/change"
                if self.opened
                    && p["page"] == "explore"
                    && p["id"].as_str().is_some_and(|id| id.starts_with("symbol-")) =>
            {
                self.reader_event(method, p)
            }
            "winc/change" if self.opened && p["page"] == "explore" && p["property"] == "value" => {
                if let (Some(folders), Some(id), Some(value)) =
                    (&mut self.folders, p["id"].as_str(), p["value"].as_bool())
                    && let Some(key) = id.strip_prefix("folder-")
                    && folders.change(key, Some(value))
                {
                    self.render();
                }
            }
            "winc/click" | "winc/activate" if self.opened => self.click(p),
            "winc/action" if p["action"] == "mark" => self.ask_mark(),
            "winc/action" if p["action"] == "definition" => {
                if self.index.root.is_some() && !self.index.authorized {
                    self.pending_definition = true;
                    self.authorize();
                } else {
                    self.ask_definition();
                }
            }
            "winc/action" if p["action"] == "lock" => self.toggle_lock(),
            "winc/action" if p["action"] == "bookmark" => {
                self.switch_task(Task::Bookmarks);
                self.authorize();
                self.request_bookmark(BookmarkAction::Toggle);
                self.render();
            }
            "winc/input" | "winc/submit"
                if self.opened && p["page"] == "explore" && p["id"] == "bookmark-note" =>
            {
                self.bookmark_draft = p["value"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !matches!(c, '\0' | '\n' | '\r'))
                    .take(2048)
                    .collect();
                if method == "winc/submit" {
                    self.request_bookmark(BookmarkAction::Save);
                }
            }
            "winc/input" | "winc/submit"
                if self.opened && p["page"] == "explore" && p["id"] == "bookmark-search" =>
            {
                self.project.confirm_clear = false;
                self.bookmark_query = p["value"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(256)
                    .collect();
                self.render();
            }
            "winc/input" | "winc/submit"
                if self.opened && p["page"] == "explore" && p["id"] == "bookmark-edit-text" =>
            {
                self.bookmark_edit_draft = p["value"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .filter(|c| !matches!(c, '\0' | '\n' | '\r'))
                    .take(2048)
                    .collect();
                if method == "winc/submit" {
                    self.save_bookmark_edit();
                }
            }
            _ => (),
        }
    }
    fn resize(&mut self, p: &Value) {
        if let Some(w) = p["width"].as_f64().filter(|w| *w > 0.) {
            self.width = (w.floor() as usize).clamp(180, 2400);
        }
        if let Some(h) = p["height"].as_f64().filter(|h| *h > 0.) {
            self.height = (h.floor() as usize).clamp(1, 4096);
        }
    }
    fn reset_graph(&mut self, center: Option<Place>) {
        self.reset_queries(center, Cancel::All);
    }
    fn reset_queries(&mut self, center: Option<Place>, scope: Cancel) {
        self.cancel(scope);
        self.semantic_deadline = None;
        self.semantic_results = [None, None];
        self.index_refresh_pending = false;
        self.epoch += 1;
        self.editor_callers = Default::default();
        self.profiles.unknown = false;
        if self
            .graph
            .center
            .as_ref()
            .zip(center.as_ref())
            .is_none_or(|(a, b)| !a.same(b))
        {
            self.trace.reset_path();
            self.groups.set_all(false);
        }
        self.graph = Graph {
            center: center.clone(),
            ..Graph::default()
        };
        self.preview = None;
        self.graph_preview = false;
        self.reader.clear_context();
        self.selected = None;
        self.chooser = None;
        self.offsets = [0; 2];
        self.loading = false;
    }

    fn parse_dirty(&mut self) {
        self.overlay_conditions();
        let marked = self.marks.iter().any(|s| !s.is_empty());
        for (&id, d) in &mut self.docs {
            if d.dirty {
                d.parse();
                if marked {
                    self.outbox
                        .push(event("winc/setColors", d.colors(id, &self.marks)));
                }
            }
        }
    }
    pub fn refresh(&mut self) {
        self.deadline = None;
        if !self.opened {
            return;
        }
        if self.snapshot_needed {
            if !self.pending.values().any(|w| matches!(w, Waiting::Editor)) {
                self.ask("winc/getEditor", json!({"text":true}), Waiting::Editor);
            }
            return;
        }
        let force = std::mem::take(&mut self.force);
        self.parse_dirty();
        if !self.project.bookmarks.is_empty() {
            self.reconcile_bookmarks();
        }
        let changed = self.inspect_macros(None, force);
        let refresh_reader = self.reader.visible() || self.reader.auto;
        let moved = self.active != self.observed_at;
        let search = self.index.search(&self.docs);
        let cursor_changed = self.locked && self.active != self.observed_at;
        self.observed_at = self.active;
        let place = if self.locked {
            self.graph
                .center
                .as_ref()
                .and_then(|old| search.find(old))
                .map(|f| f.place)
        } else {
            self.active.and_then(|(doc, l, c)| {
                let f = self.docs.get(&doc)?.enclosing(l, c)?;
                if self.follow_call
                    && let Some(call) = f.calls.iter().find(|p| {
                        p.line == l && (p.column..=p.column + p.name.chars().count()).contains(&c)
                    })
                {
                    let defs = search.definitions(call);
                    if defs.len() == 1 {
                        return defs.into_iter().next();
                    }
                }
                Some(f.place.clone())
            })
        };
        if !force && self.graph.center == place {
            let before = self.selected;
            if cursor_changed
                && (self.preview.is_none() || self.reader.auto)
                && self.chooser.is_none()
            {
                self.observe_cursor();
            }
            if refresh_reader && (moved || self.reader.visible() && self.reader.file.is_none()) {
                self.refresh_reader(false);
            }
            if changed
                || self.selected != before
                || refresh_reader
                || (cursor_changed && self.profiles.due.is_some())
            {
                self.render();
            }
            return;
        }
        self.reset_preserving_graph(place.clone(), Refresh::Source);
        let Some(center) = place else {
            self.locked = false;
            if refresh_reader {
                self.refresh_reader(force);
            }
            self.render();
            return;
        };
        if !self.locked {
            if self.trail.past.last() != Some(&center) {
                self.changed_project();
            }
            self.trail.visit(&center);
        }
        self.start_query(center, None, false);
        if self.locked {
            self.observe_cursor();
        }
        if refresh_reader {
            self.refresh_reader(force);
        }
        self.render();
    }
    // While pinned, follow the inspected symbol without re-centering the graph.
    fn observe_cursor(&mut self) {
        if self.preview.as_ref().is_some_and(|v| v.target.is_some()) && !self.reader.automatic {
            return;
        }
        self.selected = self.active.and_then(|(id, line, column)| {
            let doc = self.docs.get(&id)?;
            let f = doc.enclosing(line, column)?;
            let nodes = &self.graph.nodes;
            if self.follow_call
                && let Some(site) = f.calls.iter().find(|p| {
                    p.line == line
                        && (p.column..=p.column + p.name.chars().count()).contains(&column)
                })
            {
                if let Some(i) = nodes
                    .iter()
                    .position(|n| n.dir == Direction::Out && n.sites.iter().any(|s| s.same(site)))
                {
                    return Some(i);
                }
                if let [def] = self.index.search(&self.docs).definitions(site).as_slice()
                    && !self.graph.center.as_ref().is_some_and(|p| p.same(def))
                {
                    return nodes.iter().position(|n| n.hit.place.same(def));
                }
            }
            if self.graph.center.as_ref().is_some_and(|p| p.same(&f.place)) {
                return None;
            }
            nodes.iter().position(|n| n.hit.place.same(&f.place))
        });
        if let Some(i) = self.selected {
            crate::diagram::anchor(self, i);
        }
    }
    fn directions(&self, q: &Query) -> Vec<Direction> {
        q.parent
            .map_or_else(|| BOTH.to_vec(), |i| vec![self.graph.nodes[i].dir])
    }
    // Editor snapshots and the later conditional-filter result can both
    // refresh the same tree. Never interpret either as a new graph command.
    fn reset_preserving_graph(&mut self, center: Option<Place>, refresh: Refresh) {
        self.restore.clear();
        let same = self
            .graph
            .center
            .as_ref()
            .zip(center.as_ref())
            .is_some_and(|(a, b)| a.same(b));
        let expansion = self.graph.expansion;
        let offsets = self.offsets;
        if same && expansion == Expansion::Manual {
            for dir in BOTH {
                for i in crate::diagram::visible_nodes(&self.graph, dir) {
                    if self.graph.nodes[i].expanded {
                        self.restore.push((dir, self.graph.branch_path(i)));
                    }
                }
            }
        }
        // The editor can follow our link to a different function (or a header).
        // Keep the selected source excerpt without lighting the new center's eye.
        let following = self.following_preview_jump();
        let mut saved = self
            .preview
            .take()
            .filter(|v| !self.reader.visible() && (same && v.target.is_some() || following));
        if !same && let Some(v) = &mut saved {
            v.target = None;
        }
        let automatic = self.reader.automatic;
        let shown = self.graph_preview;
        // A filter only changes edges. Keep the snippet or outstanding read
        // even when the condition worker finishes before the host replies.
        let keep_read = saved.as_ref().is_some_and(|v| {
            refresh == Refresh::Filter || v.selection.is_some() && v.document(&self.docs).is_some()
        });
        self.reset_queries(
            center,
            if keep_read {
                Cancel::Graph
            } else {
                Cancel::All
            },
        );
        if same {
            self.graph.expansion = expansion;
            self.offsets = offsets;
        }
        if let Some(view) = saved {
            if keep_read {
                self.preview = Some(view);
            } else {
                self.load_preview(view.hit);
                self.preview.as_mut().unwrap().target = view.target;
            }
            self.reader.automatic = automatic;
            self.graph_preview = shown;
        }
    }
    fn restore_paths(&mut self) {
        if self.loading {
            return;
        }
        self.expand_levels();
        if self.restore.is_empty() {
            return;
        }
        for (dir, chain) in std::mem::take(&mut self.restore) {
            let mut parent: Option<usize> = None;
            for place in chain.iter().rev() {
                let ids = match parent {
                    None => &self.graph.roots[dir.slot()],
                    Some(i) => &self.graph.nodes[i].children,
                };
                let Some(&i) = ids
                    .iter()
                    .find(|&&i| self.graph.nodes[i].hit.place.same(place))
                else {
                    break;
                };
                let node = &mut self.graph.nodes[i];
                if !node.expandable(&self.docs) || !node.indexed {
                    break;
                }
                if !node.loaded {
                    node.expanded = true;
                    let q = Query {
                        id: 0,
                        rev: 0,
                        target: place.clone(),
                        server: String::new(),
                        parent: Some(i),
                    };
                    self.fallback_one(
                        &q,
                        dir,
                        Fallback::Unavailable(self.lang.text("Workspace index", "工程索引")),
                    );
                }
                parent = Some(i);
            }
        }
    }
    pub fn local_mode(&self) -> bool {
        self.graph.center.as_ref().is_some_and(|p| {
            by_path(&self.docs, &p.path).map_or_else(
                || crate::index::language(std::path::Path::new(&p.path)) != Some("rust"),
                |d| d.lang != "rust",
            )
        })
    }
    pub fn checking(&self) -> bool {
        self.semantic_deadline.is_some()
    }
    fn stop_semantic(&mut self) {
        if self.semantic_deadline.take().is_none() {
            return;
        }
        self.semantic_results = [None, None];
        let mut ids = vec![];
        self.pending.retain(|&id, w| match w {
            Waiting::Servers(_) => false,
            Waiting::Prepare(_) | Waiting::Calls(..) => {
                ids.push(id);
                false
            }
            _ => true,
        });
        for id in ids {
            self.send("$/cancelRequest", json!({"id":id}));
        }
    }
    fn start_query(&mut self, target: Place, parent: Option<usize>, manual: bool) {
        // Winc restricts LSP calls to the subscribed document's own URI.
        let found = self
            .docs
            .iter()
            .find(|(_, d)| same_path(&d.path, &target.path));
        let Some((&id, d)) = found else {
            let q = Query {
                id: 0,
                rev: 0,
                target,
                parent,
                server: String::new(),
            };
            self.fallback(&q, self.lang.text("Workspace index", "工程索引"));
            self.restore_paths();
            return;
        };
        let q = Query {
            id,
            rev: d.revision,
            target,
            server: String::new(),
            parent,
        };
        // C/C++ navigation is entirely local, even if a busy clangd is
        // registered. A manual check does not clear the interactive graph.
        if !manual && (!self.subscribed || d.lang != "rust") {
            self.fallback(&q, self.lang.text("Open files", "已打开文件"));
            self.restore_paths();
            return;
        }
        if manual {
            self.semantic_deadline = Some(Instant::now() + Duration::from_secs(3));
        } else if parent.is_none() {
            self.loading = true;
        }
        if self.pending.len() >= 8 {
            if parent.is_none() {
                self.loading = false;
            }
            self.fallback(&q, self.lang.text("Busy", "请求繁忙"));
            return;
        }
        self.ask(
            "winc/lspServers",
            json!({"document":id}),
            Waiting::Servers(q),
        );
    }
    fn fallback_one(&mut self, q: &Query, dir: Direction, reason: Fallback) {
        let search = self
            .index
            .search(&self.docs)
            .with_callers(&self.editor_callers);
        let mut relations = search.graph_calls(&q.target, dir == Direction::In);
        if let Some(map) = &self.profiles.map {
            self.profiles.unknown |= map.filter(&mut relations);
        }
        relations.retain(|r| self.accept_call(&r.place, r.is_macro, r.unresolved));
        let child_depth = q
            .parent
            .map_or(1, |i| self.graph.nodes[i].depth.saturating_add(1));
        if self.options.max_depth > 0 && child_depth > self.options.max_depth {
            relations.clear();
        }
        // Respect an empty server answer unless we have local evidence.
        if matches!(reason, Fallback::Empty) && relations.is_empty() {
            self.graph.populate(q.parent, dir, vec![], &q.server);
            return;
        }
        let indexed = self.index.complete;

        let label = match reason {
            Fallback::Empty if indexed => self
                .lang
                .text(
                    "Index match · No language server results",
                    "索引推测 · 语言服务返回空结果",
                )
                .into(),
            Fallback::Empty => self
                .lang
                .text(
                    "Syntax match · No language server results",
                    "语法推测 · 语言服务返回空结果",
                )
                .into(),
            Fallback::Unavailable(_) if indexed => self
                .lang
                .text("Index match · By name", "索引推测 · 按函数名匹配")
                .into(),
            Fallback::Unavailable(why) => {
                localized!(self.lang, "Syntax match · {why}", "语法推测 · {why}")
            }
        };
        let hits = relations
            .iter()
            .map(|r| Hit::local(r.place.clone()))
            .collect();
        let first = self.graph.nodes.len();
        self.graph.populate(q.parent, dir, hits, &label);
        if q.parent.is_none() {
            self.graph.inferred[dir.slot()] = true;
        }
        for (node, rel) in self.graph.nodes[first..].iter_mut().zip(relations) {
            node.call_site = rel.unresolved;
            node.is_macro = rel.is_macro;
            node.role = rel.role;
            node.via = rel.via;
            node.indexed = !node.call_site && !node.is_macro;
            node.sites = rel.sites;
            node.alternatives = rel.alternatives;
            if self.index.complete
                && !self.index.busy()
                && !node.call_site
                && by_path(&self.docs, &node.hit.place.path).is_none()
                && !search.has_calls(&node.hit.place, dir == Direction::In)
            {
                node.loaded = true;
            }
        }
    }
    fn fallback(&mut self, q: &Query, why: &'static str) {
        if self.checking() && q.parent.is_none() {
            self.stop_semantic();
            self.send(
                "winc/notify",
                json!({"message":localized!(self.lang, "{why}. Showing local results.", "{why}，继续显示本地结果")}),
            );
            self.render();
            return;
        }
        for dir in self.directions(q) {
            self.fallback_one(q, dir, Fallback::Unavailable(why));
        }
    }
    fn lsp(&mut self, q: &Query, method: &str, params: Value, w: Waiting) {
        self.ask(
            "winc/lspRequest",
            json!({"document":q.id,"revision":q.rev,
            "server":q.server,"method":method,"params":params}),
            w,
        );
    }
    fn reply(&mut self, w: Waiting, r: &Value) {
        match &w {
            Waiting::Servers(q) | Waiting::Prepare(q) | Waiting::Calls(q, _)
                if !self.docs.get(&q.id).is_some_and(|d| d.revision == q.rev) =>
            {
                return;
            }
            _ => (),
        }
        match w {
            Waiting::Watch | Waiting::Unwatch => {
                self.index.denied |= !r.is_object();
                if self
                    .pending
                    .values()
                    .any(|w| matches!(w, Waiting::Watch | Waiting::Unwatch))
                {
                    return;
                }
                self.index.waiting = false;
                self.index.authorized = !self.index.denied;
                let jump = std::mem::take(&mut self.pending_definition);
                if self.index.authorized && (self.opened || jump) {
                    self.index.restore();
                    self.restore_project();
                } else if self.index.authorized {
                    // The page was closed before the permission reply. Stay idle.
                    self.index.authorized = false;
                }
                if jump {
                    if self.index.authorized {
                        self.ask_definition();
                    } else {
                        self.send("winc/notify", json!({"message":self.index.status()}));
                    }
                }
                self.index_updated();
                return;
            }
            Waiting::Defines => {
                if let Some(input) = r["value"].as_str() {
                    if crate::preproc::flags(input).is_some() {
                        if self.defines != input.trim() {
                            self.changed_project();
                            self.defines = input.trim().to_owned();
                            self.profiles.values[self.profiles.selected].clone_from(&self.defines);
                            self.update_conditions();
                            self.branch_version = None;
                        }
                        self.show_branches = true;
                        self.inspect_macros(None, true);
                        self.render();
                    } else {
                        self.send("winc/notify",json!({"message":self.lang.text("Use NAME, NAME=number or -UNAME. Separate entries with spaces or semicolons.","请输入 NAME、NAME=数值 或 -UNAME，用空格或分号分隔。")}));
                    }
                }
                return;
            }
            Waiting::Path(origin) => {
                if self.opened
                    && let Some(goal) = r["value"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && s.len() <= 256)
                {
                    self.start_path(origin, goal.into());
                }
                return;
            }
            Waiting::Context(stamp, path) => {
                self.context_reply(stamp, &path, r);
                return;
            }
            Waiting::SceneCapture(scene) => {
                self.capture_scene(*scene, r);
                return;
            }
            Waiting::SceneCursor(scene) => {
                self.resume_reply(*scene, r);
                return;
            }
            Waiting::Scene(scene) => {
                self.name_scene(*scene, r);
                return;
            }
            Waiting::FlowNext(stamp, p, step) => {
                if self.research.flow && self.research.stamp == stamp {
                    let Some(text) = r["text"].as_str().filter(|s| s.len() <= MAX_TEXT) else {
                        self.flow_unavailable();
                        return;
                    };
                    let mut d = Doc::new(
                        &p.path,
                        crate::index::language(std::path::Path::new(&p.path)).unwrap_or("c"),
                        text.trim_start_matches('\u{feff}').into(),
                        0,
                    );
                    d.parse();
                    self.follow_flow(&d, p, &step);
                }
                return;
            }
            Waiting::Flow | Waiting::References => {
                if let Some(id) = r["document"].as_u64()
                    && let Some((l, c)) = coords(&r["selections"][0]["start"])
                    && let Some(mut doc) = Doc::from(r)
                    && self.index.includes(&doc.path)
                {
                    doc.parse();
                    self.editor_callers = Default::default();
                    self.docs.insert(id, doc);
                    if matches!(w, Waiting::Flow) {
                        self.flow_from_cursor(id, l, c);
                    } else {
                        self.start_references((id, l, c));
                    }
                } else {
                    self.no_symbol();
                }
                return;
            }
            Waiting::ReferencesAt(place) => {
                if let Some(text) = r["text"].as_str() {
                    let lang =
                        crate::index::language(std::path::Path::new(&place.path)).unwrap_or("c");
                    let mut doc = Doc::new(&place.path, lang, text.to_owned(), 0);
                    doc.parse();
                    self.start_references_doc(&doc, place.line, place.column);
                } else {
                    self.no_symbol();
                }
                return;
            }
            Waiting::Mark => {
                self.mark(r);
                return;
            }
            Waiting::Bookmark { action, full } => {
                self.bookmark_reply(r, action, full);
                return;
            }
            Waiting::GraphExport(path) => {
                let message = localized!(
                    self.lang,
                    "Saved call graph: {}",
                    "已保存调用图：{}",
                    path.display()
                );
                self.send("winc/notify", json!({"message": message}));
                self.render();
                return;
            }
            Waiting::BookmarkExport(path) => {
                let message = localized!(
                    self.lang,
                    "Saved bookmarks: {}",
                    "已保存书签：{}",
                    path.display()
                );
                self.send("winc/notify", json!({"message": message}));
                self.render();
                return;
            }
            Waiting::BookmarkImportChoose => {
                if let Some(path) = r["paths"]
                    .as_array()
                    .and_then(|paths| paths.first())
                    .and_then(Value::as_str)
                {
                    self.ask(
                        "winc/readFile",
                        json!({"path": path}),
                        Waiting::BookmarkImport,
                    );
                }
                return;
            }
            Waiting::BookmarkImport => {
                let message = match r["text"].as_str() {
                    Some(text) => match self.import_bookmarks(text) {
                        Ok(count) => localized!(
                            self.lang,
                            "Imported {count} bookmark(s)",
                            "已导入 {count} 条书签"
                        ),
                        Err(reason) => reason.to_owned(),
                    },
                    None => self
                        .lang
                        .text(
                            "Cannot read the selected bookmarks file.",
                            "无法读取所选书签文件。",
                        )
                        .into(),
                };
                self.send("winc/notify", json!({"message": message}));
                self.render();
                return;
            }
            Waiting::Editor => {
                if !self.opened {
                    return;
                }
                if r["document"].is_u64()
                    && (self.active.map(|a| a.0) != r["document"].as_u64()
                        || self
                            .selection_revision
                            .is_some_and(|rev| r["revision"] != rev))
                {
                    // Do not poll if a stale reply arrives. A newer selection
                    // already scheduled a refresh, or the user can refresh once.
                    if self.snapshot_needed && self.deadline.is_none() {
                        self.snapshot_needed = false;
                        self.selection_revision = None;
                        self.active = None;
                        self.render();
                    }
                    return;
                }
                self.snapshot_needed = false;
                // Opening another clean file in a locked, indexed graph is
                // navigation. In particular, don't restart an in-flight walk
                // or replace a full tree with its first batch on each jump.
                let navigating = self.locked
                    && self.index.complete
                    && !self.force
                    && r["modified"] == false
                    && r["document"].as_u64() != self.observed_at.map(|a| a.0)
                    && self.graph.center.as_ref().is_some_and(|center| {
                        r["path"]
                            .as_str()
                            .is_some_and(|path| !same_path(path, &center.path))
                    });
                self.replace_snapshot(r);
                self.force = !navigating;
                self.refresh();
                return;
            }
            Waiting::Jump(mut hit, at) => {
                if self.index_refresh_pending {
                    self.schedule(true);
                }
                // Winc grants one open per interaction for five seconds.
                if at.elapsed() >= Duration::from_millis(4800) {
                    self.send(
                        "winc/notify",
                        json!({"message":self.lang.text("Read timed out. Click the symbol again.", "文件读取超时，请重新点击函数")}),
                    );
                    return;
                }
                let line = r["text"].as_str().and_then(|text| {
                    text.trim_start_matches('\u{feff}')
                        .split('\n')
                        .nth(hit.place.line - 1)
                });
                if let Some(line) = line {
                    hit.resolve(line.trim_end_matches('\r'));
                } else {
                    self.send(
                        "winc/notify",
                        json!({"message":self.lang.text("Cannot read the line. Opening at column one. Check file access and encoding.", "无法读取目标行，将定位到行首。请检查文件权限及编码。")}),
                    );
                }
                self.jump(hit.place);
                return;
            }
            Waiting::Sites(stamp) => {
                if self.research.sites && self.research.stamp == stamp {
                    self.research
                        .fill_sites(r["text"].as_str().map(|s| s.trim_start_matches('\u{feff}')));
                    self.render();
                }
                return;
            }
            Waiting::Read => {
                let text = r["text"].as_str().map(|s| s.trim_start_matches('\u{feff}'));
                let mut resolved = None;
                if let Some(preview) = self.preview.as_mut() {
                    if let Some(text) = text {
                        let place = &preview.hit.place;
                        let lang = crate::index::language(std::path::Path::new(&place.path));
                        let indexed = self
                            .index
                            .search(&self.docs)
                            .find(place)
                            .filter(|f| f.place.name == place.name && f.place.line == place.line)
                            .and_then(|f| indexed_end_line(text, f.end, f.source_len));
                        // Parse once for the whole excerpt, including scopes that
                        // start above its first line. Reuse this document on click.
                        let file = lang
                            .filter(|&l| {
                                text.len() <= MAX_TEXT && (l != "rust" || indexed.is_none())
                            })
                            .map(|lang| {
                                let mut doc = Doc::new(&place.path, lang, text.into(), 0);
                                doc.parse();
                                doc
                            });
                        let end = file
                            .as_ref()
                            .and_then(|d| preview.function_end(d))
                            .or(indexed);
                        preview.fill(text, self.lang.text("Workspace file", "工作区文件"), end);
                        preview.source =
                            file.filter(|d| d.lang != "rust")
                                .map(|d| PreviewSource::File {
                                    doc: Box::new(d),
                                    editor: None,
                                });
                        resolved = Some(preview.hit.place.clone());
                    } else {
                        preview.info = self
                            .lang
                            .text(
                                "Preview unavailable. Check access and UTF-8 encoding.",
                                "无法预览，请检查工作区权限及 UTF-8 编码",
                            )
                            .into();
                    }
                }
                if let Some(place) = resolved {
                    let kind = self.preview_kind(&place);
                    if let Some(preview) = self.preview.as_mut() {
                        preview.kind = kind;
                    }
                }
            }
            Waiting::Servers(mut q) => {
                let server = &r["servers"][0];
                if let Some(name) = server["name"].as_str() {
                    q.server = name.to_string();
                    let d = &self.docs[&q.id];
                    let col = units(
                        d.prefix(&q.target),
                        server["encoding"].as_str().unwrap_or("utf-16"),
                    );
                    self.lsp(
                        &q,
                        "textDocument/prepareCallHierarchy",
                        json!({"position":{"line":q.target.line-1,"character":col}}),
                        Waiting::Prepare(q.clone()),
                    );
                    return;
                }
                self.fallback(&q, self.lang.text("No language server", "无语言服务"));
            }
            Waiting::Prepare(q) => {
                let items = r["result"].as_array();
                let found = items.and_then(|xs| {
                    xs.iter()
                        .find(|x| x["name"] == q.target.name)
                        .or_else(|| xs.first())
                });
                if let Some(item) = found.and_then(|item| local_item(item, &self.docs[&q.id])) {
                    for dir in self.directions(&q) {
                        self.lsp(
                            &q,
                            dir.method(),
                            json!({"item":item}),
                            Waiting::Calls(q.clone(), dir),
                        );
                    }
                    return;
                }
                self.fallback(&q, self.lang.text("No symbol returned", "服务未返回符号"));
            }
            Waiting::Calls(q, dir) => {
                if self.checking() {
                    self.semantic_results[dir.slot()] = Some(r.clone());
                    if !self.semantic_results.iter().all(Option::is_some) {
                        return;
                    }
                    let results = std::mem::take(&mut self.semantic_results);
                    self.reset_preserving_graph(Some(q.target.clone()), Refresh::Source);
                    for (side, response) in BOTH.into_iter().zip(results) {
                        self.apply_calls(&q, side, response.as_ref().unwrap());
                    }
                } else {
                    self.apply_calls(&q, dir, r);
                }
            }
            Waiting::Definition { start, full } => {
                self.definition(r, start, full);
                return;
            }
            Waiting::Pick(choices) => {
                if let Some(i) = r["index"].as_u64()
                    && let Some(place) = choices.get(i as usize)
                {
                    self.jump(place.clone());
                }
                return;
            }
        }
        self.loading = !self.checking()
            && self.pending.values().any(|w| match w {
                Waiting::Servers(q) | Waiting::Prepare(q) | Waiting::Calls(q, _) => {
                    q.parent.is_none()
                }
                _ => false,
            });
        if self.index_refresh_pending && !self.loading {
            self.index_updated();
            return;
        }
        self.restore_paths();
        self.render();
    }

    fn apply_calls(&mut self, q: &Query, dir: Direction, r: &Value) {
        if let Some(rows) = r["result"].as_array() {
            let enc = r["encoding"].as_str().unwrap_or("utf-16");
            let search = self.index.search(&self.docs);
            let mut resolved = false;
            let hits: Vec<_> = rows
                .iter()
                .filter_map(|v| {
                    let item = &v[dir.field()];
                    let hit = Hit::lsp(item, enc, &self.docs)?;
                    resolved = true;
                    // LSP SymbolKind.Method is a member even if named "remove" or "log".
                    (item["kind"] == 6 || !search.external_c_call(&q.target, &hit.place))
                        .then_some(hit)
                })
                .filter(|h| self.accept_call(&h.place, false, false))
                .collect();
            if hits.is_empty() {
                self.fallback_one(
                    q,
                    dir,
                    if rows.is_empty() || resolved {
                        Fallback::Empty
                    } else {
                        Fallback::Unavailable(
                            self.lang
                                .text("Cannot resolve location", "无法解析文件位置"),
                        )
                    },
                );
            } else {
                let local = search.graph_calls(&q.target, dir == Direction::In);
                self.graph.populate(q.parent, dir, hits, &q.server);
                let indices = q
                    .parent
                    .map_or(&self.graph.roots[dir.slot()], |i| {
                        &self.graph.nodes[i].children
                    })
                    .clone();
                for i in indices {
                    let node = &mut self.graph.nodes[i];
                    if let Some(f) = search.find(&node.hit.place)
                        && f.place.line == node.hit.place.line
                    {
                        node.indexed = true;
                        // The indexed declarator is already in Winc character
                        // coordinates, even for a file that hasn't been opened.
                        if node.hit.encoded.is_some() {
                            node.hit = Hit::local(f.place.clone());
                        }
                        if let Some(edge) = local
                            .iter()
                            .find(|edge| !edge.unresolved && edge.place.same(&f.place))
                        {
                            node.sites.clone_from(&edge.sites);
                            node.via = edge.via.clone();
                            node.role = edge.role;
                        }
                    }
                }
            }
        } else {
            self.fallback_one(
                q,
                dir,
                Fallback::Unavailable(self.lang.text("Direction unavailable", "服务未提供此方向")),
            );
        }
    }

    // Get only the caret and revision on a warm jump. Asking for the full
    // editor contents on every keypress incurs Winc's per-byte read delay.
    fn ask_definition(&mut self) {
        self.cancel_navigation();
        self.stop_semantic();
        self.candidates = None;
        self.ask(
            "winc/getEditor",
            json!({"text":false}),
            Waiting::Definition {
                start: Instant::now(),
                full: false,
            },
        );
    }
    fn definition(&mut self, r: &Value, start: Instant, full: bool) {
        if start.elapsed() >= Duration::from_millis(4800) {
            self.send(
                "winc/notify",
                json!({"message":self.lang.text("Cursor request timed out. Press Ctrl+Alt+D again.", "读取光标超时，请重新按 Ctrl+Alt+D")}),
            );
            return;
        }
        let Some((doc, revision)) = r["document"].as_u64().zip(r["revision"].as_u64()) else {
            self.send(
                "winc/notify",
                json!({"message":self.lang.text("Open a local C or C++ file to jump.", "请在本地 C 或 C++ 文件中使用跳转")}),
            );
            return;
        };
        if !self.docs.get(&doc).is_some_and(|d| d.revision == revision) {
            if !full && !r["text"].is_string() {
                self.ask(
                    "winc/getEditor",
                    json!({"text":true}),
                    Waiting::Definition { start, full: true },
                );
                return;
            }
            self.replace_snapshot(r);
            if self.opened && !self.live && !self.subscribed {
                self.selection(r);
            }
        }
        if let Some(d) = self.docs.get_mut(&doc) {
            d.parse();
        }
        let Some(at) = self
            .editor_word(r)
            .filter(|_| self.docs[&doc].lang != "rust")
        else {
            self.send(
                "winc/notify",
                json!({"message":self.lang.text("Place the cursor on a C/C++ function, macro, variable, type or member, or select its full name.", "请把光标放在 C/C++ 函数、宏、变量、类型或成员上，或选中完整名称")}),
            );
            return;
        };
        let search = self.index.search(&self.docs);
        let (to_declaration, mut targets) = search.navigation(&at);
        self.candidates = None;
        match targets.len() {
            0 => {
                let status = self.index.status();
                let message = if self.index.busy() || self.index.waiting {
                    localized!(
                        self.lang,
                        "{status}. Try {} again shortly.",
                        "{status}，请稍后重试 {}",
                        at.name
                    )
                } else if !self.index.complete && self.index.root.is_some() {
                    localized!(
                        self.lang,
                        "{status} · Press Ctrl+Alt+G to build the index.",
                        "{status} · 请按 Ctrl+Alt+G 手动建立索引"
                    )
                } else if to_declaration && self.index.missing_declarations() {
                    self.lang
                        .text(
                            "Rebuild the index once in Ctrl+Alt+G to include declarations.",
                            "旧索引没有函数声明，请按 Ctrl+Alt+G 手动重建一次索引。",
                        )
                        .into()
                } else if to_declaration {
                    localized!(
                        self.lang,
                        "No declaration for {}. Check indexed folders or rebuild manually.",
                        "未找到 {} 的声明，请检查索引范围或手动重建索引。",
                        at.name
                    )
                } else {
                    localized!(
                        self.lang,
                        "No definition for {} in the indexed files · {status}",
                        "已索引文件中未找到 {} 的定义 · {status}",
                        at.name
                    )
                };
                self.send("winc/notify", json!({"message":message}));
            }
            1 if targets[0].same(&at) => {
                self.send(
                    "winc/notify",
                    json!({"message":localized!(self.lang, "Already at the definition of {}", "当前已在 {} 的定义处", at.name)}),
                );
            }
            1 => self.jump(targets.pop().unwrap()),
            _ => {
                let same: Vec<_> = targets
                    .iter()
                    .filter(|p| same_path(&p.path, &at.path))
                    .cloned()
                    .collect();
                if same.len() == 1 {
                    self.jump(same.into_iter().next().unwrap());
                    return;
                }
                self.show_candidates(to_declaration, targets, None);
            }
        }
    }
    fn show_candidates(
        &mut self,
        to_declaration: bool,
        mut targets: Vec<Place>,
        preview_stamp: Option<u64>,
    ) {
        let title = if to_declaration {
            self.lang.text("Choose a declaration", "选择函数声明")
        } else {
            self.lang.text("Choose a definition", "选择定义")
        };
        targets.truncate(1000);
        if self.opened {
            self.folders = None;
            self.candidates = Some(Candidates {
                title: title.to_owned(),
                targets,
                preview_stamp,
            });
            self.render();
            return;
        }
        let items: Vec<_> = targets.iter().map(|p| {
            let detail = self.index.root.as_ref()
                .and_then(|r| std::path::Path::new(&p.path).strip_prefix(r).ok())
                .and_then(|p| p.to_str()).unwrap_or(&p.path);
            json!({"label":format!("{}  ·  {}:{}:{}",p.name,p.file(),p.line,p.column),"detail":detail})
        }).collect();
        self.ask("winc/showPick",json!({"title":title,"items":items,"placeholder":self.lang.text("Filter by folder or file name", "输入目录或文件名筛选")}), Waiting::Pick(targets));
    }
    fn preview_is_current(&self, stamp: u64) -> bool {
        self.preview
            .as_ref()
            .and_then(|v| v.selection.as_ref())
            .is_some_and(|s| s.stamp == stamp)
            && self
                .preview
                .as_ref()
                .and_then(|v| v.document(&self.docs))
                .is_some()
    }
    fn editor_word(&self, r: &Value) -> Option<Place> {
        let s = &r["selections"][0];
        let d = self.docs.get(&r["document"].as_u64()?)?;
        if d.revision != r["revision"].as_u64()? {
            return None;
        }
        let (line, column) = coords(&s["start"]).or_else(|| coords(&s["end"]))?;
        let (word, start) = d.word_offset(line, column)?;
        if let Some((l, c)) = coords(&s["end"])
            && (line, column) != (l, c)
            && (line != l || d.text.get(d.offset(line, column)?..d.offset(l, c)?)? != word)
        {
            return None;
        }
        Some(Place {
            path: d.path.clone(),
            name: word.into(),
            line,
            // Normalize caret positions inside and just after an identifier.
            column: column.checked_sub(d.text[start..d.offset(line, column)?].chars().count())?,
        })
    }
    fn ask_mark(&mut self) {
        if !self.subscribed {
            return;
        }
        self.ask("winc/getEditor", json!({"text":true}), Waiting::Mark);
    }
    fn mark(&mut self, r: &Value) {
        if let Some(id) = r["document"].as_u64() {
            if self
                .docs
                .get(&id)
                .is_none_or(|d| Some(d.revision) != r["revision"].as_u64())
            {
                self.upsert(r);
            }
            if let Some(d) = self.docs.get_mut(&id) {
                d.parse();
            }
        }
        let word = self.editor_word(r).map(|p| p.name);
        let message = if let Some(word) = word {
            if let Some(i) = self.marks.iter().position(|v| *v == word) {
                self.marks[i].clear();
                localized!(self.lang, "Removed mark for {word}", "已取消标记 {word}")
            } else if let Some(i) = self.marks.iter().position(String::is_empty) {
                self.marks[i] = word.clone();
                localized!(
                    self.lang,
                    "Marked {word} · Color {}",
                    "已标记 {word} · 色位 {}",
                    i + 1
                )
            } else {
                self.lang
                    .text(
                        "Remove a mark before adding another.",
                        "已有 4 个标记，请先取消一个",
                    )
                    .into()
            }
        } else {
            self.lang
                .text(
                    "Select a complete identifier in a Rust, C or C++ file.",
                    "请在工作区的 Rust、C 或 C++ 源码中选中一个完整标识符",
                )
                .into()
        };
        self.send("winc/notify", json!({"message":message}));
        self.recolor();
    }
    fn recolor(&mut self) {
        for (&id, d) in &mut self.docs {
            d.parse();
            self.outbox
                .push(event("winc/setColors", d.colors(id, &self.marks)));
        }
        self.render();
    }
    fn expand(&mut self, i: usize, open: bool) {
        let node = &mut self.graph.nodes[i];
        if open && !node.expandable(&self.docs) {
            return;
        }
        self.graph.expanding = None;
        self.graph.expansion = Expansion::Manual;
        node.expanded = open;
        if open && !node.loaded && node.origin.is_empty() {
            node.origin = self.lang.text("Looking up…", "查询中…").into();
            let mut hit = node.hit.clone();
            hit.resolve_open(&self.docs);
            self.start_query(hit.place, Some(i), false);
        }
        self.render();
    }
    pub fn preview_branch(&self) -> Option<usize> {
        let PreviewTarget::Branch { dir, path, site } = self.preview.as_ref()?.target.as_ref()?
        else {
            return None;
        };
        if self.focus.is_some_and(|focus| focus != *dir) {
            return None;
        }
        if !self.trace.active
            && self.options.group_by != GroupBy::None
            && !self.group_visible(*dir, path.last()?)
        {
            return None;
        }
        let trace = if self.trace.active {
            self.trace_path()
        } else {
            Vec::new()
        };
        let mut children: &[usize] = &self.graph.roots[dir.slot()];
        let mut found = None;
        for p in path.iter().rev() {
            let &i = children
                .iter()
                .find(|&&i| self.graph.nodes[i].hit.place.same(p))?;
            let node = &self.graph.nodes[i];
            found = Some(i);
            children = if node.expanded || trace.contains(&i) {
                &node.children
            } else {
                &[][..]
            };
        }
        found.filter(|&i| {
            site.as_ref()
                .is_none_or(|at| self.graph.nodes[i].sites.iter().any(|s| s.same(at)))
        })
    }
    pub fn previewing(&self, idx: Option<usize>) -> bool {
        if self.panel == Panel::Graph && !self.graph_preview && !self.reader.visible() {
            return false;
        }
        match (self.preview.as_ref().and_then(|v| v.target.as_ref()), idx) {
            (Some(PreviewTarget::Center), None) => true,
            (Some(PreviewTarget::Branch { path, .. }), Some(i)) => {
                path.first()
                    .is_some_and(|p| p.same(&self.graph.nodes[i].hit.place))
                    && self.preview_branch() == Some(i)
            }
            _ => false,
        }
    }
    pub fn preview_sites(&self) -> Option<(usize, Option<usize>)> {
        let i = self.preview_branch()?;
        let b = &self.graph.nodes[i];
        if b.call_site || !b.alternatives.is_empty() || b.sites.is_empty() {
            return None;
        }
        let PreviewTarget::Branch { site, .. } = self.preview.as_ref()?.target.as_ref()? else {
            return None;
        };
        Some((
            i,
            site.as_ref()
                .and_then(|at| b.sites.iter().position(|p| p.same(at))),
        ))
    }
    fn peek(&mut self, idx: Option<usize>, hit: Hit, site: Option<Place>) {
        let mut target = self.graph.preview_target(idx);
        if let PreviewTarget::Branch { site: current, .. } = &mut target {
            *current = site;
        }
        self.selected = None;
        self.chooser = None;
        self.load_preview(hit);
        self.preview.as_mut().unwrap().target = Some(target);
        self.render();
    }
    fn close_preview(&mut self) {
        self.reader.clear_context();
        self.cancel(Cancel::Preview);
        self.preview = None;
        self.selected = None;
        self.graph_preview = false;
    }
    fn preview(&mut self, hit: Hit) {
        self.load_preview(hit);
        self.render();
    }
    pub(super) fn preview_kind(&self, p: &Place) -> &'static str {
        // The selected index row also knows about unopened files, prototypes
        // and macros that cannot be inferred from a returned source snippet.
        if self.reader.visible()
            && self.reader.chosen_by_user
            && let Some(row) = self
                .reader
                .chosen
                .and_then(|i| self.reader.results.rows.get(i))
            && row.at.same(p)
        {
            return row.kind.preview(&p.name);
        }
        if let Some(d) = by_path(&self.docs, &p.path) {
            if let Some(offset) = d.offset(p.line, p.column) {
                if d.is_field(offset) {
                    return "member";
                }
                if let Some((word, start)) = d.word_offset(p.line, p.column)
                    && d.binding(word, start).is_some()
                {
                    return "local";
                }
            }
            if d.functions.iter().any(|f| f.place.same(p)) {
                return "function";
            }
            if d.declarations.iter().any(|f| f.place.same(p)) {
                return "declaration";
            }
            if d.macros.iter().any(|m| m.same(p)) {
                return "macro";
            }
            if let Some(s) = d.symbols.iter().find(|s| s.place.same(p)) {
                return s.kind.preview(&p.name);
            }
        }
        let search = self.index.search(&self.docs);
        if search
            .extra_named(&p.path, &p.name, true)
            .iter()
            .any(|s| s.place.same(p))
        {
            return "type";
        }
        if let Some(s) = search
            .extra_named(&p.path, &p.name, false)
            .into_iter()
            .find(|s| s.place.same(p))
        {
            return s.kind.preview(&p.name);
        }
        if search.find(p).is_some_and(|f| f.place.same(p)) {
            return "function";
        }
        "symbol"
    }
    fn load_preview(&mut self, hit: Hit) {
        self.preview_id = self.preview_id.wrapping_add(1);
        self.reader.clear_context();
        self.cancel(Cancel::Preview);
        let mut view = Preview::new(hit, self.lang);
        let path = view.hit.place.path.clone();
        if let Some((&id, d)) = self.docs.iter().find(|(_, d)| same_path(&d.path, &path)) {
            view.source = Some(PreviewSource::Buffer {
                id,
                revision: d.revision,
            });
            let end = view.function_end(d);
            view.fill(
                &d.text,
                self.lang.text("Editor buffer", "编辑器缓冲区"),
                end,
            );
        } else {
            self.ask(
                "winc/readFile",
                json!({"path":path,"unsaved":true}),
                Waiting::Read,
            );
        }
        view.kind = self.preview_kind(&view.hit.place);
        self.graph_preview = self.panel == Panel::Graph;
        self.preview = Some(view);
    }
    fn open_hit(&mut self, mut hit: Hit) {
        self.cancel(Cancel::Preview);
        self.preview = None;
        self.reader.clear_context();
        hit.resolve_open(&self.docs);
        if hit.encoded.is_some() {
            self.ask(
                "winc/readFile",
                json!({"path":hit.place.path,"unsaved":true}),
                Waiting::Jump(hit, Instant::now()),
            );
        } else {
            self.jump(hit.place);
        }
    }
    fn jump(&mut self, p: Place) {
        if self.compat_040 {
            #[cfg(windows)]
            match crate::winc040::Jump::send(&self.index, &p) {
                Ok(jump) => {
                    self.handoff = Some(jump);
                    self.render();
                }
                Err(reason) => self.jump_failed(p, reason),
            }
            #[cfg(not(windows))]
            self.jump_failed(
                p,
                self.lang.text(
                    "Winc 0.4.0 requires a local Windows workspace for navigation.",
                    "Winc 0.4.0 仅支持在 Windows 本地工程跳转",
                ),
            );
            return;
        }
        self.arrived_at_bookmark(&p);
        self.send(
            "winc/openFile",
            json!({"path":p.path,"line":p.line,"column":p.column,"view":"text"}),
        );
        self.render();
    }
    fn jump_failed(&mut self, p: Place, reason: &str) {
        let message = format!("{reason} · {}:{}:{}", p.file(), p.line, p.column);
        self.send("winc/notify", json!({"message":message}));
        if self.opened
            && self.index.includes(&p.path)
            && (by_path(&self.docs, &p.path).is_some()
                || (self.index.root.is_some() && !self.index.waiting && !self.index.denied))
        {
            self.preview(Hit::local(p));
        } else {
            self.render();
        }
    }
    fn revisit(&mut self, i: usize) {
        if let Some((_, p)) = self.trail.items.get(i) {
            let p = p.clone();
            self.trail.current = Some(i);
            self.trail.visit(&p);
            self.open_hit(Hit::local(p));
        }
    }
    fn cancel_navigation(&mut self) {
        #[cfg(windows)]
        {
            self.handoff = None;
        }
        self.pending
            .retain(|_, w| !matches!(w, Waiting::Definition { .. } | Waiting::Pick(_)));
        // A late file read must never consume a newer click's one-shot grant.
        if let Some((&id, _)) = self
            .pending
            .iter()
            .find(|(_, w)| matches!(w, Waiting::Jump(..)))
        {
            self.pending.remove(&id);
            self.send("$/cancelRequest", json!({"id":id}));
            if self.index_refresh_pending {
                self.schedule(true);
            }
        }
    }
    fn click(&mut self, p: &Value) {
        let raw_id = p["id"].as_str().unwrap_or_default();
        if raw_id != "bookmark-clear-confirm" {
            self.project.confirm_clear = false;
        }
        if let Some(key) = raw_id.strip_prefix("src-") {
            self.open_preview_symbol(key);
            return;
        }
        if raw_id.starts_with("pos-") || raw_id.starts_with("sel-") {
            self.preview_action(raw_id);
            return;
        }
        if raw_id == "candidate-close" {
            self.candidates = None;
            self.render();
            return;
        }
        if raw_id == "candidate-tree" {
            let Some(c) = self.candidates.as_ref() else {
                return;
            };
            let Some(item) = p["item"].as_str() else {
                return;
            };
            let item = if let Some(stamp) = c.preview_stamp {
                let Some(item) = item.strip_prefix(&format!("{stamp}-")) else {
                    return;
                };
                if !self.preview_is_current(stamp) {
                    self.candidates = None;
                    self.render();
                    return;
                }
                item
            } else {
                item
            };
            if let Some(place) = item
                .parse::<usize>()
                .ok()
                .and_then(|i| c.targets.get(i))
                .cloned()
            {
                let from_preview = c.preview_stamp.is_some();
                self.candidates = None;
                self.cancel_navigation();
                if from_preview {
                    let kind = self.preview_kind(&place);
                    if let Some(s) = self.preview.as_mut().and_then(|v| v.selection.as_mut()) {
                        s.target = Some(place.clone());
                        if kind != "symbol" {
                            s.kind = kind;
                        }
                    }
                    self.jump_from_preview(place);
                } else {
                    self.open_hit(Hit::local(place));
                }
            }
            return;
        }
        self.cancel_navigation();
        let id = p["id"].as_str().unwrap_or_default();
        if let Some(folders) = &mut self.folders {
            if let Some(key) = id.strip_prefix("pickfolder-") {
                if folders.change(key, None) {
                    self.render();
                }
                return;
            }
            match id {
                "scope-cancel" => self.folders = None,
                "scope-clear" => {
                    folders.chosen.fill(false);
                    folders.all = false;
                }
                "scope-prev" => folders.page = folders.page.saturating_sub(1),
                "scope-next" if (folders.page + 1) * Folders::PAGE_SIZE < folders.options.len() => {
                    folders.page += 1
                }
                "scope-apply" | "scope-build" if self.index.authorized && !self.index.busy() => {
                    let Some(scope) = folders.selection() else {
                        return;
                    };
                    self.index.scope = scope;
                    self.folders = None;
                    if id == "scope-build" {
                        self.index.start();
                    }
                }
                _ => return,
            }
            self.render();
            return;
        }
        if id != "semantic" && self.checking() {
            self.stop_semantic();
        }
        if self.workspace_click(id)
            || self.scene_click(id)
            || self.context_click(id)
            || self.bookmark_click(id, p)
        {
            return;
        }
        if matches!(
            id,
            "profile-a"
                | "profile-b"
                | "profile-c"
                | "profile-link"
                | "auto-index"
                | "back"
                | "forward"
                | "reset"
                | "trail"
        ) || id.starts_with("graph-") && !id.starts_with("graph-group-")
        {
            self.changed_project();
        }
        if self.group_click(id)
            || self.research_click(id, p)
            || self.navigation_click(id)
            || self.reader_click(id, p)
        {
            return;
        }
        if self.macro_click(id) {
            return;
        }
        if let Some(stamp) = id.strip_prefix("preview-site-") {
            if stamp.parse::<u64>().ok() == Some(self.preview_id)
                && let Some((i, current)) = self.preview_sites()
            {
                let node = &self.graph.nodes[i];
                let next = node.sites.get(current.map_or(0, |n| n + 1)).cloned();
                let hit = next.clone().map_or_else(|| node.hit.clone(), Hit::local);
                self.peek(Some(i), hit, next);
            }
            return;
        }
        if let Some((action, rest)) = id.split_once('-')
            && let Some((epoch, key)) = rest.split_once('-')
        {
            if epoch.parse::<u64>().ok() != Some(self.epoch) {
                return;
            }
            if let Some(slot) = match action {
                "left" => Some(0),
                "right" => Some(1),
                _ => None,
            } {
                if let Ok(n) = key.parse::<usize>()
                    && n < if !self.trace.active && self.options.group_by != GroupBy::None {
                        self.grouped(BOTH[slot]).rows.len()
                    } else {
                        self.graph.nodes.len()
                    }
                {
                    self.offsets[slot] = n;
                    self.render();
                }
                return;
            }
            if action == "choices" {
                if let Some((i, site)) = self.chooser
                    && let Ok(n) = key.parse::<usize>()
                    && n < if site {
                        self.graph.nodes[i].sites.len()
                    } else {
                        self.graph.nodes[i].alternatives.len()
                    }
                {
                    self.choice_offset = n;
                    self.render();
                }
                return;
            }
            if action == "choose" {
                if let Some((i, site)) = self.chooser
                    && let Ok(n) = key.parse::<usize>()
                {
                    let node = &self.graph.nodes[i];
                    let choices = if site {
                        &node.sites
                    } else {
                        &node.alternatives
                    };
                    if let Some(place) = choices.get(n) {
                        self.chooser = None;
                        self.open_hit(Hit::local(place.clone()));
                    }
                }
                return;
            }
            let (idx, hit) = if key == "root" {
                let Some(place) = self.graph.center.clone() else {
                    return;
                };
                (None, Hit::local(place))
            } else if let Ok(i) = key.parse::<usize>()
                && let Some(node) = self.graph.nodes.get(i)
            {
                (Some(i), node.hit.clone())
            } else {
                return;
            };
            if let Some(i) = idx
                && matches!(action, "site" | "defs" | "go" | "loc" | "peek" | "fold")
            {
                crate::diagram::anchor(self, i);
            }
            match action {
                "site" | "defs" => {
                    if let Some(i) = idx {
                        let choices = if action == "site" {
                            &self.graph.nodes[i].sites
                        } else {
                            &self.graph.nodes[i].alternatives
                        };
                        self.selected = Some(i);
                        if let [place] = choices.as_slice() {
                            self.open_hit(Hit::local(place.clone()));
                        } else if !choices.is_empty() {
                            self.choice_offset = 0;
                            self.chooser = Some((i, action == "site"));
                            self.render();
                        }
                    }
                }
                "go" | "loc" => {
                    self.selected = idx;
                    if let Some(i) = idx.filter(|&i| !self.graph.nodes[i].alternatives.is_empty()) {
                        self.choice_offset = 0;
                        self.chooser = Some((i, false));
                        self.render();
                    } else {
                        self.chooser = None;
                        self.open_hit(hit);
                    }
                }
                "peek" => {
                    if self.previewing(idx) {
                        self.close_preview();
                        self.render();
                    } else {
                        self.peek(idx, hit, None);
                    }
                }
                "fold" => {
                    if let Some(i) = idx {
                        self.expand(i, !self.graph.nodes[i].expanded);
                    }
                }
                _ => (),
            }
            return;
        }
        match id {
            "follow" => {
                self.follow_call = !self.follow_call;
                self.refresh();
                self.render();
            }
            "both" | "incoming" | "outgoing" => {
                self.focus = match id {
                    "incoming" => Some(Direction::In),
                    "outgoing" => Some(Direction::Out),
                    _ => None,
                };
                self.render();
            }
            "dismiss" => {
                self.chooser = None;
                self.render();
            }
            "maximize-graph" | "maximize-details" => {
                let target = if id == "maximize-graph" {
                    Panel::Graph
                } else {
                    Panel::Details
                };
                self.graph_preview = self.trace.active && self.preview.is_some();
                if target == Panel::Details
                    && self.panel != target
                    && self.preview.is_none()
                    && self.inspector.is_none()
                    && !self.show_branches
                    && !self.show_help
                    && !self.trail.items.is_empty()
                {
                    self.show_trail = true;
                }
                self.panel = if self.panel == target {
                    Panel::Split
                } else {
                    target
                };
                self.render();
            }
            "scope" if self.index.authorized && !self.index.busy() => {
                self.folder_generation = self.folder_generation.wrapping_add(1);
                self.folders = self.index.folders(self.folder_generation);
                if self.folders.is_none() {
                    self.send("winc/notify", json!({"message":self.lang.text("Cannot list workspace folders. Check access and try again.", "无法列出工作区目录，请检查权限后重试。")}));
                }
                self.render();
            }
            "sync-index" if self.index.authorized && !self.index.busy() => {
                self.index.incremental();
                self.render();
            }
            "auto-index" if self.index.authorized && self.index.complete => {
                self.index.on_save ^= true;
                self.render();
            }
            "reindex" | "index-rebuild" if self.index.authorized && !self.index.busy() => {
                self.index.start();
                self.render();
            }
            "retry" if !self.index.authorized && !self.index.waiting => {
                self.authorize();
                self.render();
            }
            "stop" => {
                self.index.stop();
                self.render();
            }
            "open" => {
                if let Some(v) = &self.preview {
                    let hit = v.hit.clone();
                    let browsing = self.reader.visible();
                    if browsing {
                        self.reader.mode = None;
                        self.reader.invalidate();
                    }
                    self.reader.clear_context();
                    self.open_hit(hit);
                    if browsing && !self.live && !self.subscribed {
                        self.watch();
                    }
                }
            }
            "close" => {
                self.close_preview();
                self.render();
            }
            "trail" => {
                if let Some(i) = p["item"].as_str().and_then(|s| s.parse().ok()) {
                    self.revisit(i);
                }
            }
            "layout" | "help" | "marks" | "history" => {
                let flag = match id {
                    "layout" => &mut self.show_list,
                    "help" => &mut self.show_help,
                    "marks" => &mut self.show_marks,
                    _ => &mut self.show_trail,
                };
                *flag = !*flag;
                self.render();
            }
            "reset" => {
                self.trail = Trail::default();
                self.positions = Default::default();
                if let Some(p) = &self.graph.center {
                    self.trail.visit(p);
                }
                self.render();
            }
            "lock" => {
                self.toggle_lock();
            }
            "live" => {
                self.authorize();
                self.live = !self.live;
                if !self.live && self.reader.auto {
                    self.reader.auto = false;
                    self.clear_auto();
                }
                if self.live {
                    self.watch();
                } else {
                    self.once = false;
                    self.send("winc/watchSelection", json!({"enabled":false}));
                    self.snapshot_needed = false;
                    self.deadline = None;
                    self.pending.retain(|_, w| !matches!(w, Waiting::Editor));
                }
                self.render();
            }
            "refresh" => {
                self.authorize();
                self.watch();
                self.force = true;
                if self.subscribed {
                    self.refresh();
                }
            }
            "semantic" if self.subscribed && self.local_mode() && !self.checking() => {
                if let Some(center) = self.graph.center.clone() {
                    if by_path(&self.docs, &center.path).is_some() {
                        self.start_query(center, None, true);
                        self.render();
                    } else {
                        self.send(
                            "winc/notify",
                            json!({"message":self.lang.text("Open the central function before checking the language server.", "请先打开中心函数所在文件，再查询语言服务")}),
                        );
                    }
                }
            }
            "mark" => self.ask_mark(),
            "clear" => {
                self.marks = Marks::default();
                self.recolor();
            }
            _ => {
                if let Some(i) = id
                    .strip_prefix("remove")
                    .and_then(|s| s.parse::<usize>().ok())
                    && let Some(slot) = self.marks.get_mut(i)
                {
                    slot.clear();
                    self.recolor();
                }
            }
        }
    }
    fn toggle_lock(&mut self) {
        self.locked = !self.locked;
        if !self.locked {
            // Snapshot hosts stop tracking the old center on unlock.
            if !self.subscribed {
                self.docs
                    .retain(|&id, _| self.active.is_some_and(|a| a.0 == id));
            }
            self.schedule(true);
        }
        self.render();
    }
}

impl App {
    fn clear_tint(&mut self) {
        if let Some((id, rev)) = self.painted.take() {
            let revision = self.followed.get(&id).copied().unwrap_or(rev);
            self.send(
                "winc/setColors",
                json!({"document":id,"revision":revision,"kinds":["comment"],"data":[]}),
            );
        }
    }
    fn inspect_macros(&mut self, choice: Option<usize>, force: bool) -> bool {
        if !force && self.active == self.inspected_at {
            return false;
        }
        let old = self.inspector.take();
        self.inspected_at = self.active;
        self.macro_page = 0;
        self.inspector_epoch = self.inspector_epoch.wrapping_add(1);
        if self
            .painted
            .is_some_and(|(id, _)| !self.tint || self.active.is_none_or(|a| a.0 != id))
        {
            self.clear_tint();
        }
        if let Some((id, line, col)) = self.active
            && let Some(d) = self.docs.get(&id)
            && d.lang != "rust"
        {
            self.inspector = Inspector::inspect(&self.index, &self.docs, d, line, col, choice);
            if self.show_branches || self.tint {
                // A cursor move changes the selected guard only. Reuse analysis and
                // the current overlay until the document or build flags change.
                let version = Some((id, d.revision));
                let changed = self.branch_version != version;
                if changed {
                    self.branches = None;
                    self.branch_version = version;
                }
                let branches = self
                    .branches
                    .get_or_insert_with(|| Branches::analyze(&d.text, &self.defines));
                self.branch_line = branches.nearest(line);
                if self.tint
                    && self.editor_colors
                    && (changed || self.painted != version)
                    && self.followed.get(&id) == Some(&d.revision)
                {
                    self.painted = version;
                    self.outbox
                        .push(event("winc/setColors", branches.colors(d, id)));
                }
                return self.show_branches || old.is_some() || self.inspector.is_some();
            }
        }
        self.branches = None;
        self.branch_version = None;
        // A cursor move may change the macro without changing the function.
        self.show_branches || old.is_some() || self.inspector.is_some()
    }
    fn macro_click(&mut self, id: &str) -> bool {
        match id {
            "profile-a" | "profile-b" | "profile-c" => {
                self.switch_profile(match id {
                    "profile-b" => 1,
                    "profile-c" => 2,
                    _ => 0,
                });
                return true;
            }
            "profile-link" => {
                self.profiles.linked ^= true;
                self.update_conditions();
                if let Some(center) = self.graph.center.clone() {
                    self.reset_preserving_graph(Some(center.clone()), Refresh::Filter);
                    self.start_query(center, None, false);
                }
                self.render();
                return true;
            }
            "defines" => {
                let profile = ["A", "B", "C"][self.profiles.selected];
                let title = localized!(
                    self.lang,
                    "Build flags · {profile} · -DNAME=1 or -UNAME",
                    "宏配置 {profile} · -DNAME=1 或 -UNAME"
                );
                self.ask(
                    "winc/showInput",
                    json!({"title":title,
                    "value":self.defines,"placeholder":"DEBUG=1; BOARD=3; -USIMULATOR"}),
                    Waiting::Defines,
                );
                return true;
            }
            "branches" => {
                self.show_branches = !self.show_branches;
                self.inspect_macros(None, true);
            }
            "tint" if self.editor_colors => {
                self.tint = !self.tint;
                self.inspect_macros(None, true);
            }
            "branch-prev" | "branch-next" | "lines-prev" | "lines-next" => {
                if let Some(b) = &self.branches {
                    let at = self.branch_line;
                    self.branch_line = match id {
                        "branch-prev" => b
                            .guards
                            .iter()
                            .rev()
                            .copied()
                            .find(|&n| n < at)
                            .or_else(|| b.guards.last().copied())
                            .unwrap_or(at),
                        "branch-next" => b
                            .guards
                            .iter()
                            .copied()
                            .find(|&n| n > at)
                            .or_else(|| b.guards.first().copied())
                            .unwrap_or(at),
                        "lines-prev" => at.saturating_sub(12).max(1),
                        _ => (at + 12).min(b.lines.len()),
                    };
                }
            }
            "macro-prev" => self.macro_page = self.macro_page.saturating_sub(1),
            "macro-next" => {
                if self
                    .inspector
                    .as_ref()
                    .is_some_and(|v| (self.macro_page + 1) * 5 < v.sites.len())
                {
                    self.macro_page += 1;
                }
            }
            _ => {
                let Some((kind, rest)) = id.split_once('-') else {
                    return false;
                };
                if !matches!(kind, "macrodef" | "macroview" | "branchline") {
                    return false;
                }
                let Some((epoch, num)) = rest.split_once('-') else {
                    return true;
                };
                if epoch.parse().ok() != Some(self.inspector_epoch) {
                    return true;
                }
                let Ok(n) = num.parse::<usize>() else {
                    return true;
                };
                if kind == "branchline" {
                    if let Some((id, ..)) = self.inspected_at
                        && let Some(doc) = self.docs.get(&id)
                        && self
                            .branches
                            .as_ref()
                            .is_some_and(|b| (1..=b.lines.len()).contains(&n))
                    {
                        self.jump(Place {
                            path: doc.path.clone(),
                            line: n,
                            column: 1,
                            name: "#if".into(),
                        });
                    }
                    return true;
                }
                let Some(place) = self
                    .inspector
                    .as_ref()
                    .and_then(|v| v.sites.get(n))
                    .cloned()
                else {
                    return true;
                };
                if kind == "macrodef" {
                    self.jump(place);
                    return true;
                }
                self.inspect_macros(Some(n), true);
                self.macro_page = n / 5;
            }
        }
        self.render();
        true
    }
}
