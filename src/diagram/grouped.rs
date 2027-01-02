//! Render only the active page. Direct neighbours belong to a group, while
//! descendants follow their parent even if they live in a different module.
use super::*;
use crate::app::{GroupRow, Grouped};

const HEADER: i32 = 38;
const CARD: i32 = 68;
const TITLE: i32 = 30;
struct Page {
    dir: Direction,
    grouped: Grouped,
    range: std::ops::Range<usize>,
    page: usize,
    pages: usize,
    prev: Option<usize>,
    next: Option<usize>,
    height: i32,
}

impl Page {
    fn new(app: &App, dir: Direction, grouped: Grouped, budget: i32) -> Self {
        let rows = &grouped.rows;
        let offset = app.offsets[dir.slot()].min(rows.len().saturating_sub(1));
        let mut pages = Vec::new();
        let mut first = 0;
        let mut used = 0;
        for (n, &row) in rows.iter().enumerate() {
            let cost = if matches!(row, GroupRow::Header(_)) {
                HEADER
            } else {
                CARD
            };
            // Keep the first child with its expanded heading whenever possible.
            let needed = cost
                + if cost == HEADER && matches!(rows.get(n + 1), Some(GroupRow::Node(_))) {
                    CARD
                } else {
                    0
                };
            if n > first && used + needed > budget {
                pages.push((first..n, used));
                first = n;
                used = if cost == CARD { HEADER } else { 0 };
            }
            used += cost;
        }
        pages.push((first..rows.len(), used));
        let page = pages
            .partition_point(|(range, _)| range.end <= offset)
            .min(pages.len() - 1);
        let (range, height) = pages[page].clone();
        let empty = rows.is_empty();
        Self {
            dir,
            grouped,
            range,
            page,
            pages: pages.len(),
            prev: page.checked_sub(1).map(|i| pages[i].0.start),
            next: pages.get(page + 1).map(|(r, _)| r.start),
            height: TITLE + height.max(if empty { 50 } else { 0 }),
        }
    }
    fn paint(&self, app: &App, d: &mut Drawing, area: Rect) {
        let dir = self.dir;
        let Rect { x, y, w } = area;
        Side {
            dir,
            visible: vec![],
            count: app.graph.roots[dir.slot()].len(),
            page: self.page,
            pages: self.pages,
            prev: self.prev,
            next: self.next,
        }
        .header(d, app, area, true);
        let mut y = y + TITLE;
        let group = &self.grouped;
        for i in self.range.clone() {
            let node = match group.rows[i] {
                GroupRow::Node(n) => Some(n),
                GroupRow::Header(_) => None,
            };
            if node.is_none() || i == self.range.start {
                let n = group.location(i);
                let item = &group.groups[n];
                let id = group.id(app, dir, n);
                let color = if item.open { INSPECTING } else { ACCENT };
                write!(d.svg,r#"<rect x="{x}" y="{y}" width="{w}" height="31" rx="6" fill="{color}" fill-opacity="0.13" stroke="{color}" stroke-opacity="0.36"/>"#).unwrap();
                let marker = if item.open { "l4 4 4 -4" } else { "l4 4 -4 4" };
                d.line(
                    &format!(
                        "M{} {}{marker}",
                        x + 10,
                        y + if item.open { 14 } else { 11 }
                    ),
                    INK,
                );
                let count = item.count.to_string();
                let badge = w - (count.len() as i32 * 8 + 22);
                let label = fit(&item.name, ((badge - 32).max(30) / 8) as usize);
                d.label(x + 25, y + 20, 13, INK, &label);
                d.label(x + badge + 7, y + 20, 13, INK, &count);
                d.spot(id, [x, y, w, 31], &group.tip(app, n));
                y += HEADER;
            }
            if let Some(n) = node {
                let b = &app.graph.nodes[n];
                let indent = (b.depth as i32 * 12 + 4).min((w - 142).max(10));
                let left = x + indent;
                let join = y + NODE / 2;
                let mid = left - 7;
                d.line(&format!("M{mid} {}V{join}H{left}", y - 7), ACCENT);
                if dir == Direction::In {
                    d.arrow(mid, y - 7, ACCENT, true)
                } else {
                    d.arrow(left, join, ACCENT, false)
                }
                d.card(
                    app,
                    Rect {
                        x: left,
                        y,
                        w: w - indent,
                    },
                    Some(n),
                    &b.hit.place,
                );
                y += CARD;
            }
        }
    }
}

pub(super) fn layout(app: &App, width: i32, viewport: Option<i32>) -> (Drawing, Rect, i32, i32) {
    let both = app.focus.is_none();
    let wide = both && width >= 540;
    let columns = if wide { 2 } else { 1 };
    let rows = if both && !wide { 2 } else { 1 };
    let cw = (width - 8 - (columns - 1) * 16) / columns;
    let total = viewport.unwrap_or(if wide { 610 } else { 660 }) - 108 - rows * TITLE;
    let data = BOTH.map(|dir| app.grouped(dir));
    let available = |dir: Direction| {
        if rows == 1 {
            return total;
        }
        // Stacked columns share one viewport. Hand unused space on the shorter
        // side to the longer one so folding a file can reveal more siblings.
        let other = &data[1 - dir.slot()];
        let need = other.groups.len() as i32 * HEADER
            + (other.rows.len() - other.groups.len()) as i32 * CARD;
        total - (total / 2).min(need.max(50))
    };
    let budgets = BOTH.map(|dir| available(dir).clamp(HEADER + CARD, 1400));
    let pages: Vec<_> = BOTH
        .into_iter()
        .zip(data)
        .filter(|(dir, _)| app.focus.is_none_or(|f| f == *dir))
        .map(|(dir, grouped)| Page::new(app, dir, grouped, budgets[dir.slot()]))
        .collect();
    let h = 108
        + if wide {
            pages.iter().map(|p| p.height).max().unwrap_or_default()
        } else {
            pages.iter().map(|p| p.height).sum()
        };
    let mut d = Drawing {
        svg: svg_start(width, h),
        spots: vec![],
        epoch: app.epoch,
        full: viewport.is_some(),
        step: STEP,
        top: 4,
    };
    let w = (width - 8).min(506);
    let center = Rect {
        x: (width - w) / 2,
        y: 31,
        w,
    };
    let mut y = 104;
    for (i, page) in pages.iter().enumerate() {
        let x = if wide { 4 + (cw + 16) * i as i32 } else { 4 };
        page.paint(app, &mut d, Rect { x, y, w: cw });
        if !wide {
            y += page.height
        }
    }
    (d, center, 18, h)
}
