use super::*;
use crate::index::browse::{Filter, Job, Matching, PAGE, Results, Row, outline};
use crate::symbols::{Extra, Kind};

pub const FILTERS: [Option<Kind>; 8] = [
    None,
    Some(Kind::Function),
    Some(Kind::Declaration),
    Some(Kind::Macro),
    Some(Kind::Type),
    Some(Kind::Variable),
    Some(Kind::Constant),
    Some(Kind::File),
];

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum View {
    Project,
    Outline,
}

pub struct PreviewChoices {
    pub stamp: u64,
    pub name: String,
    pub targets: Vec<(Place, Option<String>)>,
    pub selected: Option<usize>,
}
#[derive(Default)]
pub struct Reader {
    pub mode: Option<View>,
    pub filters: [Filter; 2],
    pub results: Results,
    pub chosen: Option<usize>,
    pub page: usize,
    pub stamp: u64,
    pub due: Option<Instant>,
    job: Option<Job>,
    pub auto: bool,
    pub chosen_by_user: bool,
    pub ty: Option<(String, Option<Place>)>,
    pub ambiguous: Option<PreviewChoices>,
    pub(super) automatic: bool,
    enabled_follow: bool,
    pending_open: bool,
    pub file: Option<(u64, u64)>,
}
impl Reader {
    pub fn reset(&mut self) {
        let stamp = self.stamp.wrapping_add(1);
        *self = Self {
            stamp,
            ..Self::default()
        };
    }
    pub fn visible(&self) -> bool {
        self.mode.is_some()
    }
    pub fn query_id(&self) -> &'static str {
        if self.mode == Some(View::Outline) {
            "symbol-outline-query"
        } else {
            "symbol-query"
        }
    }
    pub fn tracking(&self) -> bool {
        self.mode == Some(View::Outline)
    }
    pub fn filter(&self) -> &Filter {
        &self.filters[usize::from(self.mode == Some(View::Outline))]
    }
    pub fn invalidate(&mut self) {
        self.job = None;
        self.due = None;
        self.pending_open = false;
        self.page = 0;
        self.stamp = self.stamp.wrapping_add(1);
        self.results = Results::default();
        self.chosen = None;
        self.chosen_by_user = false;
        self.file = None;
    }
    pub fn clear_context(&mut self) {
        self.ambiguous = None;
        self.ty = None;
        self.automatic = false;
    }
    pub fn item(&self, i: usize) -> String {
        format!("s{}-{i}", self.stamp)
    }
    fn decode(&self, value: &Value) -> Option<usize> {
        let (stamp, id) = value.as_str()?.strip_prefix('s')?.split_once('-')?;
        let i = id.parse::<usize>().ok()?;
        (stamp.parse::<u64>().ok() == Some(self.stamp) && i < self.results.rows.len()).then_some(i)
    }
}
impl App {
    pub(super) fn clear_auto(&mut self) {
        if self.reader.automatic {
            self.cancel(Cancel::Preview);
            self.preview = None;
            self.reader.clear_context();
        }
    }
    fn reload_symbols(&mut self, typing: bool) {
        self.reader.invalidate();
        self.cancel(Cancel::Preview);
        self.preview = None;
        self.reader.clear_context();
        self.reader.file = self
            .active
            .and_then(|(id, ..)| Some((id, self.docs.get(&id)?.revision)));
        match self.reader.mode {
            Some(View::Outline) => {
                let doc = self.active.and_then(|(id, ..)| self.docs.get(&id));
                self.reader.results = outline(doc, self.reader.filter());
                self.highlight_current();
                if typing && !self.reader.filter().text.trim().is_empty() {
                    self.select_symbol(0);
                }
            }
            Some(View::Project) => {
                if self.reader.filter().text.trim().is_empty() {
                    self.show_file_symbols();
                } else {
                    self.reader.due =
                        Some(Instant::now() + Duration::from_millis(if typing { 90 } else { 0 }))
                }
            }
            None => {}
        }
    }
    fn show_file_symbols(&mut self) {
        let doc = self.active.and_then(|(id, ..)| self.docs.get(&id));
        let filter = Filter {
            text: String::new(),
            kind: self.reader.filter().kind,
            ..Default::default()
        };
        self.reader.results = outline(doc, &filter);
        self.highlight_current();
    }
    fn highlight_current(&mut self) {
        let Some((id, l, c)) = self.active else {
            return;
        };
        let Some(d) = self.docs.get(&id) else { return };
        let location = d.enclosing(l, c).map(|f| &f.place);
        self.reader.chosen = self
            .reader
            .results
            .rows
            .iter()
            .position(|r| location.map_or(r.at.line == l, |p| r.at.same(p)));
        self.reader.page = self.reader.chosen.unwrap_or(0) / PAGE;
    }
    pub(super) fn reader_tick(&mut self) {
        self.reader.due = None;
        if self.reader.mode != Some(View::Project) {
            return;
        }
        if self.reader.filter().text.trim().is_empty() {
            self.reader.job = None;
            self.show_file_symbols();
            self.render();
            return;
        }
        if self.reader.job.is_none() {
            self.reader.job = self.index.browse(&self.docs, self.reader.filter().clone());
        }
        let result = self.reader.job.as_ref().map(|job| job.rx.try_recv());
        match result {
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => {
                self.reader.due = Some(Instant::now() + Duration::from_millis(18));
                return;
            }
            Some(Ok(data)) => self.reader.results = data,
            _ => self.reader.results.error = true,
        }
        self.reader.job = None;
        if std::mem::take(&mut self.reader.pending_open) && !self.reader.results.rows.is_empty() {
            self.open_symbol(0);
            return;
        }
        if !self.reader.filter().text.trim().is_empty() {
            self.select_symbol(0);
        }
        self.render();
    }
    fn show_symbol(&mut self, place: Place, ty: Option<String>) {
        self.load_preview(Hit::local(place.clone()));
        let target = if self.graph.center.as_ref().is_some_and(|p| p.same(&place)) {
            Some(PreviewTarget::Center)
        } else {
            // A hidden occurrence must not steal the eye from a visible one.
            let matches = |i: usize| self.graph.nodes[i].hit.place.same(&place);
            let visible = BOTH
                .into_iter()
                .filter(|dir| self.focus.is_none_or(|d| d == *dir))
                .flat_map(|dir| crate::diagram::visible_nodes(&self.graph, dir))
                .filter(|&i| matches(i));
            let best =
                visible.min_by_key(|&i| (self.selected != Some(i), self.graph.nodes[i].depth));
            if let Some(i) = best {
                crate::diagram::anchor(self, i);
            }
            best.map(|i| self.graph.preview_target(Some(i)))
        };
        self.preview.as_mut().unwrap().target = target;
        self.reader.automatic = true;
        self.reader.ty = ty.map(|name| {
            let mut targets = self
                .index
                .search(&self.docs)
                .extra_named(&place.path, &name, true);
            let target = (targets.len() == 1).then(|| targets.remove(0).place);
            (name, target)
        });
    }
    fn select_symbol(&mut self, i: usize) {
        let Some(Row { at, kind, ty, .. }) = self.reader.results.rows.get(i).cloned() else {
            return;
        };
        self.reader.chosen = Some(i);
        self.reader.chosen_by_user = true;
        self.reader.page = i / PAGE;
        if self.locked {
            self.selected = self.graph.nodes.iter().position(|n| n.hit.place.same(&at));
            if let Some(idx) = self.selected {
                crate::diagram::anchor(self, idx);
            }
        } else if kind == Kind::Function && self.graph.center.as_ref() != Some(&at) {
            self.restore.clear();
            self.reset_graph(Some(at.clone()));
            self.start_query(at.clone(), None, false);
        }
        self.show_symbol(at, ty);
    }
    fn open_symbol(&mut self, i: usize) {
        if let Some(r) = self.reader.results.rows.get(i) {
            let hit = Hit::local(r.at.clone());
            self.cancel_navigation();
            self.reader.mode = None;
            self.reader.invalidate();
            self.reader.clear_context();
            self.open_hit(hit);
            if !self.live && !self.subscribed {
                self.watch();
            }
        }
    }
    fn stop_outline(&mut self) {
        if self.reader.tracking() && !self.live && !self.subscribed {
            self.send("winc/watchSelection", json!({"enabled":false}));
        }
    }
    pub(super) fn dismiss_reader(&mut self) {
        self.stop_outline();
        self.reader.mode = None;
        self.reader.invalidate();
        if self.reader.auto {
            self.context_preview();
        }
    }
    fn leave_reader(&mut self) {
        self.dismiss_reader();
        self.render();
    }
    pub(super) fn open_preview_symbol(&mut self, key: &str) {
        let Some((stamp, offset)) = key.split_once('-') else {
            return;
        };
        if stamp.parse::<u64>().ok() != Some(self.preview_id) {
            return;
        }
        let (Some(view), Ok(offset)) = (&self.preview, offset.parse::<usize>()) else {
            return;
        };
        let Some(doc) = view.document(&self.docs) else {
            self.send(
                "winc/notify",
                json!({"message":self.lang.text(
                "Source changed. Open the preview again.", "源码已变更，请重新打开预览。")}),
            );
            return;
        };
        let Some(at) = view.symbol(doc, offset) else {
            return;
        };
        // Resolve the target and every visible occurrence with the same syntax
        // tree. A field click must not parse the buffer once per occurrence.
        let tree = doc
            .is_field(offset)
            .then(|| crate::index::references::parse_tree(doc))
            .flatten();
        let (declaration, mut targets) =
            self.index
                .search(&self.docs)
                .preview_navigation(&at, doc, tree.as_ref());
        if let Some(map) = &self.profiles.map {
            targets.retain(|p| map.state(p) != crate::preproc::State::Off);
        }
        let stamp = self.next.wrapping_add(1);
        let selection =
            self.describe_symbol(doc, at.clone(), offset, &targets, stamp, tree.as_ref());
        self.next = stamp;
        self.preview.as_mut().unwrap().selection = Some(selection);
        self.cancel_navigation();
        self.candidates = None;
        match targets.len() {
            0 => {
                self.send(
                    "winc/notify",
                    json!({"message":localized!(self.lang,
                    "No definition or declaration found for {}. Opening the occurrence in Winc.",
                    "未找到 {} 的定义或声明，将打开源码中的使用位置。", at.name)}),
                );
                self.jump_from_preview(at);
            }
            1 => self.jump_from_preview(targets.pop().unwrap()),
            _ => {
                // Keep the preview visible while the user chooses a location.
                self.show_candidates(declaration, targets, Some(stamp));
            }
        }
    }

