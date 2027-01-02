//! Short-lived source positions, independent of the graph's function history.
use super::*;

#[derive(Default)]
pub struct Positions {
    pub items: Vec<Place>,
    pub current: usize,
    pub generation: u64,
}
impl Positions {
    pub fn back(&self) -> Option<&Place> {
        self.items.get(self.current.checked_sub(1)?)
    }
    pub fn forward(&self) -> Option<&Place> {
        self.items.get(self.current + 1)
    }
    fn record(&mut self, p: Place) {
        if self.items.last().is_some_and(|q| same_point(&p, q)) {
            return;
        }
        self.items.push(p);
        if self.items.len() > 96 {
            self.items.remove(0);
        }
        self.current = self.items.len() - 1;
    }
}

fn same_point(a: &Place, b: &Place) -> bool {
    a.line == b.line && a.column == b.column && same_path(&a.path, &b.path)
}
impl App {
    pub(super) fn following_preview_jump(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|v| v.selection.is_some() && v.document(&self.docs).is_some())
            && self
                .positions
                .items
                .get(self.positions.current)
                .is_some_and(|p| {
                    self.active.is_some_and(|(id, l, c)| {
                        l == p.line
                            && c == p.column
                            && self
                                .docs
                                .get(&id)
                                .is_some_and(|d| same_path(&d.path, &p.path))
                    })
                })
    }
    pub(super) fn describe_symbol(
        &self,
        d: &Doc,
        at: Place,
        offset: usize,
        targets: &[Place],
        stamp: u64,
        tree: Option<&tree_sitter::Tree>,
    ) -> SelectedSymbol {
        let name = at.name.as_str();
        let local = d.binding(name, offset);
        let field = d.is_field(offset);
        let search = self.index.search(&self.docs);
        let target = if let [p] = targets {
            Some(p.clone())
        } else {
            None
        };
        let mut ty = None;
        let mut owner = None;
        let member = d.member_key_in(name, offset, tree);
        let kind = if field {
            ty = target
                .as_ref()
                .and_then(|p| p.name.rsplit_once('.'))
                .map(|(t, _)| t.to_owned())
                .or_else(|| member.as_ref()?.rsplit_once('.').map(|(t, _)| t.to_owned()));
            if let Some(t) = &ty {
                let types = search.extra_named(&at.path, t, true);
                let local_type = d
                    .symbols
                    .iter()
                    .find(|s| s.place.name == *t && s.kind == crate::symbols::Kind::Type);
                owner = local_type
                    .map(|s| s.place.clone())
                    .or_else(|| match types.as_slice() {
                        [s] => Some(s.place.clone()),
                        _ => None,
                    });
            }
            "member"
        } else if let Some(s) = local {
            ty = s.ty.clone();
            "local"
        } else if d.macros.iter().any(|m| m.name == name)
            || !search.macro_defs(name, &at.path).is_empty()
        {
            "macro"
        } else if d.functions.iter().any(|f| f.place.name == name)
            || target
                .as_ref()
                .is_some_and(|p| search.find(p).is_some_and(|f| f.place.same(p)))
        {
            "function"
        } else if let Some(s) = d.symbols.iter().find(|s| s.place.name == name) {
            ty = s.ty.clone();
            s.kind.preview(name)
        } else if d.text[offset + name.len()..].trim_start().starts_with('(') {
            "declaration"
        } else if let Some(p) = target.as_ref() {
            self.preview_kind(p)
        } else {
            "symbol"
        };
        // Work only on the enclosing function. Do not repaint unrelated names
        // in a neighbouring function or a nested local with the same spelling.
        let mut range = d
            .enclosing(at.line, at.column)
            .map_or(offset..offset + name.len(), |f| f.start..f.end);
        if let Some(v) = &self.preview {
            let first = v.start.saturating_sub(1);
            range.start = range.start.max(d.lines.get(first).copied().unwrap_or(0));
            if let Some(&end) = d.lines.get(first + v.snippet.lines().count()) {
                range.end = range.end.min(end);
            }
        }
        // Reuse just the matching bindings, including any shadowing locals.
        let bindings: Vec<_> = d
            .locals
            .iter()
            .filter(|l| {
                l.symbol.place.name == name
                    && l.scope.end > range.start
                    && l.scope.start < range.end
            })
            .collect();
        let start = d.names.partition_point(|&(a, _)| a < range.start);
        let mut matches = Vec::new();
        for &(a, b) in &d.names[start..] {
            if a >= range.end {
                break;
            }
            if &d.text[a..b] != name || d.is_field(a) != field {
                continue;
            }
            let same = if field {
                member.is_some() && d.member_key_in(name, a, tree) == member
            } else {
                bindings
                    .iter()
                    .filter(|l| l.scope.contains(&a))
                    .max_by_key(|l| l.scope.start)
                    .map(|l| &l.symbol.place)
                    == local.map(|s| &s.place)
            };
            if a == offset || same {
                matches.push(a)
            }
        }
        SelectedSymbol {
            at,
            offset,
            matches,
            kind,
            ty,
            target,
            owner,
            stamp,
        }
    }

    pub(super) fn jump_from_preview(&mut self, place: Place) {
        let Some(s) = self.preview.as_ref().and_then(|v| v.selection.as_ref()) else {
            return;
        };
        let origin = s.at.clone();
        let positions = &mut self.positions;
        positions.items.truncate(positions.current + 1);
        if positions.items.is_empty()
            && let Some((id, line, column)) = self.active
            && let Some(d) = self.docs.get(&id)
            && !d.dirty
            && d.offset(line, column).is_some()
        {
            positions.record(Place {
                path: d.path.clone(),
                name: String::new(),
                line,
                column,
            });
        }
        positions.record(origin);
        positions.record(place.clone());
        self.next += 1;
        positions.generation = self.next;
        self.jump(place);
    }

    pub(super) fn preview_action(&mut self, id: &str) {
        let Some((prefix, key)) = id.split_once('-') else {
            return;
        };
        let Some((stamp, cmd)) = key.split_once('-') else {
            return;
        };
        let Ok(stamp) = stamp.parse::<u64>() else {
            return;
        };
        if prefix == "pos" {
            if stamp != self.positions.generation {
                return;
            }
            if cmd == "dismiss" {
                self.positions = Default::default();
                self.render();
                return;
            }
            let next = match cmd {
                "back" => self.positions.current.checked_sub(1),
                "forward" => Some(self.positions.current + 1),
                _ => None,
            };
            let Some(i) = next.filter(|&n| n < self.positions.items.len()) else {
                return;
            };
            let p = self.positions.items[i].clone();
            if let Some(d) = by_path(&self.docs, &p.path)
                && (d.dirty
                    || d.offset(p.line, p.column).is_none()
                    || !p.name.is_empty()
                        && !d.word_offset(p.line, p.column).is_some_and(|(w, start)| {
                            Some(w) == p.name.rsplit('.').next()
                                && Some(start) == d.offset(p.line, p.column)
                        }))
            {
                self.send("winc/notify",json!({"message":self.lang.text("Source changed. Check the saved position.","源码已变更，请核对原位置。")}));
                return;
            }
            self.cancel_navigation();
            self.positions.current = i;
            self.next += 1;
            self.positions.generation = self.next;
            self.jump(p);
            return;
        }
        if !self.preview_is_current(stamp) {
            return;
        }
        let v = self.preview.as_ref().unwrap();
        let doc = v.document(&self.docs).unwrap();
        let s = v.selection.as_ref().unwrap();
        let at = (s.at.line, s.at.column);
        let target = s.target.clone();
        match cmd {
            "clear" => {
                self.preview.as_mut().unwrap().selection = None;
                self.candidates = None;
                self.render();
            }
            "refs" | "writes" | "flow" => {
                let flow = cmd == "flow";
                let query = if flow {
                    self.flow_query(doc, at)
                } else {
                    self.index.references(&self.docs, doc, at)
                };
                self.candidates = None;
                self.pending.retain(|_, w| {
                    !matches!(
                        w,
                        Waiting::References
                            | Waiting::ReferencesAt(_)
                            | Waiting::Flow
                            | Waiting::FlowNext(..)
                    )
                });
                if flow {
                    self.begin_flow(query, false)
                } else {
                    self.begin_references(query, cmd == "writes");
                }
            }
            "owner" | "source" => {
                let dest = if cmd == "owner" {
                    s.owner.clone()
                } else {
                    Some(s.at.clone())
                };
                if let Some(dest) = dest {
                    self.cancel_navigation();
                    self.candidates = None;
                    self.jump_from_preview(dest);
                }
            }
            "peek" | "center" => {
                let Some(place) = target else { return };
                if cmd == "peek" {
                    self.peek_definition(place);
                } else if !self.locked
                    && s.kind == "function"
                    && self
                        .index
                        .search(&self.docs)
                        .find(&place)
                        .is_some_and(|f| f.place.same(&place))
                {
                    self.switch_task(Task::Calls);
                    if self.panel == Panel::Details {
                        self.panel = Panel::Split;
                    }
                    self.restore.clear();
                    self.reset_graph(Some(place.clone()));
                    self.trail.visit(&place);
                    self.changed_project();
                    self.start_query(place, None, false);
                    self.render();
                }
            }
            _ => (),
        }
    }

    // Follow a definition inside the panel only. The source link itself keeps
    // its single-click Winc behaviour.
    fn peek_definition(&mut self, place: Place) {
        self.candidates = None;
        let i = self.graph.nodes.iter().position(|n| {
            n.hit.place.same(&place)
                && n.parent.is_none()
                && self.focus.is_none_or(|dir| dir == n.dir)
        });
        if self.graph.center.as_ref().is_some_and(|p| p.same(&place)) || i.is_some() {
            if let Some(idx) = i {
                crate::diagram::anchor(self, idx);
            }
            self.peek(i, Hit::local(place), None);
        } else {
            self.preview(Hit::local(place));
        }
    }
}
