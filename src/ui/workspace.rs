//! Winc page controls for the four tasks and the focused call path.
use super::*;

pub(super) fn panel_width(app: &App) -> usize {
    if app.width == 0 { 640 } else { app.width }
}

pub(super) fn tabs(app: &App) -> Vec<Value> {
    let l = app.lang;
    let current = if !app.research.title.is_empty() {
        Task::Analysis
    } else if app.reader.visible() {
        Task::Project
    } else {
        app.task
    };
    let width = panel_width(app);
    let icons = width >= 420;
    let small = width < 310;
    let items = [
        (
            Task::Calls,
            "tab-calls",
            "icons/graph.svg",
            l.text("Calls", "调用"),
            l.text(
                "Graph, list, trace and source previews",
                "调用图、列表、逐层追踪与源码预览",
            ),
        ),
        (
            Task::Analysis,
            "tab-analysis",
            "icons/line.svg",
            if small {
                l.text("Inspect", "分析")
            } else {
                l.text("Analysis", "分析")
            },
            l.text(
                "Read/write, calls, paths, entry points and callbacks",
                "变量读写、调用明细、路径、入口与回调",
            ),
        ),
        (
            Task::Bookmarks,
            "tags",
            "icons/bookmark.svg",
            if small {
                l.text("Saved", "书签")
            } else {
                l.text("Bookmarks", "书签")
            },
            l.text(
                "Cursor bookmarks and notes · Ctrl+Alt+B",
                "收藏光标、编辑备注与导入导出 · Ctrl+Alt+B",
            ),
        ),
        (
            Task::Project,
            "tab-project",
            "icons/database.svg",
            l.text("Project", "工程"),
            l.text(
                "Index, symbols, outline, macros and help",
                "工程索引、符号搜索、大纲、宏配置与帮助",
            ),
        ),
    ];
    let mut buttons = Vec::new();
    for (section, id, glyph, name, tip) in items {
        let active = current == section;
        let mut b = tool(id, name, glyph, tip, active);
        b["compact"] = json!(false);
        b["primary"] = json!(active);
        if !icons {
            b.as_object_mut().unwrap().remove("icon");
        }
        buttons.push(b);
    }
    if width < 236 {
        let other = buttons.split_off(2);
        vec![section(vec![strip(buttons), strip(other)])]
    } else {
        vec![strip(buttons)]
    }
}

fn heading_text(title: &str) -> Value {
    json!({"type":"text","spans":[{"text":title,"bold":true}]})
}

pub(super) fn reading_state(app: &App) -> Option<Value> {
    let l = app.lang;
    let mut spans = vec![];
    if app.locked {
        spans.push(json!({"text":l.text("Locked","已锁定"),"fg":"ansi:yellow","bold":true}));
    }
    if app.reader.auto {
        spans.push(
            json!({"text":l.text("Auto preview on","自动预览已开启"),"fg":"ansi:cyan","bold":true}),
        );
    }
    if app.options.active() || app.options.unique {
        spans.push(json!({"text":l.text("Filtered","已过滤"),"bold":true}));
    }
    if app.tint {
        spans.push(json!({"text":l.text("Dim code","灰显中"),"dim":true}));
    }
    if spans.is_empty() {
        return None;
    }
    let mut parts = vec![];
    for span in spans {
        if !parts.is_empty() {
            parts.push(json!({"text":"  ·  ","dim":true}));
        }
        parts.push(span);
    }
    Some(json!({"type":"text","id":"reading-state","spans":parts}))
}

