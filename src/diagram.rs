//! Winc scales SVG graphics and hotspot rectangles together. Keep all
//! coordinates in the same logical pixel space, including after a resize.
use crate::{
    app::{App, Panel},
    model::*,
    source::{FunctionRole, Place},
};
use serde_json::{Value, json};
use std::fmt::Write;
mod grouped;

const NODE: i32 = 60;
const STEP: i32 = NODE + 12;
const NAME_H: i32 = 32;
const MIN_STEP: i32 = NODE + 6;
const MIN_COLUMN: i32 = 128;
const MIN_GAP: i32 = 22;
const PEEK_W: i32 = 27;
const FOLD_W: i32 = 27;
const INK: &str = "currentColor";
const ACCENT: &str = "#328ec1";
// Use shape as well as hue. Winc supplies the theme text color.
const PINNED: &str = "#d99b38";
const INSPECTING: &str = "#20ad99";
const EYE: &str = "#007766";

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
    full: bool,
    step: i32,
    top: i32,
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

// Prefer a word boundary near the middle. Keep both lines in the same
// navigation target, including a trailing underscore in the first line.
fn wrap_name(name: &str, width: i32) -> Option<(i32, &str, &str)> {
    let cells = text_units(name);
    if cells * 13 * 56 <= width as usize * 100 {
        return None;
    }
    let mut fallback = None;
    for size in [14, 13, 12] {
        let room = (width * 100 / (size * 56)) as usize;
        if cells > 2 * room {
            continue;
        }
        let mut used = 0;
        let mut prev = ' ';
        let mut best = None;
        for (i, c) in name.char_indices() {
            if used > room {
                break;
            }
            if i > 0 && cells - used <= room {
                let boundary = prev == '_'
                    || prev == ':'
                    || (prev.is_ascii_lowercase() && c.is_ascii_uppercase());
                let cost = (2 * used).abs_diff(cells);
                if boundary && best.is_none_or(|(min, _)| cost < min) {
                    best = Some((cost, i));
                }
                if fallback.is_none_or(|(min, _, _)| cost < min) {
                    fallback = Some((cost, size, i));
                }
            }
            used += char_units(c);
            prev = c;
        }
        if let Some((_, at)) = best {
            return Some((size, &name[..at], &name[at..]));
        }
    }
    fallback.map(|(_, size, at)| (size, &name[..at], &name[at..]))
}

// Winc lays out the media box in logical pixels, but Copy Image renders the
// intrinsic SVG size. Use an integer multiple so the viewBox and hotspots
// stay aligned. Avoid magnifying already large canvases in the host.
fn copy_scale(width: i32, height: i32) -> i32 {
    if width.max(height) <= 2048 && width * height <= 1_000_000 {
        2
    } else {
        1
    }
}

