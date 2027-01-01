//! Cursor capture and saved locations are separate tasks, sharing the host's native fields.
use super::*;
use crate::app::Bookmark;
use crate::source::by_path;
use std::collections::BTreeMap;

fn relative_path(app: &App, place: &Place) -> String {
    app.index
        .root
        .as_ref()
        .and_then(|root| std::path::Path::new(&place.path).strip_prefix(root).ok())
        .and_then(|path| path.to_str())
        .unwrap_or(&place.path)
        .replace('\\', "/")
}

fn position(place: &Place) -> String {
    format!("L{}:{}", place.line, place.column)
}

fn cursor(app: &App, width: usize) -> Value {
    let l = app.lang;
    let target = app.bookmark_target.as_ref();
    let saved = target.is_some_and(|p| app.project.bookmarks.iter().any(|b| b.place.same(p)));
    let busy = app.bookmark_busy();
    let mut content = vec![];
    let title = if busy {
        l.text("Reading…", "读取中…")
    } else if app.bookmark_has_draft() && target.is_some() {
        l.text("Draft", "备注草稿")
    } else if saved {
        l.text("Saved at cursor", "光标处已收藏")
    } else {
        l.text("At cursor", "当前光标")
    };
    let mut head = vec![json!({"text":title,"bold":true})];
    let refresh = action(
        "bookmark-refresh",
        l.text("Read current cursor", "重新读取光标"),
        "winc:refresh",
        &target.map(|p| relative_path(app, p)).unwrap_or_default(),
    );
    if let Some(p) = target {
        let line = position(p);
        head.push(json!({"text":format!("    {line}"),"fg":"ansi:cyan","bold":true}));
        if width >= 456 {
            let shortcut = width >= 570 && text_units(p.file()) <= (width - 346) / 8;
            head.push(json!({"text":format!("    {}",fit(p.file(), (width-224)/8))}));
            if shortcut {
                head.push(json!({"text":"     Ctrl+Alt+B","dim":true}));
            }
        }
        content.push(row(vec![json!({"type":"text","spans":head}), refresh]));
        if width < 456 {
            content.push(hint(fit(p.file(), (width.saturating_sub(22) / 7).max(14))));
        }
        if p.name != format!("L{}", p.line) {
            content.push(json!({"type":"text","spans":[{"text":fit(&p.name, (width.saturating_sub(24)/8).max(14)*2),"bold":true}]}));
        }
        if let Some(doc) = by_path(&app.docs, &p.path) {
            let line = doc.line(p.line).trim();
            if meaningful(line) && line != p.name && !line.starts_with(&format!("{}(", p.name)) {
                content.push(snippet(line, &p.name, width.saturating_sub(24) / 8));
            }
        }
    } else {
        content.push(row(vec![json!({"type":"text","spans":head}), refresh]));
        if !busy {
            content.push(hint(l.text(
                "Place the cursor in a source file, then refresh.",
                "请在源码中放置光标，再点刷新。",
            )));
        }
    }
    let note = json!({"type":"input","id":"bookmark-note","value":app.bookmark_draft,
        "placeholder":l.text("Add a note (optional)","添加备注（可选）"),
        "tooltip":l.text("Enter to save this location and note","按 Enter 保存位置和备注")});
    let save = json!({"type":"button","id":"bookmark-save","primary":true,"disabled":busy,
        "text":if saved {l.text("Update note","更新备注")} else {l.text("Add bookmark","添加书签")},
        "icon":if saved {"icons/bookmark-on.svg"}else{"icons/bookmark.svg"},
        "tooltip":l.text("Save the cursor position and note. Ctrl+Alt+B toggles the bookmark.",
            "保存光标行列与备注。Ctrl+Alt+B 快速添加或移除书签。")});
    let mut actions = vec![save];
    if saved {
        actions.push(icon(
            "bookmark-remove",
            l.text("Remove this bookmark", "移除当前书签"),
            "winc:delete",
        ));
    }
    // A field directly in a Winc row is fixed at 200 px. A plain wrapper fills the remainder.
    if width >= 396 {
        actions.insert(0, json!({"type":"box","children":[note]}));
        content.push(row(actions));
    } else {
        content.push(note);
        content.push(strip(actions));
    }
    json!({"type":"box","style":"surface","gap":5,"children":content})
}