pub(super) fn analysis(app: &App, out: &mut Vec<Value>) {
    let l = app.lang;
    out.push(heading_text(l.text("Cursor or selection", "光标与选区")));
    let flow = json!({"type":"button","text":l.text("Data flow","数据流"),"id":"flow","icon":"icons/both.svg","tooltip":l.text("Trace sources and destinations of a C/C++ variable","追踪 C/C++ 变量的来源及去向")});
    let refs = reference_button(app, false);
    if panel_width(app) < 240 {
        out.push(refs);
        out.push(flow);
    } else {
        out.push(strip(vec![refs, flow]));
    }
    out.push(json!({"type":"separator"}));
    if let Some(center) = &app.graph.center {
        let label = if app.locked {
            l.text("Locked", "锁定中心")
        } else {
            l.text("Current function", "当前函数")
        };
        out.push(json!({"type":"text","spans":[{"text":format!("{label}  "),"dim":true},
            {"text":center.name,"bold":true,"fg":"ansi:cyan","link":format!("go-{}-root",app.epoch)}]}));
        if !app.options.hide_center_file {
            out.push(hint(format!("{}  ·  L{}", center.file(), center.line)));
        }
        out.push(strip(vec![json!({"type":"button","id":"context","icon":"icons/context.svg","text":l.text("AI context","AI 上下文"),"tooltip":l.text("Choose code and preview before copying locally","选择源码，预览后复制到本机剪贴板")})]));
        for (id, name, glyph, tip) in [
            (
                "call-sites",
                l.text("Call sites", "调用明细"),
                "icons/callees.svg",
                l.text(
                    "Inspect calls and macro expansions in source order.",
                    "按源码顺序查看调用点和宏展开依据。",
                ),
            ),
            (
                "call-path",
                l.text("Call path", "调用路径"),
                "icons/next.svg",
                l.text(
                    "Find a shortest static path to a named function.",
                    "输入目标函数全名，查找最短静态调用路径。",
                ),
            ),
            (
                "entry-points",
                l.text("Entry points", "入口追踪"),
                "icons/callers.svg",
                l.text(
                    "Trace callers back to possible entry functions.",
                    "反向追踪没有上游调用者的候选入口。",
                ),
            ),
            (
                "callbacks",
                l.text("Callbacks", "回调候选"),
                "icons/function.svg",
                l.text(
                    "Check callback registrations and interface tables.",
                    "检查函数指针赋值、回调注册与接口表。",
                ),
            ),
        ] {
            let mut button = action(id, name, glyph, tip);
            button["compact"] = json!(false);
            button["subtle"] = json!(false);
            out.push(section(vec![strip(vec![button]), hint(tip)]));
        }
    } else {
        out.push(hint(l.text(
            "Select a function in the editor to inspect its calls and paths.",
            "在编辑器中选中函数，即可查看明细、调用路径与入口。",
        )));
        out.push(icon("refresh", l.text("Refresh", "刷新"), "winc:refresh"));
    }
    if let Some(view) = &app.preview {
        out.push(json!({"type":"separator"}));
        out.push(heading_text(&view.hit.place.name));
        out.push(strip(vec![reference_button(app, true)]));
    }
}

pub(super) fn index_summary(app: &App, out: &mut Vec<Value>) {
    let i = &app.index;
    let l = app.lang;
    let (files, skipped) = i.file_counts();
    let scope = if i.scope.is_empty() {
        i.root
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or(l.text("Workspace", "工作区"))
            .to_owned()
    } else {
        i.scope.join(l.text(", ", "、"))
    };
    let mut status = localized!(l, "{files} files", "{files} 文件");
    if skipped > 0 {
        status.push_str(&localized!(l, " · {skipped} skipped", " · 跳过 {skipped}"));
    }
    let room = (panel_width(app) / 8).saturating_sub(text_units(&status) + 12);
    let text = if room >= 5 {
        format!("{}  ·  {status}", fit(&scope, room))
    } else {
        status
    };
    out.push(strip(vec![
        action(
            "reindex",
            l.text("Rebuild index", "重建索引"),
            "icons/database.svg",
            &i.status(),
        ),
        action(
            "scope",
            l.text("Folders", "索引范围"),
            "winc:folder",
            &scope,
        ),
        hint(text),
    ]));
}

fn labeled_group(app: &App, title: &str, mut buttons: Vec<Value>, out: &mut Vec<Value>) {
    if buttons.is_empty() {
        return;
    }
    for b in &mut buttons {
        b["compact"] = json!(false);
    }
    let mut group = vec![heading_text(title)];
    toolbar(app, buttons, &mut group);
    out.push(section(group));
}

pub(super) fn project(app: &App, out: &mut Vec<Value>) {
    let l = app.lang;
    let mut tools = vec![];
    reader_tools(app, &mut tools);
    labeled_group(app, l.text("Explore code", "浏览代码"), tools, out);
    out.push(json!({"type":"separator"}));
    let mut index = vec![];
    index_tools(app, &mut index);
    labeled_group(app, l.text("Workspace index", "工程索引"), index, out);
    if app.index.complete && app.index.authorized && !app.index.busy() {
        out.push(hint(app.index.status()));
    }
    index_notice(app, out);
    let mut macros = vec![];
    macro_tools(app, &mut macros);
    if !macros.is_empty() {
        out.push(json!({"type":"separator"}));
        macros.push(icon("refresh", l.text("Refresh", "刷新"), "winc:refresh"));
        labeled_group(
            app,
            l.text("Macros and conditions", "宏与条件编译"),
            macros,
            out,
        );
        preprocessor(app, out);
    }
    out.push(json!({"type":"separator"}));
    let mut tools = vec![];
    extra_tools(app, &mut tools);
    tools.push(tool(
        "follow",
        l.text("Follow callee", "跟随调用名称"),
        "icons/follow.svg",
        l.text(
            "When off, follow the enclosing function.",
            "关闭时跟随光标所在函数。",
        ),
        app.follow_call,
    ));
    labeled_group(app, l.text("Reading and help", "阅读与帮助"), tools, out);
    if let Some(summary) = active_summary(app) {
        out.push(hint(summary));
    }
    detail_content(app, out, true);
    let edition = if app.editor_colors {
        l.text("Editor colors", "编辑器着色版")
    } else {
        l.text("Lite", "轻量版")
    };
    out.push(hint(format!(
        "CodeScope  {}  ·  {edition}",
        env!("CARGO_PKG_VERSION")
    )));
}