fn svg_start(width: i32, height: i32) -> String {
    let scale = copy_scale(width, height);
    // The SVG is shared by the panel and clipboard. Winc exposes the theme
    // foreground as currentColor, but no panel background. Overlay it on
    // itself to strengthen lights and darks, invert with white, then add a
    // subtle cool tint. The opaque base also covers gaps between cards.
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="0 0 {width} {height}">
<rect width="100%" height="100%" fill="currentColor"/>
<rect width="100%" height="100%" fill="currentColor" style="mix-blend-mode:overlay"/>
<rect width="100%" height="100%" fill="#fff" style="mix-blend-mode:difference"/>
<rect width="100%" height="100%" fill="#5882ff" fill-opacity="0.12"/>"##,
        width * scale,
        height * scale,
    )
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
    fn connector(&mut self, sx: i32, sy: i32, ex: i32, ey: i32) {
        let color = ACCENT;
        let mid = (sx + ex) / 2;
        if sy == ey {
            self.line(&format!("M{sx} {sy}H{}", ex - 4), color);
        } else {
            let r = (ey - sy).signum() * 4;
            self.line(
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
        self.arrow(ex, ey, color, false);
    }

    fn heading(&mut self, x: i32, y: i32, color: &str, title: &str) {
        let title = escape(title);
        write!(self.svg,r#"<text x="{x}" y="{y}" font-family="Segoe UI, Microsoft YaHei UI, sans-serif" font-size="13" font-weight="600" fill="{color}" fill-opacity="0.96">{title}</text>"#).unwrap();
    }

    // Keep both actions on the image even when the graph is folded. Stock
    // Winc treats them as ordinary hotspots. Hosts supporting contextMenu
    // can also expose these same clicks next to Copy Image.
    fn graph_actions(&mut self, app: &App, center: Rect, baseline: i32) {
        let labeled = app.lang.text("Collapse all", "全部折叠");
        let labeled_width = 32 + 7 * text_units(labeled) as i32;
        let button = if center.w >= 76 + 2 * labeled_width {
            labeled_width
        } else {
            27
        };
        for (i, id, title) in [
            (2, "close-graph", labeled),
            (1, "reopen-graph", app.lang.text("Expand all", "全部展开")),
        ] {
            let x = center.x + center.w - i * button;
            let y = baseline - 5;
            let sign = if i == 2 { 1 } else { -1 };
            let tint = if app.graph.expansion == Expansion::All && i == 1 {
                ACCENT
            } else {
                INK
            };
            write!(self.svg,r#"<rect x="{}" y="{}" width="{}" height="22" rx="5" fill="{tint}" fill-opacity="0.08"/>"#, x+2, y-11, button-4).unwrap();
            for dir in [-1, 1] {
                self.line(
                    &format!(
                        "M{} {}l5 {}l5 {}",
                        x + 8,
                        y + dir * (4 + sign),
                        -dir * 3 * sign,
                        dir * 3 * sign
                    ),
                    tint,
                );
            }
            if button > 27 {
                self.label(x + 24, y + 4, 11, INK, title);
            }
            self.spots
                .push(json!({"id":id,"x":x,"y":y-12,"w":button,"h":24,
                "tooltip":title,"contextMenu":true}));
        }
    }

    fn card(&mut self, app: &App, rect: Rect, idx: Option<usize>, place: &Place) {
        let Rect { x, y, w } = rect;
        let b = idx.map(|i| &app.graph.nodes[i]);
        let key = idx.map_or_else(|| "root".into(), |n| n.to_string());
        let suffix = format!("{}-{key}", self.epoch);
        let root = idx.is_none();
        let peeking = app.previewing(idx);
        let chosen = peeking || (app.preview.is_none() && idx.is_some() && app.selected == idx);
        let pinned = root && app.locked;
        let (fill, opacity, stroke_alpha) = if pinned {
            (PINNED, 0.15, 0.94)
        } else if peeking {
            (INSPECTING, 0.18, 1.0)
        } else if root {
            (ACCENT, 0.14, 0.95)
        } else if chosen {
            (INSPECTING, 0.14, 0.95)
        } else {
            (INK, 0.055, 0.26)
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
        let title_h = if self.full { 36 } else { NAME_H };
        let foot_h = NODE - title_h;
        let bottom = y + title_h;
        let fy = bottom + foot_h / 2 - if self.full { 1 } else { 2 };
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
                [right, bottom, FOLD_W, foot_h],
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
        let detail = if root {
            app.lang.text("Go to definition", "转到定义").to_owned()
        } else if let Some(site) = sites.first() {
            if b.is_some_and(|n| n.is_macro) {
                format!("#define · L{}", site.line)
            } else if let Some(via) = b.and_then(|n| n.via.as_ref()) {
                localized!(
                    app.lang,
                    "via {} · L{}",
                    "经 {} · L{}",
                    fit(&via.label(), 18),
                    site.line
                )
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
        let detail = if let Some(role) = b
            .map(|n| n.role)
            .filter(|role| *role != FunctionRole::Normal)
        {
            format!("{} · {}", role.label(app.lang), detail)
        } else {
            detail
        };
        let pad = if pinned || chosen {
            12
        } else if w < 160 {
            8
        } else {
            10
        };
        let width = w - pad * 2;
        let weight = if root || chosen { "bold" } else { "normal" };
        let mut title = |size, baseline: i32, name: &str| {
            write!(self.svg,r#"<text x="{}" y="{}" fill="{INK}" font-size="{size}" font-weight="{weight}" font-family="Consolas, Microsoft YaHei UI, monospace">{}</text>"#,x+pad,y+baseline,escape(name)).unwrap();
        };
        // Very long names still use both lines, keeping the module and
        // operation visible. The tooltip always carries the original name.
        let shortened;
        let name = if self.full && text_units(&place.name) > 2 * (width * 100 / (12 * 56)) as usize
        {
            shortened = fit(&place.name, 2 * (width * 100 / (13 * 56)) as usize);
            shortened.as_str()
        } else {
            &place.name
        };
        if self.full
            && let Some((size, first, last)) = wrap_name(name, width)
        {
            title(size, 15, first);
            title(size, 30, last);
        } else {
            let (size, name) = name_label(&place.name, width);
            title(size, 23, &name);
        }
        right -= PEEK_W;
        let room = ((right - x - pad - 2) * 100 / 675).max(1) as usize;
        let sub = if self.full && text_units(&detail) > room && sites.len() > 1 {
            location_label(&format!("{}× L{}", sites.len(), sites[0].line), room)
        } else {
            location_label(&detail, room)
        };
        write!(self.svg,r#"<text x="{}" y="{}" fill="{INK}" fill-opacity="0.94" font-size="12" font-family="Consolas, Microsoft YaHei UI, monospace">{}</text>"#,x+pad,fy+4,escape(&sub)).unwrap();
        let ex = right + PEEK_W / 2 - 1;
        let ey = fy;
        let tip = if peeking {
            // A solid, reversed eye stays readable even on a pinned amber card.
            write!(self.svg,r##"<rect x="{}" y="{}" width="22" height="21" rx="6" fill="{EYE}" stroke="{INSPECTING}"/><path d="M{} {ey}q8 -12 16 0q-8 12 -16 0Z" fill="#fff"/><circle cx="{ex}" cy="{ey}" r="3.3" fill="{EYE}"/><circle cx="{}" cy="{}" r="1.1" fill="#fff"/>"##, ex-11, ey-10, ex-8,ex+1,ey-1).unwrap();
            localized!(app.lang, "Close preview · {}", "关闭预览 · {}", place.name)
        } else {
            write!(self.svg,r#"<path d="M{} {ey}q7 -10 14 0q-7 10 -14 0Z" fill="none" stroke="{INK}" stroke-opacity="0.8" stroke-width="1.3"/><circle cx="{ex}" cy="{ey}" r="2.2" fill="{INK}" fill-opacity="0.8"/>"#,ex-7).unwrap();
            localized!(app.lang, "Preview {}", "预览 {}", place.name)
        };
        self.spot(
            format!("peek-{suffix}"),
            [right, bottom, PEEK_W, foot_h],
            &tip,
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
        let via_detail = b.and_then(|n| n.via.as_ref()).map(|v| v.detail());
        self.spot(
            format!("go-{suffix}"),
            [x, y, w, title_h],
            &format!(
                "{}  ·  {}:{position}  {note} {origin}{}",
                place.name,
                place.path,
                via_detail
                    .as_deref()
                    .map(|detail| format!("  via {detail}"))
                    .unwrap_or_default()
            ),
        );
        let area = [x, bottom, right - x, foot_h];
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
                    "{} → {} · {} call site(s) · {}:{}:{}{}",
                    "{} → {} · {} 处调用 · {}:{}:{}{}",
                    from.name,
                    to.name,
                    sites.len(),
                    site.path,
                    site.line,
                    site.column,
                    via_detail
                        .as_deref()
                        .map(|detail| format!(" · via {detail}"))
                        .unwrap_or_default()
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

pub(crate) fn visible_nodes(graph: &Graph, dir: Direction) -> Vec<usize> {
    fn collect(graph: &Graph, ids: &[usize], result: &mut Vec<usize>) {
        for &i in ids {
            result.push(i);
            let node = &graph.nodes[i];
            if node.expanded {
                collect(graph, &node.children, result);
            }
        }
    }
    let mut visible = Vec::new();
    collect(graph, &graph.roots[dir.slot()], &mut visible);
    visible
}

// Store a position in traversal order, independent of page size or layout.
// Explicit page buttons set it to the first new row and override selection.
pub fn anchor(app: &mut App, i: usize) {
    if app.options.group_by != crate::app::GroupBy::None {
        app.reveal_group(i);
        return;
    }
    let dir = app.graph.nodes[i].dir;
    if let Some(at) = visible_nodes(&app.graph, dir)
        .iter()
        .position(|&id| id == i)
    {
        app.offsets[dir.slot()] = at;
    }
}

struct Side {
    dir: Direction,
    visible: Vec<usize>,
    count: usize,
    page: usize,
    pages: usize,
    prev: Option<usize>,
    next: Option<usize>,
}

impl Side {
    fn new(app: &App, dir: Direction) -> Self {
        let visible = if app.focus.is_none_or(|d| d == dir) {
            visible_nodes(&app.graph, dir)
        } else {
            vec![]
        };
        Self {
            dir,
            visible,
            count: app.graph.roots[dir.slot()].len(),
            page: 0,
            pages: 1,
            prev: None,
            next: None,
        }
    }

    fn depth(&self, app: &App) -> usize {
        self.visible
            .iter()
            .map(|&i| app.graph.nodes[i].depth)
            .max()
            .unwrap_or(usize::from(app.focus.is_none_or(|dir| dir == self.dir)))
    }

    // A stacked branch needs a row for its parent. Repeat the closest
    // ancestors, always leaving room for at least one new node.
    fn stacked_page(&mut self, app: &App, limit: usize) {
        let mut starts = vec![];
        let mut at = 0;
        while at < self.visible.len() {
            let depth = app.graph.nodes[self.visible[at]].depth;
            let repeat = (depth - 1).min(limit.saturating_sub(2));
            let mut end = (at + limit - repeat).min(self.visible.len());
            if end < self.visible.len()
                && end > at + 1
                && app.graph.nodes[self.visible[end]].parent == Some(self.visible[end - 1])
            {
                end -= 1;
            }
            starts.push((at, end, repeat));
            at = end;
        }
        let offset = app.offsets[self.dir.slot()];
        self.page = starts.partition_point(|&(at, _, _)| at <= offset) - 1;
        self.pages = starts.len();
        self.prev = self.page.checked_sub(1).map(|i| starts[i].0);
        self.next = starts.get(self.page + 1).map(|s| s.0);
        let (first, end, repeat) = starts[self.page];
        self.window(app, first, end, repeat);
    }

    fn window(&mut self, app: &App, first: usize, end: usize, repeat: usize) {
        self.visible.truncate(end);
        self.visible.drain(..first);
        for _ in 0..repeat {
            let Some(i) = app.graph.nodes[self.visible[0]].parent else {
                break;
            };
            self.visible.insert(0, i);
        }
    }

    // In a layered tree only leaves cost a row. The first leaf of a new
    // page can be deep inside a branch. Repeat its path, never an orphan.
    fn paginate(&mut self, app: &App, limit: usize, layered: bool) {
        if self.visible.len() <= limit {
            return;
        }
        if !layered && app.panel == Panel::Graph {
            self.stacked_page(app, limit);
            return;
        }
        let rows: Vec<_> = self
            .visible
            .iter()
            .enumerate()
            .filter_map(|(pos, &i)| {
                let n = &app.graph.nodes[i];
                (!layered || !n.expanded || n.children.is_empty()).then_some(pos)
            })
            .collect();
        if rows.is_empty() {
            return;
        }
        let offset = app.offsets[self.dir.slot()];
        let row = rows
            .partition_point(|&pos| pos < offset)
            .min(rows.len() - 1);
        self.page = row / limit;
        self.pages = rows.len().div_ceil(limit);
        let at = self.page * limit;
        self.prev = at.checked_sub(limit).map(|i| rows[i]);
        self.next = rows.get(at + limit).copied();
        let first = rows[at];
        let last = rows[(at + limit).min(rows.len()) - 1];
        self.window(app, first, last + 1, if layered { MAX_DEPTH } else { 0 });
    }

    fn rows(&self) -> i32 {
        self.visible.len().max(1) as i32
    }
    fn header(&self, d: &mut Drawing, app: &App, area: Rect, wide: bool) {
        let Rect { x, y, w } = area;
        let incoming = self.dir == Direction::In;
        let color = ACCENT;
        let title = crate::ui::direction(app, self.dir);
        let hx = x + if wide { 0 } else { 17 };
        let paged = self.pages > 1;
        let page_text = format!("{}/{}", self.page + 1, self.pages);
        let label_width = page_text.len() as i32 * 6 + 5;
        let room = x + w - hx - label_width - 54;
        let label = if paged && room < 56 {
            let short = if incoming {
                app.lang.text("In", "上游")
            } else {
                app.lang.text("Out", "下游")
            };
            if room >= 48 {
                format!("{short}  {}", self.count)
            } else {
                short.to_owned()
            }
        } else if paged && room < 72 {
            title.to_owned()
        } else {
            crate::ui::heading(app, self.dir, self.count)
        };
        d.heading(hx, y + 17, INK, &label);
        if paged {
            let action = if incoming { "left" } else { "right" };
            let right = x + w;
            let label_x = right - 26 - label_width;
            d.label(label_x, y + 17, 11, INK, &page_text);
            for (prev, x, offset, tooltip) in [
                (
                    true,
                    label_x - 26,
                    self.prev,
                    app.lang.text("Previous group", "上一组"),
                ),
                (
                    false,
                    right - 24,
                    self.next,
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
            if wide {
                Rect { y: d.top, ..area }
            } else {
                area
            },
            wide,
        );
        let Rect { x, y, w } = area;
        let incoming = self.dir == Direction::In;
        let color = ACCENT;
        let y = y + 30;
        let mut drawn = Vec::new();
        let levels = self.depth(app).saturating_sub(1).max(1) as i32;
        let cy = center.y + NODE / 2;
        for (row, &i) in self.visible.iter().enumerate() {
            let node = &app.graph.nodes[i];
            let gutter = if wide { 0 } else { 17 };
            let shift = ((w - gutter - 128) / levels).clamp(2, 16);
            let indent = gutter + (node.depth - 1) as i32 * shift;
            let card = Rect {
                x: x + indent,
                y: y + d.step * row as i32,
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
                d.connector(sx, sy, ex, ey);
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
        let shown = &side.visible;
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
                let y = *rows * 2;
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
        let top = center.y - (self.rows - 1) * d.step / 2;
        let col = |level: usize| columns[level - 1];
        // Keep depth labels on one baseline. A count for direct callers
        // belongs above the adjacent column, not the outermost leaves.
        let mut header = col(1);
        header.y = d.top;
        side.header(d, app, header, true);
        for level in 2..=self.depth {
            let count = self.nodes.iter().filter(|(_, l, _)| *l == level).count();
            let title = localized!(
                app.lang,
                "{level} hops  ·  {count}",
                "第 {level} 层  ·  {count}"
            );
            d.heading(col(level).x, d.top + 17, INK, &title);
        }
        for &(i, level, offset) in &self.nodes {
            let node = &app.graph.nodes[i];
            let card = Rect {
                y: top + offset * d.step / 2,
                ..col(level)
            };
            let parent = node
                .parent
                .and_then(|p| self.nodes.iter().find(|(j, _, _)| *j == p))
                .map(|&(_, l, dy)| Rect {
                    y: top + dy * d.step / 2,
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
                d.connector(sx, sy, ex, ey);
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
    let min = if app.panel == Panel::Graph {
        MIN_COLUMN
    } else {
        124
    };
    let gap = (w / (n as i32 * 6))
        .clamp(MIN_GAP, 48)
        .min((w - n as i32 * min) / (n as i32 - 1));
    let available = w - gap * (n as i32 - 1);
    let mut widths = vec![min; n];
    let desired = |name: &str| (text_units(name) as i32 * 7 + 22).clamp(min, 235);
    widths[root] = desired(&place.name).max(if app.panel == Panel::Graph { 172 } else { 152 });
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
    let base = min * n as i32;
    let mut x = pad;
    let mut cols = Vec::new();
    for (j, width) in widths.into_iter().enumerate() {
        let width = if j == n - 1 {
            pad + w - x
        } else if total > available {
            min + (width - min) * (available - base) / (total - base).max(1)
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

// The narrow layout stacks both directions and the center. Give spare
// rows from a short direction to the busy side, excluding hidden groups.
fn row_limits(app: &App, sides: &[Side; 2], wide: bool, height: Option<i32>) -> [usize; 2] {
    let Some(height) = height else {
        return [if wide { 8 } else { 4 }; 2];
    };
    let directions = if app.focus.is_some() { 1 } else { 2 };
    let overhead = if wide {
        34
    } else {
        34 + directions * 30 + MIN_STEP
    };
    let rows = ((height - overhead) / MIN_STEP).max(1) as usize;
    if wide || app.focus.is_some() {
        return [rows; 2];
    }
    let left = sides[0].rows() as usize;
    let right = sides[1].rows() as usize;
    let first = (rows / 2).min(left).max(rows.saturating_sub(right));
    [first.max(1), rows.saturating_sub(first).max(1)]
}

pub fn render(app: &App, place: &Place, viewport: Option<i32>) -> Value {
    let width = if app.width == 0 {
        640
    } else {
        app.width as i32
    };
    let (mut d, center, baseline, h) = if app.options.group_by != crate::app::GroupBy::None {
        grouped::layout(app, width, viewport)
    } else {
        branches(app, place, width, viewport)
    };
    d.graph_actions(app, center, baseline);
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

fn branches(
    app: &App,
    place: &Place,
    width: i32,
    viewport: Option<i32>,
) -> (Drawing, Rect, i32, i32) {
    let full = viewport.is_some();
    let wide = width >= 568 || (app.focus.is_some() && width >= 392);
    let pad = 4;
    let w = width - 2 * pad;
    let mut sides = BOTH.map(|dir| Side::new(app, dir));
    // Plan from the whole expanded tree in the maximized view so moving
    // between pages cannot change what a row costs or hide a sibling.
    let depth = sides.iter().map(|s| s.depth(app)).sum::<usize>() as i32;
    let by_leaf = full && wide && w >= (depth + 1) * MIN_COLUMN + depth * MIN_GAP;
    let limits = row_limits(app, &sides, wide, viewport);
    for (side, mut limit) in sides.iter_mut().zip(limits) {
        if by_leaf {
            // Four hotspots per card plus the center and paging controls
            // must fit Winc's 1,000-hotspot limit even on tall displays.
            limit = limit.min(120 / side.depth(app).max(1));
        }
        side.paginate(app, limit, by_leaf);
    }
    let [left, right] = sides;
    let trees = [Layered::layout(app, &left), Layered::layout(app, &right)];
    let levels = (trees[0].depth + trees[1].depth) as i32;
    let layered = by_leaf || (!full && wide && w >= (levels + 1) * 136 + levels * 24);
    let mut cols = [vec![], vec![]];
    let rows = if layered {
        trees[0].rows.max(trees[1].rows)
    } else if wide {
        left.rows().max(right.rows())
    } else {
        left.rows() + right.rows() + 1 - i32::from(app.focus.is_some())
    };
    let overhead = if wide {
        34
    } else if app.focus.is_some() {
        64
    } else {
        94
    };
    let step = viewport.map_or(STEP, |h| ((h - overhead) / rows).clamp(MIN_STEP, 88));
    let natural = overhead + rows * step;
    let h = viewport.unwrap_or(natural).max(natural);
    // Keep the header at the top on a short final page.
    let top = if left.pages > 1 || right.pages > 1 {
        4
    } else {
        4 + (h - natural) / 2
    };
    let (a, center, b) = if layered {
        let (mut center, layout) = columns(app, &trees, place, w, pad);
        cols = layout;
        center.y = top + 30 + (rows - 1) * step / 2;
        (center, center, center)
    } else if wide {
        let gap = (w / 18).clamp(30, 56);
        let cw = (w * 28 / 100).max(MIN_COLUMN);
        let side = if app.focus.is_some() {
            w - cw - gap
        } else {
            (w - cw - 2 * gap) / 2
        };
        let area = |x, count| Rect {
            x,
            y: top + (rows - count) * step / 2,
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
                y: top + 30 + (rows - 1) * step / 2,
                w: cw,
            },
            area(width - pad - side, right.rows()),
        )
    } else {
        let cy = if app.focus == Some(Direction::Out) {
            top + 30
        } else {
            top + 30 + left.rows() * step + 30
        };
        (
            Rect { x: pad, y: top, w },
            Rect {
                x: pad + 17,
                y: cy,
                w: w - 17,
            },
            Rect {
                x: pad,
                y: cy + step,
                w,
            },
        )
    };
    let mut d = Drawing {
        svg: svg_start(width, h),
        spots: vec![],
        epoch: app.epoch,
        full,
        step,
        top,
    };
    if layered {
        trees[0].paint(&mut d, app, &left, center, &cols[0]);
        trees[1].paint(&mut d, app, &right, center, &cols[1]);
    } else {
        left.paint(&mut d, app, a, center, wide);
        right.paint(&mut d, app, b, center, wide);
    }
    let baseline = if wide { top + 17 } else { center.y - 13 };
    (d, center, baseline, h)
}

#[cfg(test)]
mod tests {
    use super::{copy_scale, location_label, text_units, wrap_name};

    #[test]
    fn copy_size_is_bounded_for_large_and_tall_panels() {
        for (w, h, expected) in [
            (682, 610, 2),
            (684, 881, 2),
            (1000, 1000, 2),
            (1001, 1000, 1),
            (180, 2049, 1),
            (2400, 4096, 1),
        ] {
            assert_eq!(copy_scale(w, h), expected);
        }
    }

    #[test]
    fn wrapped_identifiers_prefer_word_boundaries_and_preserve_unicode() {
        for name in [
            "ReadCalibrationData",
            "控制器_发送数据_Channel17",
            "Input_DriverStatus",
            "abcdefghijklmnopqrstuvw",
        ] {
            let (size, a, b) = wrap_name(name, 114).unwrap();
            assert_eq!(format!("{a}{b}"), name);
            for part in [a, b] {
                assert!(text_units(part) * size as usize * 56 <= 11400);
            }
            if name == "ReadCalibrationData" {
                assert_eq!((a, b), ("Read", "CalibrationData"));
            }
        }
    }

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