fn meaningful(line: &str) -> bool {
    !line.is_empty() && !matches!(line, "{" | "}" | "};" | ";")
}

fn snippet(line: &str, name: &str, units: usize) -> Value {
    let code = fit(line, units.max(14));
    json!({"type":"text","mono":true,"spans":source_line::spans(&code,name,None,None)})
}

fn entry(app: &App, i: usize, width: usize, gutter: usize) -> Value {
    let b = &app.project.bookmarks[i];
    let l = app.lang;
    let p = &b.place;
    let current =
        app.bookmark_target.as_ref().is_some_and(|t| t.same(p)) && !app.bookmark_has_draft();
    let editing = app.bookmark_edit == Some(i);
    let doc = by_path(&app.docs, &p.path);
    let line = doc.map(|d| d.line(p.line).trim()).unwrap_or(&b.anchor);
    let stale = doc.is_some_and(|d| {
        p.line == 0
            || p.line > d.lines.len()
            || !b.anchor.is_empty()
                && line
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(240)
                    .ne(b.anchor.chars())
    });
    // The saved column is important when a symbol occurs twice on the same line.
    let at = position(p);
    let mut title = vec![json!({"text":at,"fg":"ansi:cyan","bold":true,"underline":!editing})];
    let units = width.saturating_sub(36) / 8;
    let room = width.saturating_sub(if width >= 448 { 175 } else { 100 }) / 8;
    let status = if stale {
        Some((l.text("Changed", "行已变化"), "ansi:yellow"))
    } else if b.moved {
        Some((l.text("Moved", "已重定位"), "ansi:yellow"))
    } else if current {
        Some((l.text("Current", "当前"), "ansi:green"))
    } else {
        None
    };
    let label_room = room.saturating_sub(gutter + 2 + status.map_or(0, |(s, _)| text_units(s) + 3));
    let named = p.name != format!("L{}", p.line);
    let own_line = named && text_units(&p.name) > label_room;
    if named && !own_line {
        title.push(json!({"text":format!("{}   {}","\u{2007}".repeat(gutter-at.len()),p.name),"bold":true}));
    }
    if let Some((label, color)) = status {
        title.push(json!({"text":format!("   {label}"),"fg":color}));
    }
    let edit = format!("bookmark-edit-{i}");
    let mut header = vec![json!({"type":"text","spans":title,
        "tooltip":format!("{}  ·  {}  ·  {}",p.name,relative_path(app,p),at).chars().take(480).collect::<String>()})];
    if !editing {
        let label = if b.note.is_empty() {
            l.text("Add note", "添加备注")
        } else {
            l.text("Edit note", "编辑备注")
        };
        let mut pen = action(&edit, label, "icons/edit-note.svg", &b.note);
        if width >= 448 {
            pen["compact"] = json!(false);
        }
        header.push(pen);
        header.push(icon(
            &format!("bookmark-delete-{i}"),
            l.text("Delete bookmark", "删除书签"),
            "winc:delete",
        ));
    }
    // Winc gives a flexible cell a minimum width of 160 px. With 36 px of
    // group and row padding the two 28 px controls still fit a 256 px dock.
    let mut head = strip(header);
    head["gap"] = json!(1);
    let mut lines = vec![head];
    if own_line {
        lines.push(
            json!({"type":"text","spans":[{"text":fit(&p.name,units.max(14)*2),"bold":true}]}),
        );
    }
    if editing {
        lines.push(
            json!({"type":"input","id":"bookmark-edit-text","value":app.bookmark_edit_draft,
            "placeholder":l.text("Write a note…","输入备注…"),"keys":["escape"]}),
        );
        lines.push(strip(vec![
            json!({"type":"button","id":"bookmark-edit-save","text":l.text("Save note","保存备注"),"primary":true}),
            json!({"type":"button","id":"bookmark-edit-cancel","text":l.text("Cancel","取消"),"subtle":true})
        ]));
    } else if !b.note.is_empty() {
        lines.push(
            json!({"type":"text","spans":[{"text":l.text("Note   ","备注   "),"dim":true},
            {"text":fit(&b.note,units.saturating_mul(2).max(18)),"bold":true,"link":format!("bookmark-annotate-{i}")}]}),
        );
    }
    if meaningful(line) && line != p.name && line != format!("{}(", p.name) {
        lines.push(snippet(line, &p.name, units));
    } else if matches!(line, "{" | "}" | "};") && b.note.is_empty() && !editing {
        lines.push(hint(if line == "{" {
            l.text("Start of block", "代码块开始")
        } else {
            l.text("End of block", "代码块结束")
        }));
    }
    if editing {
        json!({"type":"box","style":"card","selected":true,"gap":5,"children":lines})
    } else {
        json!({"type":"box","style":"flush","click":true,"id":format!("bookmark-open-{i}"),
            "selected":current,"gap":2,"children":lines})
    }
}