pub(super) fn trace_content(app: &App, out: &mut Vec<Value>, center: &Place) {
    let l = app.lang;
    let path = app.trace_path();
    let current = path.last().copied();
    let epoch = app.epoch;
    let width = panel_width(app);
    let mut route = vec![];
    for (level, place) in std::iter::once(center)
        .chain(path.iter().map(|&i| &app.graph.nodes[i].hit.place))
        .enumerate()
    {
        let now = level == path.len();
        let id = format!("hop-{epoch}-{level}");
        let prefix = if level == 0 {
            l.text("Root", "中心").to_owned()
        } else {
            format!("{level:02}")
        };
        let mut spans = vec![
            json!({"text":format!("{prefix}   "),"dim":!now,"bold":now}),
            json!({"text":fit(&place.name,(width/8).saturating_sub(10).max(7)),
                "link":id,"bold":now,"fg":if now {"ansi:cyan"} else {"ansi:blue"}}),
        ];
        if level > 0
            && width >= 400
            && text_units(&place.name) + text_units(place.file()) + 18 < width / 8
        {
            spans.push(json!({"text":format!("   {} · L{}",place.file(),place.line),"dim":true}));
        }
        route.push(json!({"type":"text","id":id,"spans":spans,"tooltip":format!("{}:{} · {}",place.path,place.line,place.name)}));
    }
    let mut header = vec![];
    if width >= 310 || current.is_none() {
        header.push(heading_text(l.text("Call path", "追踪路径")));
    }
    if current.is_some() {
        let mut back = action(
            &format!("return-{epoch}-{}", path.len() - 1),
            l.text("Back", "返回上层"),
            "icons/back.svg",
            l.text("Preview the previous hop.", "回到上一个函数并预览定义。"),
        );
        back["compact"] = json!(false);
        header.push(back);
    }
    let at = current.map_or(center, |i| &app.graph.nodes[i].hit.place);
    let key = current.map_or_else(|| format!("{epoch}-root"), |i| format!("{epoch}-{i}"));
    header.push(peek_button(app, current, &key, at));
    header.push(action(
        &format!("go-{key}"),
        l.text("Open source", "打开源码"),
        "winc:open",
        &at.detail(),
    ));
    out.push(strip(header));
    out.push(json!({"type":"box","id":"trace-path","style":"surface","gap":4,"children":route}));
    preview(app, out);
    let mut items = vec![];
    let dirs = if let Some(i) = current {
        vec![app.graph.nodes[i].dir]
    } else if let Some(dir) = app.focus {
        vec![dir]
    } else {
        vec![Direction::Out, Direction::In]
    };
    for dir in dirs {
        let nodes = current.map_or(&app.graph.roots[dir.slot()], |i| {
            &app.graph.nodes[i].children
        });
        items.push(heading_text(&heading(app, dir, nodes.len())));
        if nodes.is_empty() {
            let note = current.map_or("", |i| app.graph.nodes[i].note(&app.docs, l));
            let limited = current.is_some_and(|i| {
                app.options.max_depth != 0 && app.graph.nodes[i].depth >= app.options.max_depth
            });
            items.push(hint(if limited {
                l.text("Depth limit", "已到达设置的深度上限")
            } else if note.is_empty() {
                empty(app, dir)
            } else {
                note
            }));
        }
        let range = branch_group(app, dir, nodes.len(), &mut items);
        for &i in &nodes[range] {
            let b = &app.graph.nodes[i];
            let p = &b.hit.place;
            let key = format!("{epoch}-{i}");
            let mut controls = vec![];
            let id = if b.looped {
                format!("go-{key}")
            } else {
                format!("step-{key}")
            };
            let label = fit(&p.name, (width.saturating_sub(96) / 8).max(7));
            let arrow = if b.looped {
                "↻"
            } else if dir == Direction::Out {
                "↘"
            } else {
                "↖"
            };
            controls.push(json!({"type":"link","id":id,"text":format!("{arrow} {label}"),"tooltip":p.detail()}));
            if let Some(site) = b.sites.first() {
                controls.push(action(
                    &format!("site-{key}"),
                    l.text("Call site", "调用点"),
                    "icons/line.svg",
                    &site.detail(),
                ));
            }
            controls.push(peek_button(app, Some(i), &key, p));
            items.push(strip(controls));
            let via = b
                .via
                .as_ref()
                .map(|v| format!("  ·  {}", v.label()))
                .unwrap_or_default();
            items.push(hint(format!(
                "{}  {}{via}",
                p.detail(),
                b.note(&app.docs, l)
            )));
        }
    }
    out.push(json!({"type":"box","id":"trace-next","style":"flush","gap":4,"maxHeight":350,"children":items}));
}