    pub(super) fn reader_click(&mut self, id: &str, p: &Value) -> bool {
        match id {
            "symbols" | "outline" => {
                let mode = if id == "outline" {
                    View::Outline
                } else {
                    View::Project
                };
                if self.reader.mode == Some(mode) {
                    self.leave_reader();
                    return true;
                }
                self.parse_dirty();
                self.stop_outline();
                self.reader.mode = Some(mode);
                self.reload_symbols(false);
                if self.reader.auto && mode == View::Outline {
                    self.context_preview();
                }
                if !self.live && !self.subscribed {
                    self.watch();
                }
            }
            "auto-preview" => {
                self.reader.auto = !self.reader.auto;
                if self.reader.auto {
                    self.reader.enabled_follow = !self.live && !self.subscribed;
                    if self.reader.enabled_follow {
                        self.live = true;
                        self.watch();
                    }
                    if self.reader.mode != Some(View::Project) {
                        self.context_preview();
                    }
                } else {
                    if self.reader.mode != Some(View::Project) {
                        self.clear_auto();
                    }
                    if std::mem::take(&mut self.reader.enabled_follow) && self.live {
                        self.live = false;
                        if !self.reader.tracking() {
                            self.send("winc/watchSelection", json!({"enabled":false}));
                        }
                    }
                }
            }
            "preview-choices" => {
                let Some((stamp, index)) = p["item"].as_str().and_then(|id| id.split_once('-'))
                else {
                    return true;
                };
                let Some(choices) = self.reader.ambiguous.as_ref() else {
                    return true;
                };
                let Ok(i) = index.parse::<usize>() else {
                    return true;
                };
                if stamp.parse::<u64>().ok() != Some(choices.stamp)
                    || i >= choices.targets.len().min(PAGE)
                {
                    return true;
                }
                let (place, ty) = choices.targets[i].clone();
                let mut choices = self.reader.ambiguous.take().unwrap();
                choices.selected = Some(i);
                self.show_symbol(place, ty);
                self.reader.ambiguous = Some(choices);
            }
            "preview-type" => {
                if let Some((_, Some(p))) = self.reader.ty.clone() {
                    self.show_symbol(p, None);
                }
            }
            "symbol-exact" | "symbol-prefix" | "symbol-contains" if self.reader.visible() => {
                let mode = match id {
                    "symbol-prefix" => Matching::Prefix,
                    "symbol-contains" => Matching::Contains,
                    _ => Matching::Exact,
                };
                self.change_matching(mode);
                return true;
            }
            "only-variables" | "only-functions" | "only-macros" if self.reader.visible() => {
                let kind = match id {
                    "only-variables" => Kind::Variable,
                    "only-functions" => Kind::Function,
                    _ => Kind::Macro,
                };
                let filter =
                    &mut self.reader.filters[usize::from(self.reader.mode == Some(View::Outline))];
                filter.kind = (filter.kind != Some(kind)).then_some(kind);
                self.reload_symbols(true);
            }
            "symbol-close" if self.reader.visible() => {
                self.leave_reader();
                return true;
            }
            "symbol-tree" if self.reader.visible() => {
                if let Some(i) = self.reader.decode(&p["item"]) {
                    if self.reader.chosen == Some(i)
                        && self
                            .preview
                            .as_ref()
                            .is_some_and(|v| v.hit.place.same(&self.reader.results.rows[i].at))
                    {
                        return true;
                    }
                    self.select_symbol(i);
                } else {
                    return true;
                }
            }
            "symbol-prev" | "symbol-next" if self.reader.visible() => {
                let page = if id == "symbol-prev" {
                    self.reader.page.saturating_sub(1)
                } else {
                    self.reader.page + 1
                };
                self.select_symbol(page * PAGE);
            }
            "symbol-refresh" if self.reader.visible() => {
                self.force = true;
                self.watch();
            }
            _ => return false,
        }
        self.render();
        true
    }
    fn change_matching(&mut self, matching: Matching) {
        let f = &mut self.reader.filters[usize::from(self.reader.mode == Some(View::Outline))];
        if !f.expression().1.starts_with('?') && f.matching != matching {
            f.matching = matching;
            self.reload_symbols(true);
            self.render();
        }
    }
    pub(super) fn reader_event(&mut self, method: &str, p: &Value) {
        let Some(mode) = self.reader.mode else { return };
        let query = self.reader.query_id();
        let filter = &mut self.reader.filters[usize::from(mode == View::Outline)];
        let val = &p["value"];
        match (p["id"].as_str().unwrap_or(""), method) {
            (id, "winc/input" | "winc/submit") if id == query => {
                let Some(text) = val.as_str() else { return };
                if text != filter.text {
                    filter.text = text.to_owned();
                    self.reload_symbols(true);
                }
                if method == "winc/submit" {
                    if self.reader.due.is_some() {
                        self.reader.pending_open = true;
                    } else if !self.reader.results.rows.is_empty() {
                        self.open_symbol(self.reader.chosen.unwrap_or(0));
                        return;
                    }
                }
            }
            (id, "winc/key") if id == query => {
                let i = match p["key"].as_str() {
                    Some("escape") => {
                        self.leave_reader();
                        return;
                    }
                    Some("down") => self.reader.chosen.map_or(0, |i| i + 1),
                    Some("up") => self.reader.chosen.unwrap_or(0).saturating_sub(1),
                    _ => return,
                };
                self.select_symbol(i);
            }
            ("symbol-match", "winc/change") => {
                if let Some(&mode) = val.as_u64().and_then(|i| Matching::ALL.get(i as usize)) {
                    self.change_matching(mode);
                }
                return;
            }
            ("symbol-filter", "winc/change") => {
                let Some(k) = val.as_u64().and_then(|n| FILTERS.get(n as usize)) else {
                    return;
                };
                filter.select_kind(*k);
                self.reload_symbols(true);
            }
            ("symbol-sort", "winc/change") if mode == View::Outline => {
                let Some(n) = val.as_u64().filter(|n| *n < 4) else {
                    return;
                };
                filter.sort = n as usize;
                self.reload_symbols(false);
            }
            ("symbol-tree", "winc/change") if p["property"] == "selected" => {
                let Some(i) = self.reader.decode(val) else {
                    return;
                };
                if self.reader.chosen == Some(i)
                    && self
                        .preview
                        .as_ref()
                        .is_some_and(|v| v.hit.place.same(&self.reader.results.rows[i].at))
                {
                    return;
                }
                self.select_symbol(i);
            }
            _ => return,
        }
        self.render();
    }