fn group(app: &App, indices: &[usize], width: usize, filtering: bool) -> Value {
    let l = app.lang;
    let first = *indices.iter().min().unwrap();
    let p = &app.project.bookmarks[first].place;
    let path = relative_path(app, p);
    let file = p.file();
    let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let collapsed = !filtering
        && app
            .project
            .collapsed_files
            .contains(&crate::index::key(&p.path));
    let count = indices.len();
    let mut title = vec![
        json!({"text":fit(file,(width.saturating_sub(82)/8).max(12)),"bold":true}),
        json!({"text":format!("   {count}"),"dim":true}),
    ];
    let room = (width.saturating_sub(110) / 8).saturating_sub(text_units(file));
    let split = !dir.is_empty() && room < 16;
    if !dir.is_empty() && !split {
        title.push(json!({"text":format!("    {}",fit(dir,room)),"dim":true}));
    }
    let mut header = vec![];
    if !filtering {
        header.push(action(
            &format!("bookmark-fold-{first}"),
            if collapsed {
                l.text("Expand file", "展开文件")
            } else {
                l.text("Collapse file", "折叠文件")
            },
            if collapsed {
                "icons/next.svg"
            } else {
                "icons/down.svg"
            },
            &path,
        ));
    }
    let mut caption = vec![json!({"type":"text","spans":title})];
    if split {
        caption.push(hint(fit(dir, (width.saturating_sub(64) / 8).max(12))));
    }
    header.push(json!({"type":"box","gap":1,"children":caption}));
    let mut top = strip(header);
    if !filtering {
        top["click"] = json!(true);
        top["id"] = json!(format!("bookmark-group-{first}"));
    }
    let mut rows = vec![top];
    if !collapsed {
        rows.push(json!({"type":"separator"}));
        let gutter = indices
            .iter()
            .map(|&i| position(&app.project.bookmarks[i].place).len())
            .max()
            .unwrap_or_default();
        for &i in indices {
            rows.push(entry(app, i, width, gutter));
        }
    }
    json!({"type":"box","gap":4,"style":"card","children":rows})
}

fn matches_query(app: &App, b: &Bookmark, query: &str) -> bool {
    if app.project.noted_only && b.note.is_empty() {
        return false;
    }
    if query.is_empty() {
        return true;
    }
    let p = &b.place;
    let haystack = format!(
        "{} {} {} {}",
        p.name,
        b.note,
        relative_path(app, p),
        position(p)
    )
    .to_lowercase();
    query.split_whitespace().all(|term| haystack.contains(term))
}

