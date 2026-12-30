//! Winc scales SVG graphics and hotspot rectangles together. Keep all
//! coordinates in the same logical pixel space, including after a resize.
use crate::{app::App, model::*, source::Place};
use serde_json::{Value, json};
use std::fmt::Write;

const NODE: i32 = 60;
const STEP: i32 = NODE + 12;
const NAME_H: i32 = 32;
const FOOT_H: i32 = NODE - NAME_H;
const PEEK_W: i32 = 27;
const FOLD_W: i32 = 27;
const INK: &str = "currentColor";
const ACCENT: &str = "#429aca";
// Use shape as well as hue. Text always inherits the host's theme contrast.
const PINNED: &str = "#d99b38";
const INSPECTING: &str = "#20ad99";

#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
}

struct Drawing {
    svg: String,
    spots: Vec<Value>,
    epoch: u64,
}

fn escape(value: &str) -> String {
    value
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn char_units(c: char) -> usize {
    if c.is_ascii() { 1 } else { 2 }
}

pub(crate) fn text_units(s: &str) -> usize {
    s.chars().map(char_units).sum()
}

// Preserve the end of long identifiers (often the operation or channel).
pub(crate) fn fit(value: &str, units: usize) -> String {
    if units < 2 {
        return String::new();
    }
    if text_units(value) <= units {
        return value.to_owned();
    }
    let take = |c: &mut dyn Iterator<Item = char>, mut room: usize| {
        c.take_while(|&ch| {
            if let Some(left) = room.checked_sub(char_units(ch)) {
                room = left;
                true
            } else {
                false
            }
        })
        .collect::<String>()
    };
    let suffix = units.saturating_sub(2) / 2;
    let first = take(&mut value.chars(), units.saturating_sub(suffix + 2));
    let last = take(&mut value.chars().rev(), suffix);
    format!("{first}…{}", last.chars().rev().collect::<String>())
}

// Keep the actual line number legible on narrow or deeply indented nodes.
fn location_label(detail: &str, room: usize) -> String {
    for separator in [":", " · L", " L"] {
        if let Some((label, line)) = detail.rsplit_once(separator)
            && !line.is_empty()
            && line.bytes().all(|b| b.is_ascii_digit())
        {
            let remaining = room.saturating_sub(line.len() + text_units(separator));
            if remaining < 3 {
                return format!("L{line}");
            }
            return format!("{}{separator}{line}", fit(label, remaining));
        }
    }
    fit(detail, room)
}

// For identifiers preserve the module prefix and the distinguishing suffix.
// Consolas advances by 0.55 em. Reserve a little extra for fallback glyphs.
fn name_label(name: &str, width: i32) -> (i32, String) {
    let cells = text_units(name) as i32;
    let size = [15, 14, 13, 12]
        .into_iter()
        .find(|pt| cells * pt * 56 <= width * 100);
    if let Some(pt) = size {
        return (pt, name.to_owned());
    }
    let room = (width * 100 / (13 * 56)).max(4) as usize;
    (13, fit(name, room))
}

impl Drawing {
    fn spot(&mut self, id: String, [x, y, w, h]: [i32; 4], tip: &str) {
        self.spots.push(json!({"id": id, "x":x,"y":y,"w":w,"h":h,
            "tooltip": tip.chars().take(480).collect::<String>()}));
    }
    fn label(&mut self, x: i32, y: i32, size: i32, color: &str, s: &str) {
        let s = escape(s);
        write!(self.svg,r#"<text x="{x}" y="{y}" font-size="{size}" fill="{color}" font-family="Consolas, Microsoft YaHei UI, monospace">{s}</text>"#).unwrap();
    }
    fn line(&mut self, d: &str, color: &str) {
        write!(self.svg,r#"<path d="{d}" fill="none" stroke="{color}" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#).unwrap();
    }
    fn arrow(&mut self, x: i32, y: i32, color: &str, up: bool) {
        let d = if up { "l-4 7h8Z" } else { "l-7 -4v8Z" };
        write!(self.svg, r#"<path d="M{x} {y}{d}" fill="{color}"/>"#).unwrap();
    }
    fn heading(&mut self, x: i32, y: i32, color: &str, title: &str) {
        let title = escape(title);
        write!(self.svg,r#"<text x="{x}" y="{y}" font-family="Segoe UI, Microsoft YaHei UI, sans-serif" font-size="13" font-weight="600" fill="{color}" fill-opacity="0.88">{title}</text>"#).unwrap();
    }

    fn card(&mut self, app: &App, rect: Rect, idx: Option<usize>, place: &Place) {
        let Rect { x, y, w } = rect;
        let b = idx.map(|i| &app.graph.nodes[i]);
        let key = idx.map_or_else(|| "root".into(), |n| n.to_string());
        let suffix = format!("{}-{key}", self.epoch);
        let root = idx.is_none();
        let chosen = idx.is_some() && app.selected == idx;
        let pinned = root && app.locked;
        let (fill, opacity, stroke_alpha) = if pinned {
            (PINNED, 0.15, 0.94)
        } else if root {
            (ACCENT, 0.14, 0.95)
        } else if chosen {
            (INSPECTING, 0.14, 0.95)
        } else {
            (INK, 0.045, 0.17)
        };
        write!(self.svg,r#"<rect x="{x}" y="{y}" width="{w}" height="{NODE}" rx="6" fill="{fill}" fill-opacity="{opacity}" stroke="{fill}" stroke-opacity="{stroke_alpha}"/>"#).unwrap();
        if pinned || chosen {
            let (sx, sy) = (x + 3, y + 9);
            let length = NODE - 18;
            write!(
                self.svg,
                r#"<rect x="{sx}" y="{sy}" width="3" height="{length}" rx="1.5" fill="{fill}"/>"#
            )
            .unwrap();
        }
        let bottom = y + NAME_H;
        let fy = bottom + FOOT_H / 2 - 2;
        let mut right = x + w;
        if let Some(node) = b.filter(|node| node.expandable(&app.docs)) {
            right -= FOLD_W;
            let fx = right + FOLD_W / 2 - 1;
            let color = if node.expanded { ACCENT } else { INK };
            write!(self.svg,r#"<rect x="{}" y="{}" width="16" height="16" rx="4" fill="{color}" fill-opacity="0.06" stroke="{color}" stroke-opacity="0.44"/>"#,fx-8,fy-8).unwrap();
            self.line(&format!("M{} {fy}h8", fx - 4), INK);
            if !node.expanded {
                self.line(&format!("M{fx} {}v8", fy - 4), INK);
            }
            self.spot(
                format!("fold-{suffix}"),
                [right, bottom, FOLD_W, FOOT_H],
                &format!(
                    "{}  ·  {}",
                    if node.expanded {
                        app.lang.text("Collapse", "收起分支")
                    } else {
                        app.lang.text("Expand", "展开下一层")
                    },
                    place.name
                ),
            );
        }
        let note = b.map_or("", |n| n.note(&app.docs, app.lang));
        let sites = b.map_or(&[][..], |n| n.sites.as_slice());
        let detail = if let Some(site) = sites.first() {
            if b.is_some_and(|n| n.is_macro) {
                format!("#define · L{}", site.line)
            } else if sites.len() > 1 {
                localized!(
                    app.lang,
                    "{} calls · L{}",
                    "{} 处调用 · L{}",
                    sites.len(),
                    site.line
                )
            } else if b.is_some_and(|n| !n.alternatives.is_empty()) {
                localized!(
                    app.lang,
                    "{} defs · L{}",
                    "{} 处定义 · L{}",
                    b.unwrap().alternatives.len(),
                    site.line
                )
            } else if b.is_some_and(|n| n.call_site) {
                localized!(app.lang, "Site · L{}", "调用点 · L{}", site.line)
            } else if b.is_some_and(|n| n.looped) {
                localized!(app.lang, "Loop · L{}", "递归 · L{}", site.line)
            } else if b.is_some_and(|n| n.dir == Direction::Out) {
                localized!(app.lang, "Call L{}", "调用 L{}", site.line)
            } else {
                format!("{}:{}", site.file(), site.line)
            }
        } else if note.is_empty() {
            format!("{}:{}", place.file(), place.line)
        } else {
            format!("{note} · L{}", place.line)
        };
        let pad = if pinned || chosen {
            12
        } else if w < 160 {
            8
        } else {
            10
        };
        let (size, name) = name_label(&place.name, w - 2 * pad);
        let weight = if root || chosen { "bold" } else { "normal" };
        write!(self.svg,r#"<text x="{}" y="{}" fill="{INK}" font-size="{size}" font-weight="{weight}" font-family="Consolas, Microsoft YaHei UI, monospace">{}</text>"#,x+pad,y+23,escape(&name)).unwrap();
        right -= PEEK_W;
        let room = ((right - x - pad - 2) * 100 / 675).max(1) as usize;
        let sub = location_label(&detail, room);
        write!(self.svg,r#"<text x="{}" y="{}" fill="{INK}" fill-opacity="0.82" font-size="12" font-family="Consolas, Microsoft YaHei UI, monospace">{}</text>"#,x+pad,fy+4,escape(&sub)).unwrap();
        let ex = right + PEEK_W / 2 - 1;
        let ey = fy;
        if chosen
            || (root
                && app
                    .preview
                    .as_ref()
                    .is_some_and(|v| v.hit.place.same(place)))
        {
            write!(self.svg,r#"<circle cx="{ex}" cy="{ey}" r="10" fill="{INSPECTING}" fill-opacity="0.28" stroke="{INSPECTING}" stroke-width="1.3"/>"#).unwrap();
        }
        write!(self.svg,r#"<g opacity="0.73"><path d="M{} {ey}q7 -10 14 0q-7 10 -14 0Z" fill="none" stroke="{INK}" stroke-width="1.3"/><circle cx="{ex}" cy="{ey}" r="2.2" fill="{INK}"/></g>"#,ex-7).unwrap();
        self.spot(
            format!("peek-{suffix}"),
            [right, bottom, PEEK_W, FOOT_H],
            &localized!(app.lang, "Preview {}", "预览 {}", place.name),
        );
        let origin = b
            .map(|b| {
                b.parent.map_or_else(
                    || app.graph.source[b.dir.slot()].as_str(),
                    |parent| app.graph.nodes[parent].origin.as_str(),
                )
            })
            .unwrap_or_default();
        let position = if b.is_some_and(|n| n.hit.encoded.is_some()) {
            place.line.to_string()
        } else {
            format!("{}:{}", place.line, place.column)
        };
        self.spot(
            format!("go-{suffix}"),
            [x, y, w, NAME_H],
            &format!(
                "{}  ·  {}:{position}  {note} {origin}",
                place.name, place.path
            ),
        );
        let area = [x, bottom, right - x, FOOT_H];
        if let Some(site) = sites.first() {
            let caller = b
                .and_then(|n| n.parent)
                .map(|i| &app.graph.nodes[i].hit.place)
                .or(app.graph.center.as_ref())
                .unwrap();
            let (from, to) = if b.unwrap().dir == Direction::In {
                (place, caller)
            } else {
                (caller, place)
            };
            self.spot(
                format!("site-{suffix}"),
                area,
                &localized!(
                    app.lang,
                    "{} → {} · {} call site(s) · {}:{}:{}",
                    "{} → {} · {} 处调用 · {}:{}:{}",
                    from.name,
                    to.name,
                    sites.len(),
                    site.path,
                    site.line,
                    site.column
                ),
            );
        } else {
            self.spot(
                format!("loc-{suffix}"),
                area,
                &localized!(
                    app.lang,
                    "Go to {}:{}",
                    "跳转到 {}:{}",
                    place.path,
                    place.line
                ),
            );
        }
    }
}

struct Side {
    dir: Direction,
    visible: Vec<usize>,
    start: usize,
    end: usize,
    count: usize,
}

impl Side {
    fn new(app: &App, dir: Direction, limit: usize) -> Self {
        fn collect(graph: &Graph, ids: &[usize], result: &mut Vec<usize>) {
            for &i in ids {
                result.push(i);
                let node = &graph.nodes[i];
                if node.expanded {
                    collect(graph, &node.children, result);
                }
            }
        }
        let roots = &app.graph.roots[dir.slot()];
        let mut visible = Vec::new();
        if app.focus.is_none_or(|d| d == dir) {
            collect(&app.graph, roots, &mut visible);
        }
        let start = (app.offsets[dir.slot()].min(visible.len().saturating_sub(1)) / limit) * limit;
        let end = (start + limit).min(visible.len());
        Self {
            dir,
            visible,
            start,
            end,
            count: roots.len(),
        }
    }
    fn rows(&self) -> i32 {
        (self.end - self.start).max(1) as i32
    }
    fn header(&self, d: &mut Drawing, app: &App, area: Rect, wide: bool) {
        let Rect { x, y, w } = area;
        let incoming = self.dir == Direction::In;
        let color = ACCENT;
        let title = crate::ui::direction(app, self.dir);
        let hx = x + if wide { 0 } else { 17 };
        let paged = self.end < self.visible.len() || self.start > 0;
        let label = if paged && x + w - hx < 144 {
            if incoming {
                app.lang.text("In", "上游")
            } else {
                app.lang.text("Out", "下游")
            }
            .to_owned()
        } else if paged && x + w - hx < 165 {
            title.to_owned()
        } else {
            crate::ui::heading(app, self.dir, self.count)
        };
        d.heading(hx, y + 17, INK, &label);
        if paged {
            let action = if incoming { "left" } else { "right" };
            let limit = if wide { 8 } else { 4 };
            let pages = self.visible.len().div_ceil(limit);
            let title = format!("{}/{pages}", self.start / limit + 1);
            let right = x + w;
            let label_width = if pages >= 100 {
                48
            } else if pages >= 10 {
                34
            } else {
                22
            };
            let label_x = right - 26 - label_width;
            d.label(label_x, y + 17, 11, INK, &title);
            for (prev, x, offset, tooltip) in [
                (
                    true,
                    label_x - 26,
                    self.start.checked_sub(limit),
                    app.lang.text("Previous group", "上一组"),
                ),
                (
                    false,
                    right - 24,
                    (self.end < self.visible.len()).then_some(self.end),
                    app.lang.text("Next group", "下一组"),
                ),
            ] {
                if let Some(offset) = offset {
                    write!(d.svg, r#"<rect x="{}" y="{}" width="22" height="22" rx="5" fill="{color}" fill-opacity="0.14" stroke="{color}"/>"#, x+1, y+2).unwrap();
                    let (cx, dx) = if prev { (x + 14, -4) } else { (x + 10, 4) };
                    d.line(&format!("M{cx} {}l{dx} 4 {} 4", y + 9, -dx), INK);
                    d.spot(
                        format!("{action}-{}-{offset}", d.epoch),
                        [x, y, 24, 26],
                        tooltip,
                    );
                }
            }
        }
        let y = y + 30;
        if self.count == 0 {
            let msg = crate::ui::empty(app, self.dir);
            let size = if w < 156 { 11 } else { 12 };
            let xmax = ((x + w - hx - 4) * 100 / (size * 56)).max(4) as usize;
            d.label(hx + 2, y + 32, size, INK, &fit(msg, xmax));
        }
    }
    fn paint(&self, d: &mut Drawing, app: &App, area: Rect, center: Rect, wide: bool) {
        if app.focus.is_some_and(|dir| dir != self.dir) {
            return;
        }
        self.header(
            d,
            app,
            if wide { Rect { y: 4, ..area } } else { area },
            wide,
        );
        let Rect { x, y, w } = area;
        let incoming = self.dir == Direction::In;
        let color = ACCENT;
        let y = y + 30;
        let mut drawn = Vec::new();
        let cy = center.y + NODE / 2;
        for (row, &i) in self.visible[self.start..self.end].iter().enumerate() {
            let node = &app.graph.nodes[i];
            let gutter = if wide { 0 } else { 17 };
            let shift = ((w - gutter - 128) / (MAX_DEPTH as i32 - 1)).clamp(2, 16);
            let indent = gutter + (node.depth - 1) as i32 * shift;
            let card = Rect {
                x: x + indent,
                y: y + STEP * row as i32,
                w: w - indent,
            };
            let ty = card.y + NODE / 2;
            if let Some(parent) = node.parent {
                // A nested branch shares its parent's column. The elbow
                // points up to a caller's target or right to a new callee.
                let parent_rect: Option<Rect> = drawn
                    .iter()
                    .find_map(|&(id, r)| (id == parent).then_some(r));
                let px = card.x - shift / 2;
                let py = parent_rect.map_or(y - 2, |r| r.y + NODE);
                d.line(&format!("M{px} {py}V{ty}H{}", card.x), color);
                if incoming {
                    d.arrow(px, py, color, true);
                } else {
                    d.arrow(card.x, ty, color, false);
                }
            } else if wide {
                let (sx, sy, ex, ey) = if incoming {
                    (x + w, ty, center.x, cy)
                } else {
                    (center.x + center.w, cy, x, ty)
                };
                let mid = (sx + ex) / 2;
                d.line(
                    &format!("M{sx} {sy}C{mid} {sy} {mid} {ey} {} {ey}", ex - 5),
                    color,
                );
                d.arrow(ex, ey, color, false);
            } else {
                let (sx, sy, ex, ey) = if incoming {
                    (card.x, ty, center.x, cy)
                } else {
                    (center.x, cy, card.x, ty)
                };
                d.line(&format!("M{sx} {sy}H{}V{ey}H{ex}", x + 4), color);
                d.arrow(ex, ey, color, false);
            }
            drawn.push((i, card));
            d.card(app, card, Some(i), &node.hit.place);
        }
    }
}

// Use one column per call depth whenever it fits. Parents sit midway
// between their first and last child, with a separate row per leaf.
struct Layered {
    nodes: Vec<(usize, usize, i32)>,
    depth: usize,
    rows: i32,
}
impl Layered {
    fn layout(app: &App, side: &Side) -> Self {
        let shown = &side.visible[side.start..side.end];
        let mut nodes = Vec::new();
        let mut rows = 0;
        let mut depth = usize::from(app.focus.is_none_or(|f| f == side.dir));
        fn place(
            g: &Graph,
            shown: &[usize],
            i: usize,
            level: usize,
            out: &mut Vec<(usize, usize, i32)>,
            rows: &mut i32,
        ) -> i32 {
            let n = &g.nodes[i];
            let children: Vec<_> = n
                .children
                .iter()
                .filter(|j| n.expanded && shown.contains(j))
                .map(|&j| place(g, shown, j, level + 1, out, rows))
                .collect();
            let y = if let (Some(a), Some(b)) = (children.first(), children.last()) {
                (a + b) / 2
            } else {
                let y = *rows * STEP;
                *rows += 1;
                y
            };
            out.push((i, level, y));
            y
        }
        for &i in shown {
            if app.graph.nodes[i]
                .parent
                .is_none_or(|p| !shown.contains(&p))
            {
                place(&app.graph, shown, i, 1, &mut nodes, &mut rows);
            }
        }
        for (_, level, _) in &nodes {
            depth = depth.max(*level);
        }
        Self {
            nodes,
            depth,
            rows: rows.max(1),
        }
    }
    fn paint(&self, d: &mut Drawing, app: &App, side: &Side, center: Rect, columns: &[Rect]) {
        if self.depth == 0 {
            return;
        }
        let incoming = side.dir == Direction::In;
        let color = ACCENT;
        let top = center.y - (self.rows - 1) * STEP / 2;
        let col = |level: usize| columns[level - 1];
        // Keep depth labels on one baseline. A count for direct callers
        // belongs above the adjacent column, not the outermost leaves.
        let mut header = col(1);
        header.y = 4;
        side.header(d, app, header, true);
        for level in 2..=self.depth {
            let count = self.nodes.iter().filter(|(_, l, _)| *l == level).count();
            let title = localized!(
                app.lang,
                "{level} hops  ·  {count}",
                "第 {level} 层  ·  {count}"
            );
            d.heading(col(level).x, 21, INK, &title);
        }
        for &(i, level, offset) in &self.nodes {
            let node = &app.graph.nodes[i];
            let card = Rect {
                y: top + offset,
                ..col(level)
            };
            let parent = node
                .parent
                .and_then(|p| self.nodes.iter().find(|(j, _, _)| *j == p))
                .map(|&(_, l, dy)| Rect {
                    y: top + dy,
                    ..col(l)
                });
            if node.parent.is_none() || parent.is_some() {
                let parent = parent.unwrap_or(center);
                let (a, b) = if incoming {
                    (card, parent)
                } else {
                    (parent, card)
                };
                let (sx, sy, ex, ey) = (a.x + a.w, a.y + NODE / 2, b.x, b.y + NODE / 2);
                let mid = (sx + ex) / 2;
                if sy == ey {
                    d.line(&format!("M{sx} {sy}H{}", ex - 4), color);
                } else {
                    let r = (ey - sy).signum() * 4;
                    d.line(
                        &format!(
                            "M{sx} {sy}H{}Q{mid} {sy} {mid} {}V{}Q{mid} {ey} {} {ey}H{}",
                            mid - 4,
                            sy + r,
                            ey - r,
                            mid + 4,
                            ex - 5
                        ),
                        color,
                    );
                }
                d.arrow(ex, ey, color, false);
            } else {
                d.label(card.x, card.y - 3, 11, INK, "…");
            }
            d.card(app, card, Some(i), &node.hit.place);
        }
    }
}

// Allocate space to long symbols before adding whitespace to short nodes.
// The final column absorbs any rounding, so the outer edges remain aligned.
fn columns(
    app: &App,
    trees: &[Layered; 2],
    place: &Place,
    w: i32,
    pad: i32,
) -> (Rect, [Vec<Rect>; 2]) {
    let root = trees[0].depth;
    let n = root + 1 + trees[1].depth;
    let gap = (w / (n as i32 * 6)).clamp(24, 48);
    let available = w - gap * (n as i32 - 1);
    let mut widths = vec![124; n];
    let desired = |name: &str| (text_units(name) as i32 * 7 + 22).clamp(124, 235);
    widths[root] = desired(&place.name).max(152);
    for (side, tree) in trees.iter().enumerate() {
        for &(i, level, _) in &tree.nodes {
            let j = if side == 0 {
                root - level
            } else {
                root + level
            };
            widths[j] = widths[j].max(desired(&app.graph.nodes[i].hit.place.name));
        }
    }
    let total: i32 = widths.iter().sum();
    let base = 124 * n as i32;
    let mut x = pad;
    let mut cols = Vec::new();
    for (j, width) in widths.into_iter().enumerate() {
        let width = if j == n - 1 {
            pad + w - x
        } else if total > available {
            124 + (width - 124) * (available - base) / (total - base).max(1)
        } else {
            width + (available - total) / n as i32
        };
        cols.push(Rect { x, y: 4, w: width });
        x += width + gap;
    }
    let left = cols[..root].iter().copied().rev().collect();
    let right = cols[root + 1..].to_vec();
    (cols[root], [left, right])
}

pub fn render(app: &App, place: &Place) -> Value {
    let width = if app.width == 0 {
        640
    } else {
        app.width as i32
    };
    let wide = width >= 568 || (app.focus.is_some() && width >= 392);
    let [left, right] = BOTH.map(|dir| Side::new(app, dir, if wide { 8 } else { 4 }));
    let pad = 4;
    let w = width - 2 * pad;
    let trees = [Layered::layout(app, &left), Layered::layout(app, &right)];
    let sides = (trees[0].depth + trees[1].depth) as i32;
    let layered = wide && w >= (sides + 1) * 136 + sides * 24;
    let mut cols = [vec![], vec![]];
    let (a, center, b, h) = if layered {
        let (mut center, layout) = columns(app, &trees, place, w, pad);
        cols = layout;
        let n = trees[0].rows.max(trees[1].rows);
        center.y = 34 + (n - 1) * STEP / 2;
        (center, center, center, n * STEP + 34)
    } else if wide {
        let gap = (w / 18).clamp(30, 56);
        let cw = w * 28 / 100;
        let side = if app.focus.is_some() {
            w - cw - gap
        } else {
            (w - cw - 2 * gap) / 2
        };
        let n = left.rows().max(right.rows());
        let area = |x, rows| Rect {
            x,
            y: 4 + (n - rows) * STEP / 2,
            w: side,
        };
        (
            area(pad, left.rows()),
            Rect {
                x: if app.focus == Some(Direction::Out) {
                    pad
                } else {
                    pad + side + gap
                },
                y: 34 + (n - 1) * STEP / 2,
                w: cw,
            },
            area(width - pad - side, right.rows()),
            n * STEP + 34,
        )
    } else {
        let cy = if app.focus == Some(Direction::Out) {
            34
        } else {
            34 + left.rows() * STEP + 30
        };
        let by = cy + NODE + 12;
        (
            Rect { x: pad, y: 4, w },
            Rect {
                x: pad + 17,
                y: cy,
                w: w - 17,
            },
            Rect { x: pad, y: by, w },
            if app.focus == Some(Direction::In) {
                by
            } else {
                by + 30 + right.rows() * STEP
            },
        )
    };
    let mut d = Drawing {
        svg: format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{h}" viewBox="0 0 {width} {h}">"#
        ),
        spots: vec![],
        epoch: app.epoch,
    };
    if layered {
        trees[0].paint(&mut d, app, &left, center, &cols[0]);
        trees[1].paint(&mut d, app, &right, center, &cols[1]);
    } else {
        left.paint(&mut d, app, a, center, wide);
        right.paint(&mut d, app, b, center, wide);
    }
    let baseline = if wide { 21 } else { center.y - 13 };
    if app.locked {
        let (px, py) = (center.x + 2, baseline - 11);
        write!(d.svg, r#"<path d="M{px} {py}h8m-7 0v5l-3 3h12l-3 -3v-5m-3 8v4" fill="none" stroke="{PINNED}" stroke-width="1.7" stroke-linejoin="round" stroke-linecap="round"/>"#).unwrap();
    }
    d.heading(
        center.x + if app.locked { 18 } else { 0 },
        baseline,
        INK,
        if app.locked {
            app.lang.text("Locked", "已锁定")
        } else {
            app.lang.text("Current", "当前函数")
        },
    );
    d.card(app, center, None, place);
    d.svg.push_str("</svg>");
    json!({"type":"svg","id":"relationships","width":width,"height":h,"source":d.svg,
        "hotspots":d.spots,"alt":localized!(app.lang, "Calls for {} · List view available", "{} 的调用关系 · 可切换到列表",place.name)})
}

#[cfg(test)]
mod tests {
    use super::location_label;

    #[test]
    fn narrow_labels_keep_the_exact_line_number() {
        for detail in [
            "very_long_source_name.c:12345",
            "Call L12345",
            "2 calls · L12345",
            "调用 L12345",
            "递归 · L12345",
        ] {
            for room in [6, 8, 10, 14, 18, 60] {
                let label = location_label(detail, room);
                assert!(label.ends_with("12345"), "{label}");
                assert!(
                    label
                        .chars()
                        .map(|c| if c.is_ascii() { 1 } else { 2 })
                        .sum::<usize>()
                        <= room
                );
            }
        }
    }
}