    pub(super) fn refresh_reader(&mut self, force: bool) {
        if self.reader.visible() {
            let file = self
                .active
                .and_then(|(id, ..)| Some((id, self.docs.get(&id)?.revision)));
            if force || self.reader.file != file {
                self.reload_symbols(false);
            } else if self.reader.mode == Some(View::Outline) {
                self.highlight_current();
            }
        }
        if self.reader.auto
            && self.reader.mode != Some(View::Project)
            && !self.following_preview_jump()
        {
            self.context_preview();
        }
    }
    fn context_preview(&mut self) {
        self.clear_auto();
        self.preview = None;
        self.cancel(Cancel::Preview);
        // The normal split/details view already shows the macro inspector.
        // In the outline or graph-only view, keep its definition accessible.
        if self.inspector.is_some() && !self.reader.visible() && self.panel != Panel::Graph {
            return;
        }
        let Some((id, line, column)) = self.active else {
            return;
        };
        let Some(doc) = self.docs.get(&id) else {
            return;
        };
        let Some((name, start)) = doc.word_offset(line, column) else {
            return;
        };
        let search = self.index.search(&self.docs);
        let Some(end) = doc.offset(line, column) else {
            return;
        };
        let at = Place {
            name: name.to_owned(),
            path: doc.path.clone(),
            line,
            column: column.saturating_sub(doc.text[start..end].chars().count()),
        };
        if let Some(local) = doc
            .locals
            .iter()
            .filter(|s| s.symbol.place.name == name && s.scope.contains(&start))
            .max_by_key(|s| s.scope.start)
            && !doc.is_field(start)
        {
            self.show_symbol(local.symbol.place.clone(), local.symbol.ty.clone());
            return;
        }
        let mut candidates = Vec::new();
        if doc.is_field(start) {
            candidates.extend(
                search
                    .member_candidates(&at, doc, name, start)
                    .into_iter()
                    .map(|x| (x.place, x.ty)),
            );
        }
        if !doc.is_field(start) {
            for types in [false, true] {
                candidates.extend(
                    search
                        .extra_named(&doc.path, name, types)
                        .into_iter()
                        .map(|Extra { place, ty, .. }| (place, ty)),
                );
            }
        }
        if !doc.is_field(start) || doc.functions.iter().any(|f| f.place.same(&at)) {
            let mut functions = search.definitions(&at);
            if functions.is_empty() && candidates.is_empty() {
                functions = search.navigation(&at).1;
            }
            candidates.extend(functions.into_iter().map(|p| (p, None)));
        }
        if let Some(map) = &self.profiles.map {
            candidates.retain(|(p, _)| map.state(p) != crate::preproc::State::Off);
        }
        if let Some((place, ty)) = candidates.iter().find(|(p, _)| p.same(&at)).cloned() {
            self.show_symbol(place, ty);
        } else if candidates.len() == 1 {
            let (place, ty) = candidates.remove(0);
            self.show_symbol(place, ty);
        } else if candidates.len() > 1 {
            self.reader.automatic = true;
            self.graph_preview = self.panel == Panel::Graph;
            candidates.sort_by(|(a, _), (b, _)| {
                (&a.path, a.line, a.column).cmp(&(&b.path, b.line, b.column))
            });
            self.preview_id = self.preview_id.wrapping_add(1);
            self.reader.ambiguous = Some(PreviewChoices {
                stamp: self.preview_id,
                name: name.into(),
                targets: candidates,
                selected: None,
            });
        }
    }
}