pub(super) fn panel(app: &App) -> Value {
    let width = panel_width(app);
    let l = app.lang;
    let all = &app.project.bookmarks;
    let count = all.len();
    let query = app.bookmark_query.trim().to_lowercase();
    let filtering = !query.is_empty() || app.project.noted_only;
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    let mut shown = 0;
    for (i, b) in all.iter().enumerate() {
        if matches_query(app, b, &query) {
            groups
                .entry(crate::index::key(&b.place.path))
                .or_default()
                .push(i);
            shown += 1;
        }
    }
    let n = app.scenes.items.len();
    let mut children = vec![
        cursor(app, width),
        strip(vec![
            json!({"type":"button","id":"scenes","text":localized!(l,"Sessions · {n}","阅读现场 · {n}"),"icon":"icons/restore.svg","subtle":true}),
            json!({"type":"button","id":"scene-save","text":l.text("Save","保存现场"),"disabled":app.graph.center.is_none() || app.loading,"tooltip":l.text("Save the call graph and reading position","保存当前调用图和阅读位置")}),
        ]),
    ];
    let counter = if filtering {
        format!("{shown} / {count}")
    } else {
        count.to_string()
    };
    let mut heading = vec![json!({"type":"text","spans":[
        {"text":l.text("Saved","已收藏"),"bold":true},{"text":format!("   {counter}"),"fg":"ansi:cyan","bold":true}
    ]})];
    for (id, caption, glyph) in [
        ("bookmark-import", l.text("Import", "导入"), "winc:upload"),
        ("bookmark-export", l.text("Export", "导出"), "winc:export"),
        (
            "clear-bookmarks",
            l.text("Clear all", "清空全部"),
            "winc:delete",
        ),
    ] {
        if id == "clear-bookmarks" && count == 0 {
            continue;
        }
        let mut button = icon(id, caption, glyph);
        if width >= 480 {
            button["compact"] = json!(false);
        }
        heading.push(button);
    }
    children.push(strip(heading));
    if app.project.confirm_clear && count > 0 {
        let text = localized!(
            l,
            "Delete all {count} bookmarks and their notes in this workspace?",
            "清空本工作区全部 {count} 条书签及备注？"
        );
        children.push(json!({"type":"box","style":"surface","gap":5,"children":[
            {"type":"text","spans":[{"text":text,"bold":true,"fg":"ansi:yellow"}]},
            strip(vec![
                json!({"type":"button","id":"bookmark-clear-cancel","text":l.text("Cancel","取消")}),
                json!({"type":"button","id":"bookmark-clear-confirm","text":l.text("Delete all","确认清空"),"icon":"winc:delete","subtle":true})
            ])
        ]}));
    }
    let search = json!({"type":"input","id":"bookmark-search","value":app.bookmark_query,
        "placeholder":if width<340 {l.text("Find bookmarks…","搜索书签…")}else{l.text("Find symbol, file, line or note…","搜索符号、文件、行号或备注…")},"keys":["escape"]});
    let mut filters = vec![json!({"type":"box","children":[search]})];
    if count > 0 || app.project.noted_only {
        let mut noted = tool(
            "bookmark-noted",
            l.text("With notes", "有备注"),
            "icons/filter.svg",
            l.text("Show only bookmarks with notes", "仅显示有备注的书签"),
            app.project.noted_only,
        );
        if width >= 345 {
            noted["compact"] = json!(false);
        }
        filters.push(noted);
    }
    if filtering {
        filters.push(icon(
            "bookmark-filter-clear",
            l.text("Clear filters", "清除筛选"),
            "icons/close.svg",
        ));
    }
    children.push(strip(filters));
    if app.project.failed {
        children.push(hint(l.text(
            "Workspace settings unavailable. Changes won't persist.",
            "工作区设置不可用，当前修改无法持久保存。",
        )));
    }
    if count == 0 {
        children.push(hint(l.text(
            "No bookmarks yet. Press Ctrl+Alt+B on a source line to save it.",
            "暂无书签。在源码行按 Ctrl+Alt+B 即可收藏。",
        )));
    } else if shown == 0 {
        children.push(hint(l.text(
            "No bookmarks match. Clear filters to see all bookmarks.",
            "没有匹配的书签。清除筛选即可查看全部书签。",
        )));
        children.push(json!({"type":"link","id":"bookmark-show-all","text":l.text("Show all bookmarks","显示全部书签")}));
    } else {
        for indices in groups.values_mut() {
            // Sort only the display. Opening, editing and removing still address the original entry.
            indices.sort_by_key(|&i| (all[i].place.line, all[i].place.column));
            children.push(group(app, indices, width, filtering));
        }
    }
    if shown > 0 {
        children.push(hint(if width >= 570 {
            l.text(
                "Click a row to jump. Click a note to edit it.",
                "点击书签行跳转，点击备注文字编辑。",
            )
        } else {
            l.text(
                "Click a row to jump. Ctrl+Alt+B to toggle.",
                "点击行跳转。Ctrl+Alt+B 切换书签。",
            )
        }));
    }
    json!({"type":"box","id":"bookmarks-panel","gap":10,"children":children})
}
