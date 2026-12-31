use crate::{
    app::{App, Panel, RefFilter, View},
    diagram::{fit, text_units},
    index::Folders,
    model::*,
    source::{Place, by_path},
};
use serde_json::{Value, json};
mod source_line;

// Give active switches a visible dot in addition to the theme's selected
// background. The dark theme's subtle state alone is too easy to miss.
fn on_glyph(glyph: &str) -> &str {
    match glyph {
        "icons/follow.svg" => "icons/follow-on.svg",
        "icons/context.svg" => "icons/context-on.svg",
        "icons/filter.svg" => "icons/filter-on.svg",
        "icons/search.svg" => "icons/search-on.svg",
        "icons/outline.svg" => "icons/outline-on.svg",
        "icons/callers.svg" => "icons/callers-on.svg",
        "icons/both.svg" => "icons/both-on.svg",
        "icons/callees.svg" => "icons/callees-on.svg",
        "icons/unpin.svg" => "icons/unpin-on.svg",
        "icons/apply.svg" => "icons/apply-on.svg",
        "icons/tint.svg" => "icons/tint-on.svg",
        "icons/constant.svg" => "icons/constant-on.svg",
        "icons/function.svg" => "icons/function-on.svg",
        "icons/bookmark.svg" => "icons/bookmark-on.svg",
        _ => glyph,
    }
}
// Winc keeps the name for keyboard navigation while compact draws only the
// 16 px icon. Native hover / focus and the selected background follow its theme.
fn tool(id: &str, name: &str, glyph: &str, tip: &str, active: bool) -> Value {
    let tip = if tip.is_empty() {
        name.to_owned()
    } else {
        format!("{name}  ·  {tip}")
    };
    let glyph = if active { on_glyph(glyph) } else { glyph };
    let tip = if active { format!("✓ {tip}") } else { tip };
    json!({"type":"button", "id":id, "text":name, "icon":glyph, "compact":true,
        "subtle":!active, "tooltip":tip.chars().take(480).collect::<String>()})
}
fn action(id: &str, name: &str, glyph: &str, tip: &str) -> Value {
    tool(id, name, glyph, tip, false)
}
fn icon(id: &str, name: &str, glyph: &str) -> Value {
    action(id, name, glyph, "")
}
fn strip(children: Vec<Value>) -> Value {
    json!({"type":"box","direction":"row","align":"center","gap":3,"children":children})
}

fn hint(text: impl AsRef<str>) -> Value {
    json!({"type":"text","muted":true,"text":text.as_ref()})
}
fn row(children: Vec<Value>) -> Value {
    json!({"type":"box","direction":"row","align":"center","gap":6,"children":children})
}
fn section(children: Vec<Value>) -> Value {
    json!({"type":"box","gap":7,"children":children})
}
pub fn direction(app: &App, dir: Direction) -> &'static str {
    match dir {
        Direction::In => app.lang.text("Callers", "谁调用它"),
        Direction::Out => app.lang.text("Callees", "它调用谁"),
    }
}
pub fn empty(app: &App, dir: Direction) -> &'static str {
    let source = &app.graph.source[dir.slot()];
    if source.is_empty() {
        return app.lang.text("Looking up…", "查询中…");
    }
    if app.index.waiting {
        return app.lang.text("Checking access…", "正在确认权限…");
    }
    if app.index.busy() {
        return app.lang.text("Indexing…", "索引中，结果待补全");
    }
    if !app.graph.inferred[dir.slot()] {
        return app.lang.text("No LSP results", "语言服务未返回关系");
    }
    if !app.index.complete {
        return app.lang.text("None in this file", "当前文件中未发现");
    }
    if app.index.partial() {
        return app.lang.text("None indexed", "已索引文件中未发现");
    }
    if dir == Direction::In {
        app.lang.text("No direct callers", "未发现直接调用它的函数")
    } else {
        app.lang.text("No direct calls", "未发现直接调用")
    }
}
pub fn heading(app: &App, dir: Direction, count: usize) -> String {
    let pending = app.graph.source[dir.slot()].is_empty() || app.index.busy() || app.index.waiting;
    let title = direction(app, dir);
    if pending && count == 0 {
        format!("{title}  …")
    } else {
        format!("{title}  {count}")
    }
}

// Winc 0.4 sends both expand and click for a tree row. Separate native
// controls keep the same click contract as the diagram, including by keyboard.
fn peek_button(app: &App, idx: Option<usize>, key: &str, p: &crate::source::Place) -> Value {
    let on = app.previewing(idx);
    let label = if on {
        app.lang.text("Close preview", "关闭预览")
    } else {
        app.lang.text("Preview", "预览")
    };
    tool(
        &format!("peek-{key}"),
        label,
        if on {
            "icons/preview-on.svg"
        } else {
            "winc:preview"
        },
        &format!("{} · {}:{}", p.name, p.path, p.line),
        on,
    )
}

fn branches(app: &App, indices: &[usize], out: &mut Vec<Value>) {
    for &i in indices {
        let b = &app.graph.nodes[i];
        let p = &b.hit.place;
        let key = format!("{}-{i}", app.epoch);
        let mut cells = vec![];
        if b.expandable(&app.docs) {
            cells.push(if b.expanded {
                icon(
                    &format!("fold-{key}"),
                    app.lang.text("Collapse", "收起分支"),
                    "icons/less.svg",
                )
            } else {
                icon(
                    &format!("fold-{key}"),
                    app.lang.text("Expand", "展开下一层"),
                    "winc:add",
                )
            });
        }
        let prefix = "  ".repeat(b.depth - 1);
        let arrow = if b.dir == Direction::In { "↗" } else { "↘" };
        let width = app.width.saturating_sub(110) / 8;
        let name = fit(&p.name, width.saturating_sub(prefix.len() + 2).max(7));
        cells.push(json!({"type":"link","id":format!("go-{key}"),
            "text":format!("{prefix}{arrow} {name}")}));
        if let Some(site) = b.sites.first() {
            let text = if b.sites.len() == 1 {
                localized!(app.lang, "Call L{}", "调用 L{}", site.line)
            } else {
                localized!(app.lang, "{} calls", "{} 处调用", b.sites.len())
            };
            cells.push(action(
                &format!("site-{key}"),
                &text,
                "icons/line.svg",
                &site.detail(),
            ));
        }
        cells.push(peek_button(app, Some(i), &key, p));
        let note = format!(
            "{}  {}{}",
            p.detail(),
            b.note(&app.docs, app.lang),
            b.via
                .as_ref()
                .map(|v| format!("  via {}", v.label()))
                .unwrap_or_default()
        );
        if app.width >= 460 {
            cells.push(hint(&note));
        }
        out.push(strip(cells));
        if app.width < 460 {
            out.push(hint(note));
        }
        if b.expanded {
            branches(app, &b.children, out);
        }
    }
}

fn trail(app: &App, parent: Option<usize>, depth: usize) -> Vec<Value> {
    let mut out = vec![];
    for (i, (ancestor, p)) in app.trail.items.iter().enumerate() {
        if *ancestor != parent {
            continue;
        }
        let mut item = json!({"id":i.to_string(),"text":p.name,"file":p.file(),"detail":p.detail(),
            "tooltip":p.path.chars().take(480).collect::<String>(),"expanded":true});
        let children = trail(app, Some(i), depth + 1);
        if depth < 12 {
            item["items"] = Value::Array(children);
            out.push(item);
        } else {
            out.push(item);
            out.extend(children);
        }
    }
    out
}

// Compact buttons measure 28 px in Winc. Wrap before a narrow dock clips
// the final control, keeping navigation and view actions grouped.
fn toolbar(app: &App, mut tools: Vec<Value>, out: &mut Vec<Value>) {
    let width = if app.width == 0 { 640 } else { app.width };
    let slots = ((width.saturating_sub(6) + 3) / 31).max(1);
    if tools.len() > slots {
        let second = tools.split_off(tools.len().div_ceil(2));
        out.push(strip(tools));
        out.push(strip(second));
    } else {
        out.push(strip(tools));
    }
}

fn maximize(app: &App, panel: Panel) -> Value {
    let l = app.lang;
    let graph = panel == Panel::Graph;
    let id = if graph {
        "maximize-graph"
    } else {
        "maximize-details"
    };
    if app.panel == panel {
        tool(
            id,
            l.text("Restore split view", "恢复上下分区"),
            "icons/restore.svg",
            l.text(
                "Show the graph and details together.",
                "同时显示调用关系与下方详情。",
            ),
            true,
        )
    } else if graph {
        action(
            id,
            l.text("Maximize call graph", "最大化调用关系"),
            "icons/maximize.svg",
            l.text(
                "Use the entire panel for callers and callees.",
                "只看调用关系，保留锁定和展开状态。",
            ),
        )
    } else {
        action(
            id,
            l.text("Maximize details", "最大化详情"),
            "icons/maximize.svg",
            l.text(
                "Focus on the preview, macros and history.",
                "只看源码预览、宏、阅读路径和索引。",
            ),
        )
    }
}

// Winc truncates a checkbox's native caption at 40% of the panel width.
// Align the boxes on the left and give long names the remainder of the row.
fn folder_row(app: &App, key: &str, label: &str, tip: &str, checked: bool) -> Value {
    let width = if app.width == 0 { 640 } else { app.width };
    let name = fit(label, width.saturating_sub(48) / 8);
    row(vec![
        json!({"type":"checkbox","id":format!("folder-{key}"),"tooltip":tip,"value":checked}),
        json!({"type":"link","id":format!("pickfolder-{key}"),"text":name}),
    ])
}

fn folder_picker(app: &App, folders: &Folders) -> Vec<Value> {
    let l = app.lang;
    let count = folders.count();
    let total = folders.options.len();
    let stamp = folders.generation;
    let pages = total.div_ceil(Folders::PAGE_SIZE);
    let valid = folders.all || count > 0;
    let mut apply = icon(
        "scope-apply",
        l.text("Apply without building", "应用范围，稍后手动建索引"),
        "icons/apply.svg",
    );
    let mut build = tool(
        "scope-build",
        l.text("Apply and build index", "应用并建立索引"),
        "icons/database.svg",
        l.text(
            "Keep the previous index until this build succeeds.",
            "完成前保留原索引。",
        ),
        valid,
    );
    apply["disabled"] = json!(!valid);
    build["disabled"] = json!(!valid);
    let mut out = vec![
        json!({"type":"heading","text":l.text("Index folders","索引范围")}),
        hint(
            app.index
                .root
                .as_ref()
                .and_then(|r| r.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
        strip(vec![
            build,
            apply,
            icon(
                "scope-clear",
                l.text("Clear selection", "清空勾选"),
                "icons/clear.svg",
            ),
            icon("scope-cancel", l.text("Cancel", "取消"), "icons/close.svg"),
        ]),
        folder_row(
            app,
            &format!("{stamp}-all"),
            l.text("Entire workspace", "整个工作区"),
            l.text(
                "Include root files and future folders",
                "包括根目录文件和以后新增的目录",
            ),
            folders.all,
        ),
    ];
    out.push(hint(if folders.all {
        localized!(
            l,
            "All {total} folders and root files",
            "全部 {total} 个目录及根目录文件"
        )
    } else if !valid {
        l.text(
            "Select a folder or the entire workspace.",
            "请选择目录或勾选整个工作区。",
        )
        .into()
    } else {
        localized!(
            l,
            "{count}/{total} folders · Subfolders included",
            "已选 {count}/{total} 个目录 · 含子目录"
        )
    }));
    out.push(json!({"type":"separator"}));
    if total == 0 {
        out.push(hint(l.text(
            "No eligible subfolders. Use the entire workspace to index files at the root.",
            "没有可选子目录。勾选整个工作区可索引根目录文件。",
        )));
    }
    if pages > 1 {
        out.push(row(vec![
            icon(
                "scope-prev",
                l.text("Previous folders", "上一页目录"),
                "icons/prev.svg",
            ),
            hint(format!("{} / {pages}", folders.page + 1)),
            icon(
                "scope-next",
                l.text("Next folders", "下一页目录"),
                "icons/next.svg",
            ),
        ]));
    }
    for (n, name) in folders
        .options
        .iter()
        .enumerate()
        .skip(folders.page * Folders::PAGE_SIZE)
        .take(Folders::PAGE_SIZE)
    {
        out.push(folder_row(
            app,
            &format!("{stamp}-{n}"),
            name,
            name,
            folders.chosen[n],
        ));
    }
    out
}

fn follow_button(app: &App) -> Value {
    let lang = app.lang;
    if app.live {
        tool(
            "live",
            lang.text("Stop following", "停止跟随"),
            "icons/follow.svg",
            lang.text(
                "Cursor tracking is on, even when collapsed.",
                "正在跟随光标，收起面板仍会继续。",
            ),
            true,
        )
    } else {
        action(
            "live",
            lang.text("Follow cursor", "跟随光标"),
            "icons/follow.svg",
            lang.text(
                "Keep tracking the cursor until paused, even when collapsed.",
                "持续跟随光标，收起面板后仍会跟随，直到主动停止。",
            ),
        )
    }
}

fn reader_tools(app: &App, tools: &mut Vec<Value>) {
    let l = app.lang;
    tools.push(tool(
        "symbols",
        l.text("Project symbols", "工程符号搜索"),
        "icons/search.svg",
        l.text(
            "Search the index by name, file or pattern.",
            "按名称片段、文件名或正则搜索索引。",
        ),
        app.reader.mode == Some(View::Project),
    ));
    tools.push(tool(
        "outline",
        l.text("File outline", "当前文件大纲"),
        "icons/outline.svg",
        l.text(
            "Browse the active editor, including unsaved edits.",
            "查看当前编辑器的符号，包含未保存的修改。",
        ),
        app.reader.mode == Some(View::Outline),
    ));
}
fn automatic(app: &App) -> Value {
    let l = app.lang;
    tool(
        "auto-preview",
        l.text("Auto preview", "自动预览"),
        "icons/context.svg",
        if app.reader.auto {
            l.text("Pause definition previews.", "停止自动预览定义。")
        } else {
            l.text(
                "Follow the cursor and preview definitions. A locked graph stays in place.",
                "跟随光标预览定义，保留锁定的调用图。",
            )
        },
        app.reader.auto,
    )
}
fn graph_controls(app: &App, out: &mut Vec<Value>) {
    let lang = app.lang;
    let mut tools = Vec::new();
    if app.trail.past.len() > 1 {
        tools.push(icon(
            "back",
            lang.text("Back to previous function", "后退"),
            "icons/back.svg",
        ));
    }
    if !app.trail.future.is_empty() {
        tools.push(icon(
            "forward",
            lang.text("Forward", "前进"),
            "icons/next.svg",
        ));
    }
    let center = app.graph.center.as_ref();
    if app.width >= 630 || center.is_none() && app.width >= 378 {
        let title = if app.show_list {
            lang.text("Call list", "调用列表")
        } else {
            lang.text("Call graph", "调用关系")
        };
        let label = center.map_or_else(
            || title.to_owned(),
            |p| {
                let available =
                    app.width
                        .saturating_sub(if app.trail.past.len() > 1 { 370 } else { 337 });
                if text_units(&p.name) * 8 + 16 < available {
                    p.name.clone()
                } else {
                    title.to_owned()
                }
            },
        );
        tools.push(json!({"type":"text","spans":[{"text":label,"bold":true}]}));
    }
    if center.is_some() {
        for (id, name, glyph, tip, mode) in [
            (
                "incoming",
                direction(app, Direction::In),
                "icons/callers.svg",
                lang.text(
                    "Show only functions that call this function.",
                    "只看哪些函数调用了当前函数。",
                ),
                Some(Direction::In),
            ),
            (
                "both",
                lang.text("Both", "双向"),
                "icons/both.svg",
                lang.text("Show callers and callees.", "同时显示上游和下游。"),
                None,
            ),
            (
                "outgoing",
                direction(app, Direction::Out),
                "icons/callees.svg",
                lang.text(
                    "Show only functions this function calls.",
                    "只看当前函数调用了哪些函数。",
                ),
                Some(Direction::Out),
            ),
        ] {
            tools.push(tool(id, name, glyph, tip, app.focus == mode));
        }
        tools.push(if app.show_list {
            tool(
                "layout",
                lang.text("Graph", "关系图"),
                "icons/graph.svg",
                lang.text("Show connected nodes.", "切换到调用关系图。"),
                true,
            )
        } else {
            action(
                "layout",
                lang.text("List", "列表"),
                "winc:list",
                lang.text("Show source locations in a list.", "查看带源码位置的列表。"),
            )
        });
    }
    tools.push(action(
        "refresh",
        lang.text("Refresh graph", "刷新图"),
        "winc:refresh",
        if app.locked {
            lang.text("Refresh the locked function.", "刷新已锁定的函数。")
        } else {
            lang.text(
                "Read the cursor once without rebuilding the index.",
                "读取一次光标位置，不重建工程索引。",
            )
        },
    ));
    if !app.subscribed {
        tools.push(follow_button(app));
    }
    if center.is_some() {
        tools.push(if app.locked {
            tool(
                "lock",
                lang.text("Unlock", "解除锁定"),
                "icons/unpin.svg",
                lang.text(
                    "Allow the graph to switch functions again.",
                    "允许中心函数随光标切换。",
                ),
                true,
            )
        } else {
            action(
                "lock",
                lang.text("Lock", "锁定"),
                "icons/pin.svg",
                lang.text(
                    "Keep the current function in place while navigating.",
                    "跳转时保留当前中心函数。",
                ),
            )
        });
    }
    reader_tools(app, &mut tools);
    if app.panel == Panel::Graph {
        tools.push(automatic(app));
    }
    if app.panel == Panel::Graph {
        tools.push(action(
            "references",
            lang.text("Find references at cursor", "查找光标符号的引用"),
            "icons/line.svg",
            lang.text(
                "Find definitions, reads and writes of the cursor symbol.",
                "查找光标符号的定义、读取和写入位置。",
            ),
        ));
        tools.push(action(
            "callbacks",
            lang.text("Callback candidates", "回调候选"),
            "icons/function.svg",
            lang.text(
                "Inspect function-pointer assignments and callback registrations.",
                "检查函数指针赋值、回调注册和接口表候选。",
            ),
        ));
    }
    let f = &app.options;
    tools.push(tool(
        "graph-options",
        lang.text("Display, filter and expand", "显示、过滤与展开"),
        "icons/filter.svg",
        "",
        f.active() || f.visible,
    ));
    tools.push(maximize(app, Panel::Graph));
    toolbar(app, tools, out);
    if center.is_some() && app.panel != Panel::Graph {
        analysis_entries(app, out);
    }
    if f.visible {
        let file_toggle = json!({"type":"button","id":"graph-file","icon":"icons/outline.svg",
            "text":if f.hide_center_file {lang.text("Show source file","显示所属文件")} else {lang.text("✓ Show source file","✓ 显示所属文件")},
            "subtle":f.hide_center_file,
            "tooltip":lang.text("Show the center function’s file and line above the graph.", "在图上方显示中心函数的定义文件和行号。")});
        let mut display = vec![];
        if center.is_some() {
            display.push(json!({"type":"button","id":"collapse-all","text":lang.text("Collapse all","全部折叠"),"tooltip":lang.text("Keep the current function and its direct callers and callees.","保留当前函数、直接调用它的函数和它直接调用的函数。")}));
            display.push(json!({"type":"button","id":"expand-all","text":lang.text("Expand all","全部展开"),"tooltip":lang.text("Expand all reachable branches in the current directions and filters.","按当前方向和过滤条件，递归展开当前函数的所有可解析分支。")}));
            if app.width != 0 && app.width < 410 {
                out.push(strip(std::mem::take(&mut display)));
            }
        }
        display.push(file_toggle);
        out.push(strip(display));
        out.push(json!({"type":"input","id":"exclude-names","value":f.exclude,"placeholder":lang.text("Exclude names · log*, trace","排除函数名 · log*, trace")}));
        out.push(json!({
            "type":"input",
            "id":"graph-filter-files",
            "value":f.file_filter,
            "placeholder":lang.text("Only files or folders · app/, motor.c","只看文件或目录 · app/, motor.c"),
            "keys":["enter"],
            "tooltip":lang.text(
                "Filter callers and callees by file path. Use commas for alternatives, then Apply or Enter.",
                "按文件路径筛选调用者和被调用者。多个条件用逗号分隔，按应用或回车生效。"
            )
        }));
        let depth = f.levels + 1;
        let max_depth = if f.max_depth == 0 {
            lang.text("Depth: all", "深度：不限").to_owned()
        } else {
            localized!(lang, "Depth: {}", "深度：{} 层", f.max_depth)
        };
        let controls = vec![
            json!({"type":"button","id":"graph-levels","text":localized!(lang,"Initial {depth}","初始 {depth} 层"),"tooltip":lang.text("Initial depth for a new graph. Expand all goes deeper.","设置新图的初始层数。全部展开可继续深入。")}),
            json!({"type":"button","id":"graph-depth","text":max_depth,"tooltip":lang.text("Limit the maximum graph depth. Click to cycle unlimited, 1, 2, 3, 4, 6 and 8 levels.","限制调用图的最大展开深度。点击循环切换不限、1、2、3、4、6、8 层。")}),
            tool(
                "graph-unique",
                lang.text("Expand each symbol once", "重复分支只展开一次"),
                "icons/both.svg",
                "",
                f.unique,
            ),
            tool(
                "graph-macros",
                lang.text("Hide macros", "隐藏宏"),
                "icons/constant.svg",
                "",
                f.hide_macros,
            ),
            tool(
                "graph-resolved",
                lang.text("Hide unresolved calls", "隐藏未解析调用"),
                "icons/function.svg",
                "",
                f.resolved_only,
            ),
            tool(
                "graph-generated",
                lang.text("Hide generated files", "隐藏生成文件"),
                "icons/constant.svg",
                lang.text(
                    "Hide callers and callees in RTE, *_Cfg and generated files.",
                    "隐藏 RTE、*_Cfg 和生成代码文件中的调用者与被调用者。",
                ),
                f.hide_generated,
            ),
            icon("graph-apply", lang.text("Apply", "应用"), "icons/apply.svg"),
            icon(
                "graph-clear",
                lang.text("Reset filters", "重置过滤"),
                "icons/clear.svg",
            ),
        ];
        toolbar(app, controls, out);
        if center.is_some() {
            let mut export = vec![
                json!({"type":"button","id":"graph-export-mermaid","text":"Mermaid","icon":"winc:export","subtle":true,"tooltip":lang.text("Export the loaded graph as Mermaid to .codescope-callgraph.mmd in the workspace root.","将当前已加载的调用图导出为 Mermaid 文件到工作区根目录的 .codescope-callgraph.mmd。")}),
                json!({"type":"button","id":"graph-export-dot","text":"Graphviz","icon":"winc:export","subtle":true,"tooltip":lang.text("Export the loaded graph as Graphviz DOT to .codescope-callgraph.dot.","将当前已加载的调用图导出为 Graphviz DOT 文件到 .codescope-callgraph.dot。")}),
                json!({"type":"button","id":"graph-export-json","text":"JSON","icon":"winc:export","subtle":true,"tooltip":lang.text("Export the loaded graph, call sites and macro provenance as JSON.","将当前调用图、调用点和宏展开来源导出为 JSON。")}),
            ];
            if app.width != 0 && app.width < 360 {
                out.push(strip(export.drain(..2).collect()));
                out.push(strip(export));
            } else {
                out.push(strip(export));
            }
        }
        if center.is_some() && app.panel == Panel::Graph {
            let mut items = vec![
                json!({"type":"button","id":"call-sites","text":lang.text("Call sites","调用明细")}),
                json!({"type":"button","id":"call-path","text":lang.text("Find path","调用路径")}),
                json!({"type":"button","id":"entry-points","text":lang.text("Entry points","入口追踪")}),
            ];
            if app.width != 0 && app.width < 330 {
                out.push(strip(items.drain(..2).collect()));
            }
            out.push(strip(items));
        }
    }
}

fn reference_button(app: &App, preview: bool) -> Value {
    let l = app.lang;
    let tip = if preview {
        l.text(
            "Find definitions, reads and writes of this symbol.",
            "查找此符号的定义、读取和写入位置。",
        )
    } else {
        l.text(
            "Find definitions, reads and writes at the cursor or selection.",
            "查找光标或所选符号的定义、读取和写入位置。",
        )
    };
    json!({"type":"button","id":if preview {"preview-references"} else {"references"},
        "text":l.text("Read/write","变量读写"),"icon":"icons/line.svg","tooltip":tip})
}

fn analysis_entries(app: &App, out: &mut Vec<Value>) {
    let l = app.lang;
    let entries = vec![
        reference_button(app, false),
        action(
            "callbacks",
            l.text("Callbacks", "回调候选"),
            "icons/function.svg",
            l.text(
                "Inspect function-pointer and callback candidates.",
                "检查函数指针和回调候选。",
            ),
        ),
        json!({"type":"button","id":"call-sites","text":l.text("Call sites","调用明细"),"icon":"icons/callees.svg","tooltip":l.text("Inspect each direct call in source order.","按源码行列查看中心函数的每一处直接调用。")}),
        json!({"type":"button","id":"call-path","text":l.text("Call path","调用路径"),"icon":"icons/next.svg","tooltip":l.text("Find the shortest static call path to a function.","查找到达目标函数的最短静态调用路径。")}),
        json!({"type":"button","id":"entry-points","text":l.text("Entry points","入口追踪"),"icon":"icons/callers.svg","tooltip":l.text("Trace callers back to candidate entry functions.","反向追踪没有上游调用者的候选入口。")}),
    ];
    if app.width == 0
        || app.width
            >= if l == crate::locale::Lang::En {
                470
            } else {
                425
            }
    {
        out.push(strip(entries));
    } else {
        out.push(strip(entries[..2].to_vec()));
        out.push(strip(entries[2..].to_vec()));
    }
}

// Full status and scope are available on hover. Errors, a pending folder
// change and a running scan always stay visible, including without a graph.
fn index_tools(app: &App, items: &mut Vec<Value>) {
    let i = &app.index;
    let l = app.lang;
    if i.root.is_none() || i.waiting {
        return;
    }
    if i.busy() {
        items.push(tool(
            "stop",
            l.text("Stop", "停止索引"),
            "winc:stop",
            l.text(
                "Cancel the scan and keep the previous index.",
                "取消本次扫描，保留上一次索引。",
            ),
            true,
        ));
    } else if !i.authorized {
        items.push(tool(
            "retry",
            if i.denied {
                l.text("Retry access", "重试授权")
            } else {
                l.text("Load index", "读取工程索引")
            },
            "winc:database",
            l.text("Request workspace access.", "申请工作区权限。"),
            true,
        ));
    } else {
        let name = if i.complete || i.failed {
            l.text("Rebuild index", "重建索引")
        } else {
            l.text("Build index", "建立工程索引")
        };
        let status = i.status();
        let tip = localized!(
            l,
            "{status}\nScan the selected folders once.",
            "{status}\n手动扫描选定目录一次。"
        );
        items.push(tool(
            "reindex",
            name,
            "icons/database.svg",
            &tip,
            !i.complete || i.scope_changed() || i.failed,
        ));
        if i.complete {
            items.push(action(
                "sync-index",
                l.text("Update changed files", "增量更新"),
                "icons/sync.svg",
                l.text(
                    "Check dates and sizes and detect new or deleted files.",
                    "核对日期和大小，发现新增或删除的文件。",
                ),
            ));
            items.push(tool(
                "auto-index",
                l.text("Index on save", "保存后更新索引"),
                "icons/apply.svg",
                l.text(
                    "Only saved files while CodeScope runs.",
                    "插件运行期间仅解析刚保存的文件。",
                ),
                i.on_save,
            ));
        }
        let scope = if i.scope.is_empty() {
            i.root
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        } else {
            i.scope.join(l.text(", ", "、"))
        };
        items.push(tool(
            "scope",
            l.text("Folders", "索引范围"),
            "winc:folder",
            &localized!(
                l,
                "{scope}\nChoose folders for the next build.",
                "{scope}\n选择下次建立索引时扫描的一级目录。"
            ),
            i.scope_changed(),
        ));
    }
}

fn index_notice(app: &App, out: &mut Vec<Value>) {
    let i = &app.index;
    let l = app.lang;
    if let Some((done, total)) = i.progress() {
        let fraction = (total > 0).then(|| done as f64 / total as f64);
        let label = match (done * 100).checked_div(total) {
            Some(percent) => {
                let stage = if done == total {
                    l.text("Saving", "正在保存")
                } else {
                    l.text("Indexing", "建立索引")
                };
                localized!(
                    l,
                    "{stage} · {done}/{total} files   {percent}%",
                    "{stage} · {done}/{total} 文件   {percent}%"
                )
            }
            None => i.status(),
        };
        out.push(json!({"type":"progress","kind":"bar","id":"index-progress","value":fraction,"text":label}));
    } else if (!i.complete || i.failed || !i.authorized) && i.issue_detail().is_none() {
        out.push(hint(i.status()));
    }
    let skipped = i.skipped_reasons();
    let needs_action = i.failed
        || i.issue.is_some()
        || i.scope_changed()
        || i.old_index()
        || i.missing_declarations()
        || i.missing_roles()
        || !skipped.is_empty();
    if !needs_action || i.busy() {
        return;
    }
    let mut children = Vec::new();
    let (title, detail) = if let Some(detail) = i.issue_detail() {
        (
            l.text("Index cache needs attention", "索引缓存需要处理")
                .to_owned(),
            detail,
        )
    } else if i.scope_changed() {
        (
            l.text("Folder selection changed", "索引范围已更改").to_owned(),
            l.text(
                "Rebuild to apply the folder changes. The old index is kept until the rebuild succeeds.",
                "重建以应用新的目录范围。重建成功前会保留旧索引。",
            )
            .to_owned(),
        )
    } else if i.old_index() {
        (
            l.text("Older index format detected", "检测到旧版索引")
                .to_owned(),
            l.text(
                "Rebuild once to add function declarations and macro definitions.",
                "重建一次以补全函数声明和宏定义。",
            )
            .to_owned(),
        )
    } else if i.missing_roles() {
        (
            l.text("AUTOSAR labels need a rebuild", "AUTOSAR 标签需要重建")
                .to_owned(),
            l.text(
                "Rebuild once to add task, ISR and Runnable roles and macro expansion provenance.",
                "重建一次以补全任务、中断和 Runnable 角色以及宏展开来源。",
            )
            .to_owned(),
        )
    } else if i.missing_declarations() {
        (
            l.text("Function declarations missing", "缺少函数声明")
                .to_owned(),
            l.text(
                "Rebuild once to switch between declarations and definitions.",
                "重建一次以在函数声明和定义之间切换。",
            )
            .to_owned(),
        )
    } else {
        (
            localized!(l, "{} file(s) skipped", "已跳过 {} 个文件", i.skipped()),
            l.text(
                "Skipped files do not affect the remaining index. See the reasons below.",
                "跳过文件不会影响其余索引。原因如下。",
            )
            .to_owned(),
        )
    };
    children.push(row(vec![json!({"type":"text","spans":[
        {"text":title,"bold":true},
        {"text":"   !","fg":"ansi:yellow","bold":true}
    ]})]));
    children.push(hint(detail));
    if !skipped.is_empty() {
        let reasons = skipped
            .iter()
            .map(|(reason, count)| localized!(l, "{} {}", "{} 个{}", count, reason))
            .collect::<Vec<_>>()
            .join(l.text(" · ", "、"));
        children.push(hint(localized!(l, "Skipped: {}", "跳过原因：{}", reasons)));
    }
    if i.authorized && i.root.is_some() {
        children.push(strip(vec![
            json!({
                "type":"button",
                "id":"index-rebuild",
                "text":if i.complete || i.failed { l.text("Rebuild index","重建索引") } else { l.text("Build index","建立工程索引") },
                "icon":"icons/database.svg",
                "primary":true,
                "tooltip":l.text("Replace the saved index with a fresh scan. The old index is kept if this fails.", "重新扫描并替换已保存的索引。失败时保留旧索引。")
            }),
            json!({
                "type":"button",
                "id":"scope",
                "text":l.text("Folders","索引范围"),
                "icon":"winc:folder",
                "subtle":true
            }),
        ]));
    }
    out.push(json!({
        "type":"box","id":"index-diagnostics","style":"card","gap":6,"children":children
    }));
}

fn is_native(app: &App) -> bool {
    app.inspected_at
        .is_some_and(|(id, ..)| app.docs.get(&id).is_some_and(|d| d.lang != "rust"))
}

fn utilities(app: &App, out: &mut Vec<Value>) {
    let l = app.lang;
    let i = &app.index;
    let mut tools = vec![];
    index_tools(app, &mut tools);
    let auto_index = tools.len();
    tools.push(automatic(app));
    if app.panel == Panel::Details {
        reader_tools(app, &mut tools);
        if !app.subscribed {
            tools.push(follow_button(app));
        }
        tools.push(action(
            "refresh",
            l.text("Refresh", "刷新"),
            "winc:refresh",
            l.text(
                "Read the current cursor position for macros.",
                "读取当前光标处的宏和编译条件。",
            ),
        ));
    }
    if is_native(app) {
        tools.push(tool(
            "branches",
            if app.show_branches {
                l.text("Hide #if", "收起 #if")
            } else {
                l.text("#if branches", "#if 分支")
            },
            "winc:code",
            l.text(
                "Inspect conditional compilation in this file.",
                "查看当前文件的条件编译分支。",
            ),
            app.show_branches,
        ));
        tools.push(tool(
            "defines",
            l.text("Defines", "宏配置"),
            "winc:settings",
            if app.defines.is_empty() {
                l.text(
                    "Set symbols such as BOARD=2 or -UDEBUG.",
                    "设置 BOARD=2 或 -UDEBUG 等条件。",
                )
            } else {
                &app.defines
            },
            !app.defines.is_empty(),
        ));
        if app.editor_colors {
            tools.push(tool(
                "tint",
                if app.tint {
                    l.text("Clear tint", "取消灰显")
                } else {
                    l.text("Dim code", "灰显代码")
                },
                "icons/tint.svg",
                l.text(
                    "Dim inactive lines in the editor.",
                    "在编辑器中灰显无效分支。",
                ),
                app.tint,
            ));
        }
    }
    let n = app.trail.items.len();
    tools.push(tool(
        "history",
        &localized!(l, "History  {n}", "阅读路径  {n}"),
        "winc:history",
        l.text(
            "Show or hide previously visited functions.",
            "查看或收起访问过的函数。",
        ),
        app.show_trail,
    ));
    tools.push(tool(
        "tags",
        &localized!(l, "Bookmarks  {}", "书签  {}", app.project.bookmarks.len()),
        "icons/bookmark.svg",
        l.text(
            "Bookmark the exact cursor position with an optional note. Ctrl+Alt+B toggles a bookmark.",
            "收藏光标所在的行列位置并可添加备注。Ctrl+Alt+B 可快速收藏或移除。",
        ),
        app.show_bookmarks,
    ));
    if app.subscribed {
        let count = app.marks.iter().filter(|s| !s.is_empty()).count();
        tools.push(tool(
            "marks",
            &localized!(l, "Marks  {count}/4", "标记  {count}/4"),
            "winc:tag",
            l.text("Show symbol highlights.", "查看符号高亮。"),
            app.show_marks,
        ));
    }
    if app.subscribed && app.local_mode() && app.graph.center.is_some() {
        tools.push(tool(
            "semantic",
            if app.checking() {
                l.text("Looking up…", "查询中…")
            } else {
                l.text("Check LSP", "查语言服务")
            },
            "winc:server",
            l.text("Query the language server once.", "单次查询语言服务。"),
            app.checking(),
        ));
    }
    tools.push(tool(
        "help",
        if app.show_help {
            l.text("Hide help", "收起说明")
        } else {
            l.text("Help", "操作说明")
        },
        "winc:help",
        l.text("Navigation and index details.", "查看操作和索引说明。"),
        app.show_help,
    ));
    tools.push(maximize(app, Panel::Details));
    let button_extra = if l == crate::locale::Lang::En {
        100
    } else {
        78
    };
    let mut tools_width = tools.len() * 31;
    if app.width >= tools_width + button_extra {
        tools[auto_index]["compact"] = json!(false);
        tools_width += button_extra;
    }
    let (files, skipped) = i.file_counts();
    if i.complete && !i.busy() && !i.failed {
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
        let skip = if skipped > 0 {
            localized!(l, " · {skipped} skipped", " · 跳过 {skipped}")
        } else {
            String::new()
        };
        let stats = localized!(l, "{files} files{skip}", "{files} 文件{skip}");
        let via = if app.graph.inferred.contains(&true) && app.graph.center.is_some() {
            l.text("Index match", "索引推测")
        } else {
            l.text("Index", "索引")
        };
        let stats = format!("{via} · {stats}");
        let available = app.width.saturating_sub(tools_width);
        let room = if available >= 207 {
            available
        } else {
            app.width
        };
        let budget = (room / 8).saturating_sub(text_units(&stats) + 5);
        let label = if budget >= 6 {
            format!("{}  ·  {stats}", fit(&scope, budget))
        } else {
            stats
        };
        if available >= 207 && text_units(&label) * 8 <= available {
            tools.insert(0, hint(label));
        } else {
            out.push(hint(label));
        }
    }
    toolbar(app, tools, out);
}

fn symbol_browser(app: &App, file: bool) -> Vec<Value> {
    use crate::{
        app::FILTERS,
        index::browse::{LIMIT, Matching, PAGE},
        symbols::Kind,
    };
    let l = app.lang;
    let s = &app.reader;
    let f = s.filter();
    let width = if app.width == 0 { 640 } else { app.width };
    let mut out = Vec::new();
    let mut tools = vec![];
    let title = if file {
        l.text("File outline", "文件大纲")
    } else {
        l.text("Project symbols", "工程符号")
    };
    if width >= 315 {
        tools.push(json!({"type":"heading","text":title}));
    } else {
        out.push(json!({"type":"heading","text":title}));
    }
    reader_tools(app, &mut tools);
    tools.push(automatic(app));
    tools.push(icon(
        "symbol-refresh",
        l.text("Read editor", "更新编辑器快照"),
        "winc:refresh",
    ));
    tools.push(icon(
        "symbol-close",
        l.text("Return to graph", "返回调用关系"),
        "icons/close.svg",
    ));
    let mut header = vec![strip(tools)];
    let current = file || f.text.trim().is_empty();
    let doc = app.active.and_then(|a| app.docs.get(&a.0));
    let total = s.results.total;
    if s.due.is_none() && !s.results.error {
        let scope = if current && let Some(doc) = doc {
            let name = doc.path.rsplit(['\\', '/']).next().unwrap_or_default();
            fit(name, (width / 8).saturating_sub(13).max(8))
        } else {
            l.text("Project", "整个工程").to_owned()
        };
        let count = if !file && total > LIMIT {
            format!("{LIMIT} / {total}")
        } else {
            total.to_string()
        };
        let results = if total == 1 {
            l.text("1 result", "1 项").to_owned()
        } else {
            localized!(l, "{count} results", "{count} 项")
        };
        header.push(json!({"type":"text","spans":[
            {"text":scope,"bold":true},
            {"text":format!("   /   {results}"),"fg":"ansi:blue"}
        ]}));
    }
    out.push(section(header));
    candidates(app, &mut out);
    let (effective_kind, body) = f.expression();
    let regex = body.starts_with('?');
    let placeholder = match f.matching {
        Matching::Exact => l.text("Exact name · case sensitive", "输入完整名称，区分大小写"),
        Matching::Prefix => l.text("Starts with · case sensitive", "输入名称开头，区分大小写"),
        Matching::Contains => l.text(
            "Name fragments · ignore case",
            "输入名称片段，空格分词，忽略大小写",
        ),
    };
    let input = json!({"type":"input","id":s.query_id(),"value":f.text,"placeholder":placeholder,"keys":["up","down","escape"]});
    let label = |kind| match kind {
        Kind::Function => l.text("Functions", "函数"),
        Kind::Declaration => l.text("Prototypes", "声明"),
        Kind::Macro => l.text("Macros", "宏"),
        Kind::Type => l.text("Types", "类型"),
        Kind::Variable => l.text("Variables", "变量"),
        Kind::Constant => l.text("Constants", "常量"),
        Kind::File => l.text("Files", "文件"),
    };
    let filters: Vec<_> = FILTERS
        .iter()
        .take(if file { 7 } else { 8 })
        .map(|k| k.map_or(l.text("All kinds", "全部符号"), label))
        .collect();
    let mut controls = vec![
        json!({"type":"select","id":"symbol-filter","compact":true,"icon":"icons/filter.svg","options":filters,"value":FILTERS.iter().position(|k|*k==effective_kind).unwrap_or_default()}),
    ];
    if file {
        controls.push(json!({"type":"select","id":"symbol-sort","compact":true,"options":[l.text("By line","按行号"),l.text("By name","按名称"),l.text("By length","按长度"),l.text("By kind","按分类")],"value":f.sort}));
    }
    let en = l == crate::locale::Lang::En;
    let used = (if file { 175 } else { 105 }) + usize::from(en) * 40;
    let options = [
        l.text("Exact", "精确"),
        l.text("Prefix", "前缀"),
        l.text("Contains", "包含"),
    ];
    let mode_width = if en { 250 } else { 200 };
    let mut room = width.saturating_sub(used);
    let mut lines = vec![input];
    if regex {
        controls.push(hint(l.text("Regex", "正则")));
        room = room.saturating_sub(60);
    } else if room >= mode_width {
        for ((mode, name), (id, tip)) in Matching::ALL.into_iter().zip(options).zip([
            (
                "symbol-exact",
                l.text("Full name, case sensitive", "完整名称，区分大小写"),
            ),
            (
                "symbol-prefix",
                l.text("Starts with, case sensitive", "名称开头，区分大小写"),
            ),
            (
                "symbol-contains",
                l.text("All words, ignore case", "包含所有关键词，忽略大小写"),
            ),
        ]) {
            let active = mode == f.matching;
            controls.push(json!({"type":"button","id":id,"text":if active {format!("✓ {name}")} else {name.to_owned()},"subtle":!active,"tooltip":tip}));
        }
        room -= mode_width;
    } else {
        let picker = json!({"type":"select","compact":true,"id":"symbol-match","options":options,"value":Matching::ALL.iter().position(|&m|m==f.matching).unwrap()});
        if room < (if en { 105 } else { 74 }) {
            lines.push(strip(std::mem::take(&mut controls)));
            room = width;
        }
        controls.push(picker);
        room = room.saturating_sub(if en { 105 } else { 74 });
    }
    let show_refs =
        app.preview.is_none() && room >= if f.text.trim().is_empty() { 260 } else { 116 };
    if show_refs {
        room -= 116;
    }
    if f.text.trim().is_empty()
        && let Some(doc) = doc
    {
        let variables = doc
            .symbols
            .iter()
            .filter(|s| s.kind == Kind::Variable)
            .count();
        for (kind, id, count, glyph) in [
            (
                Kind::Variable,
                "only-variables",
                variables,
                "icons/variable.svg",
            ),
            (
                Kind::Function,
                "only-functions",
                doc.functions.len() + doc.declarations.len(),
                "icons/function.svg",
            ),
            (
                Kind::Macro,
                "only-macros",
                doc.macros.len(),
                "icons/symbol-macro.svg",
            ),
        ] {
            let name = format!("{} {count}", label(kind));
            let needed = text_units(&name) * 8 + 40;
            if count == 0 {
                continue;
            }
            if needed > room {
                break;
            }
            room -= needed;
            let active = f.kind == Some(kind);
            let tip = if active {
                l.text("Show all symbols", "显示全部符号")
            } else if kind == Kind::Function {
                l.text("Definitions and prototypes", "函数定义和声明")
            } else {
                label(kind)
            };
            controls.push(json!({"type":"button","id":id,"text":name,"subtle":!active,"icon":glyph,"tooltip":tip}));
        }
    }
    if show_refs {
        controls.push(reference_button(app, false));
    } else if app.preview.is_none() && room >= 32 {
        let mut refs = reference_button(app, false);
        refs["compact"] = json!(true);
        controls.push(refs);
    }
    lines.push(strip(controls));
    out.push(section(lines));
    if s.auto {
        out.push(hint(l.text("✓ Auto preview is on", "✓ 自动预览已开启")));
    }
    if !file && f.text.trim().is_empty() {
        out.push(hint(l.text(
            "Current file symbols. Type to search all indexed symbols.",
            "显示当前文件符号；输入名称可搜索整个工程。",
        )));
    }
    if !file
        && (!app.index.complete
            || app.index.missing_symbols()
            || app.index.busy()
            || app.index.failed
            || app.index.scope_changed())
    {
        if !app.index.complete {
            out.push(hint(l.text(
                "Open files only. Build an index for project search.",
                "尚未建索引，仅搜索已加载的编辑器。",
            )));
        } else if app.index.missing_symbols() && !app.index.busy() {
            out.push(hint(l.text(
                "Rebuild once to include types, variables and constants.",
                "请重建一次索引，纳入类型、变量和常量。",
            )));
        }
        let mut tools = vec![];
        index_tools(app, &mut tools);
        toolbar(app, tools, &mut out);
        index_notice(app, &mut out);
    }
    if s.due.is_some() {
        out.push(hint(l.text("Searching…", "正在搜索…")));
    } else if s.results.error {
        out.push(hint(l.text(
            "Invalid or too complex pattern. Limit queries to 512 bytes.",
            "表达式无效或过于复杂，查询限 512 字节。",
        )));
    } else if total == 0 {
        out.push(hint(if file && s.file.is_none() {
            l.text(
                "Open a C, C++ or Rust file and refresh.",
                "请打开 C、C++ 或 Rust 文件并刷新。",
            )
        } else if !regex && !body.is_empty() && f.matching == Matching::Exact {
            l.text(
                "No exact match. Check case or choose Prefix or Contains.",
                "没有同名符号。请检查大小写，或切换到「前缀」「包含」。",
            )
        } else {
            l.text("No matching symbols", "没有匹配的符号")
        }));
    } else {
        let mut items = vec![];
        let mut group: Option<Kind> = None;
        for (i, r) in s
            .results
            .rows
            .iter()
            .enumerate()
            .skip(s.page * PAGE)
            .take(PAGE)
        {
            let p = &r.at;
            let icon = match r.kind {
                Kind::Function => "icons/function.svg",
                Kind::Declaration => "winc:code",
                Kind::Type => "icons/symbol-type.svg",
                Kind::Macro => "icons/symbol-macro.svg",
                Kind::Variable => "icons/variable.svg",
                Kind::Constant => "icons/constant.svg",
                Kind::File => "",
            };
            let relative = app
                .index
                .root
                .as_ref()
                .and_then(|root| std::path::Path::new(&p.path).strip_prefix(root).ok())
                .and_then(|s| s.to_str())
                .unwrap_or(&p.path);
            let mut detail = if current {
                if r.lines > 0 {
                    if r.lines == 1 {
                        l.text("1 line", "1 行").to_owned()
                    } else {
                        localized!(l, "{} lines", "{} 行", r.lines)
                    }
                } else {
                    r.ty.clone().unwrap_or_else(|| label(r.kind).to_owned())
                }
            } else {
                fit(
                    relative,
                    (width / 8).saturating_sub(text_units(&p.name) + 10).max(10),
                )
            };
            if current && let Some(doc) = doc {
                let depth = doc.condition_depth(p.line);
                if depth > 0 {
                    detail.push_str(&format!("  ·  #if ×{depth}"));
                }
            }
            let mut item = json!({"id":s.item(i),"text":p.name,"detail":detail,"tooltip":format!("{} · {}\n{}:{}:{}",label(r.kind),p.name,p.path,p.line,p.column).chars().take(480).collect::<String>()});
            if icon.is_empty() {
                item["file"] = json!(p.file());
            } else {
                item["icon"] = json!(icon);
                item["count"] = json!(p.line);
            }
            if file && f.sort == 3 {
                if group != Some(r.kind) {
                    group = Some(r.kind);
                    items.push(json!({"id":format!("group-{:?}",r.kind),"text":label(r.kind),"expanded":true,"items":[]}));
                }
                items.last_mut().unwrap()["items"]
                    .as_array_mut()
                    .unwrap()
                    .push(item);
            } else {
                items.push(item);
            }
        }
        let height = if app.height == 0 { 740 } else { app.height };
        let max_height = if app.preview.is_some() {
            let toolbar = if width < 315 { 255 } else { 215 };
            (height.saturating_sub(toolbar + preview_limit(app))).clamp(96, 720)
        } else {
            height.saturating_sub(232).clamp(160, 900)
        };
        let tree = json!({"type":"tree","id":"symbol-tree","items":items,"selected":s.chosen.map(|i|s.item(i))});
        let legend = if current {
            l.text("Symbol   /   Type or length", "符号   /   类型或长度")
        } else {
            l.text("Symbol   /   File", "符号   /   文件")
        };
        let mut labels = vec![hint(legend)];
        if width >= 235 {
            labels.push(json!({"type":"button","id":"symbol-line","text":l.text("Line","行号"),"disabled":true,"subtle":true}));
        }
        // Leave only complete 24 px rows at the bottom of the default Winc font size.
        let max_height = max_height / 24 * 24;
        let list =
            json!({"type":"box","id":"symbol-rows","maxHeight":max_height,"children":[tree]});
        out.push(json!({"type":"box","style":"surface","gap":6,"children":[strip(labels),list]}));
        let pages = s.results.rows.len().div_ceil(PAGE);
        if pages > 1 {
            let mut prev = icon(
                "symbol-prev",
                l.text("Previous page", "上一页"),
                "icons/prev.svg",
            );
            let mut next = icon(
                "symbol-next",
                l.text("Next page", "下一页"),
                "icons/next.svg",
            );
            prev["disabled"] = json!(s.page == 0);
            next["disabled"] = json!(s.page + 1 >= pages);
            out.push(strip(vec![
                prev,
                hint(format!("{} / {pages}", s.page + 1)),
                next,
            ]));
        }
        if s.results.total > LIMIT && !file {
            out.push(hint(l.text(
                "Showing the first 500 matches. Refine your search.",
                "仅列出前 500 项，可继续输入以缩小范围。",
            )));
        }
        if app.preview.is_none() {
            out.push(hint(if width < 320 {
                l.text("↑ ↓ Preview · Enter Open", "↑ ↓ 预览 · 回车打开")
            } else {
                l.text(
                    "↑ ↓ Preview   ·   Enter Open   ·   Esc Back",
                    "↑ ↓ 预览   ·   回车打开   ·   Esc 返回",
                )
            }));
        }
    }
    if app.preview.is_some() || s.ambiguous.is_some() {
        preview(app, &mut out);
    }
    if let Some(center) = &app.graph.center
        && (app.locked
            || s.chosen
                .and_then(|i| s.results.rows.get(i))
                .is_some_and(|r| r.kind == Kind::Function && r.at.same(center)))
    {
        out.push(json!({"type":"separator"}));
        let title = if app.locked {
            l.text("Locked", "已锁定")
        } else {
            l.text("Call graph", "调用关系")
        };
        out.push(hint(format!("{title}  ·  {}", center.name)));
        let room = if app.preview.is_none() {
            app.height.saturating_sub(400).clamp(240, 600)
        } else {
            240
        };
        graph_content(app, &mut out, Some(room as i32));
    }
    out
}

fn active_summary(app: &App) -> Option<String> {
    let l = app.lang;
    let mut on = Vec::new();
    if app.live {
        on.push(l.text("Follow cursor", "跟随光标"));
    }
    if app.reader.auto {
        on.push(l.text("Auto preview", "自动预览"));
    }
    if app.locked {
        on.push(l.text("Locked", "已锁定"));
    }
    if let Some(dir) = app.focus {
        on.push(direction(app, dir));
    }
    if app.show_list {
        on.push(l.text("List", "列表"));
    }
    if app.options.active() {
        on.push(l.text("Call filters", "调用过滤"));
    }
    if app.profiles.linked {
        on.push(l.text("#if linked", "条件联动"));
    }
    if app.index.on_save {
        on.push(l.text("Index on save", "保存后更新"));
    }
    if app.show_branches {
        on.push(l.text("#if branches", "#if 分支"));
    }
    if app.tint {
        on.push(l.text("Dim code", "灰显代码"));
    }
    if app.show_help {
        on.push(l.text("Help", "操作说明"));
    }
    if app.show_trail {
        on.push(l.text("History", "阅读路径"));
    }
    if app.show_marks {
        on.push(l.text("Marks", "标记"));
    }
    if app.show_bookmarks {
        on.push(l.text("Bookmarks", "书签"));
    }
    if on.is_empty() {
        None
    } else {
        Some(localized!(l, "✓ On: {}", "✓ 已开启：{}", on.join(" · ")))
    }
}

fn candidates(app: &App, out: &mut Vec<Value>) {
    let Some(pick) = &app.candidates else { return };
    let l = app.lang;
    let total = pick.targets.len();
    let limit = total.min(100);
    let items: Vec<Value> = pick
        .targets
        .iter()
        .take(limit)
        .enumerate()
        .map(|(i, p)| {
            let relative = app
                .index
                .root
                .as_ref()
                .and_then(|root| std::path::Path::new(&p.path).strip_prefix(root).ok())
                .and_then(|path| path.to_str())
                .unwrap_or(&p.path);
            json!({
                "id": i.to_string(),
                "text": format!("{}  ·  L{}:{}", p.name, p.line, p.column),
                "detail": relative,
                "tooltip": format!("{}:{}:{}", p.path, p.line, p.column)
            })
        })
        .collect();
    let mut children = vec![
        strip(vec![
            json!({"type":"text","spans":[
                {"text":pick.title,"bold":true},
                {"text":format!("  ·  {total}"),"dim":true}
            ]}),
            icon(
                "candidate-close",
                l.text("Close candidates", "关闭候选"),
                "icons/close.svg",
            ),
        ]),
        hint(l.text(
            "Select a candidate to jump. This list stays in the panel instead of the top picker.",
            "在下方候选中选择要跳转的位置，不再使用窗口顶部选择器。",
        )),
        json!({"type":"box","style":"flush","maxHeight":260,"children":[
            {"type":"tree","id":"candidate-tree","items":items}
        ]}),
    ];
    if total > limit {
        children.push(hint(localized!(
            l,
            "Showing the first {limit} of {total} candidates. Refine the expression with explicit types.",
            "显示前 {limit}/{total} 个候选，可用显式类型缩小范围。"
        )));
    }
    out.push(json!({
        "type":"box", "id":"candidate-card", "style":"card", "selected":true,
        "gap":6, "children":children
    }));
}

pub fn render(app: &App) -> Vec<Value> {
    if let Some(folders) = &app.folders {
        return folder_picker(app, folders);
    }
    if !app.research.title.is_empty() {
        let mut out = vec![];
        candidates(app, &mut out);
        out.extend(report(app));
        return out;
    }
    if let Some(file) = app.reader.mode {
        return symbol_browser(app, file == View::Outline);
    }
    let mut out = vec![];
    let graph = app.panel != Panel::Details;
    let details = app.panel != Panel::Graph;
    if graph {
        graph_controls(app, &mut out);
        if app.profiles.linked {
            let l = app.lang;
            let state = if app.profiles.due.is_some() {
                l.text("Checking conditions…", "正在检查条件…")
            } else if app.profiles.unknown {
                l.text("Unknown branches kept", "已保留不确定分支")
            } else {
                l.text("Conditional calls", "按条件过滤调用")
            };
            out.push(hint(format!(
                "{} · {}",
                ["A", "B", "C"][app.profiles.selected],
                state
            )));
        }
        out.push(json!({"type":"separator"}));
    }
    if app.panel == Panel::Graph && app.reader.auto {
        out.push(hint(
            app.lang.text("✓ Auto preview is on", "✓ 自动预览已开启"),
        ));
    }
    if app.panel != Panel::Graph
        && let Some(summary) = active_summary(app)
    {
        out.push(hint(summary));
    }
    candidates(app, &mut out);
    // Winc reports the content column after page padding. Each compact row
    // is 28 px plus 12 px spacing. The separator takes another 1 + 12 px.
    let viewport = (app.panel == Panel::Graph).then(|| {
        let height = if app.height == 0 { 720 } else { app.height };
        let mut used = (out.len() - 1) * 40 + 13;
        if app.chooser.is_some() {
            used += 232;
        }
        if app.loading || app.graph.clipped {
            used += 40;
        }
        if app.graph.expanding.is_some() {
            used += 40;
        }
        if app.graph_preview && app.reader.ambiguous.is_some() {
            used += 166;
        }
        if app.graph_preview && app.preview.is_some() {
            used += preview_limit(app) + 12;
        }
        height.saturating_sub(used) as i32
    });
    let setup = !app.index.complete
        || app.index.busy()
        || app.index.failed
        || app.index.scope_changed()
        || app.index.old_index()
        || app.index.missing_declarations()
        || app.index.missing_roles();
    if details && setup {
        utilities(app, &mut out);
        index_notice(app, &mut out);
    }
    if graph {
        if app.panel == Panel::Graph && app.graph_preview {
            preview(app, &mut out);
        }
        graph_content(app, &mut out, viewport);
    }
    if details {
        if !setup {
            if graph {
                out.push(json!({"type":"separator"}));
            }
            utilities(app, &mut out);
        }
        preview(app, &mut out);
        preprocessor(app, &mut out);
        detail_content(app, &mut out, setup);
    }
    out
}

fn graph_content(app: &App, out: &mut Vec<Value>, viewport: Option<i32>) {
    if let Some(place) = &app.graph.center {
        let viewport = if app.options.hide_center_file {
            viewport
        } else {
            let width = if app.width == 0 { 640 } else { app.width };
            let label = app.lang.text("Defined in", "定义文件");
            let line = format!("  ·  L{}", place.line);
            let budget = (width / 8).saturating_sub(text_units(&line) + 2);
            let show_label = budget >= text_units(label) + 16;
            let prefix = if show_label {
                format!("{label}   ")
            } else {
                String::new()
            };
            let file = fit(
                place.file(),
                budget.saturating_sub(text_units(&prefix)).max(7),
            );
            let target = format!("loc-{}-root", app.epoch);
            out.push(json!({"type":"text","id":"center-file","tooltip":format!("{}:{}",place.path,place.line),
                "spans":[{"text":prefix,"dim":true},
                    {"text":file,"bold":true,"fg":"ansi:cyan","link":target},
                    {"text":line,"bold":true,"link":target}]}));
            viewport.map(|h| h - 32)
        };
        if app.graph.expanding.is_some() {
            out.push(hint(app.lang.text("Expanding…", "正在展开…")));
        }
        if app.show_list {
            let title = fit(&place.name, (app.width.saturating_sub(48) / 8).max(8));
            let header = vec![
                json!({"type":"link","text":title,"id":format!("go-{}-root",app.epoch)}),
                peek_button(app, None, &format!("{}-root", app.epoch), place),
            ];
            out.push(strip(header));
            let mut items = vec![];
            for dir in BOTH {
                if app.focus.is_some_and(|d| d != dir) {
                    continue;
                }
                let idx = dir.slot();
                let roots = &app.graph.roots[idx];
                items.push(hint(heading(app, dir, roots.len())));
                if roots.is_empty() {
                    items.push(hint(empty(app, dir)));
                }
                branches(app, roots, &mut items);
            }
            let max_height = viewport.map_or(520, |h| (h - 40).max(128));
            out.push(json!({"type":"box","id":"calls","style":"flush","gap":3,"maxHeight":max_height,"children":items}));
        } else {
            out.push(crate::diagram::render(app, place, viewport));
        }
        if let Some((i, site)) = app.chooser {
            let b = &app.graph.nodes[i];
            let choices = if site { &b.sites } else { &b.alternatives };
            let title = if site {
                app.lang.text("Choose a call site", "选择调用位置")
            } else {
                app.lang
                    .text("Choose a definition", "有多个同名定义，请选择文件")
            };
            let mut items = vec![row(vec![
                hint(format!("{title} · {}", b.hit.place.name)),
                icon("dismiss", app.lang.text("Close", "关闭"), "icons/close.svg"),
            ])];
            for (n, p) in choices.iter().enumerate().take(80) {
                let label = app
                    .index
                    .root
                    .as_ref()
                    .and_then(|root| std::path::Path::new(&p.path).strip_prefix(root).ok())
                    .and_then(|s| s.to_str())
                    .unwrap_or(&p.path);
                items.push(json!({"type":"link","id":format!("choose-{}-{n}",app.epoch),"text":format!("{}:{}  ·  {label}",p.line,p.column)}));
            }
            if choices.len() > 80 {
                items.push(hint(
                    app.lang
                        .text("Showing the first 80 matches", "显示前 80 处"),
                ));
            }
            out.push(
                json!({"type":"box","style":"flush","maxHeight":220,"gap":4,"children":items}),
            );
        }
        if app.loading {
            out.push(json!({"type":"progress","kind":"spinner","text":app.lang.text("Looking up calls…", "正在查询调用关系")}));
        } else {
            let [left, right] = &app.graph.source;
            let origin = if let Some(dir) = app.focus {
                app.graph.source[dir.slot()].clone()
            } else if left == right {
                left.to_owned()
            } else {
                localized!(
                    app.lang,
                    "Callers {left}  ·  Callees {right}",
                    "上游 {left}  ·  下游 {right}"
                )
            };
            // Keep a short, honest provenance on the graph. An unusual mix
            // (e.g. one empty language-server direction) deserves a full line.
            if app.panel != Panel::Graph
                && !origin.is_empty()
                && (app.show_help
                    || left != right
                    || !app.index.complete
                    || origin
                        != app
                            .lang
                            .text("Index match · By name", "索引推测 · 按函数名匹配"))
            {
                out.push(hint(origin));
            }
        }
        if app.show_help && app.panel != Panel::Graph {
            if app.compat_040 {
                out.push(hint(app.lang.text("Winc 0.4.0 opens files in the current process. If the connection fails, check the location and preview.", "Winc 0.4.0 兼容跳转 · 使用当前 Winc 进程打开工作区文件，连接失败时显示位置和预览。")));
            }
            if app.subscribed && app.local_mode() {
                out.push(hint(app.lang.text("C/C++ uses local data. Check LSP runs once. Refresh graph returns to local results.", "C/C++ 默认只查本地。点「查语言服务」可单次核对，点「刷新图」回到本地。")));
            }
            out.push(hint(app.lang.text("Arrows point from caller to callee. Click a name to open its definition, a line for the call site or the eye for a preview. Use + and − to expand or collapse. Lock keeps the graph in place.", "箭头由发起调用的函数指向目标。点函数名看定义，点下方行号看调用位置，点眼睛预览。加减号只展开或收起。锁定后跳转会保留原图。")));
            out.push(icon(
                "follow",
                if app.follow_call {
                    app.lang
                        .text("Follow enclosing function", "改为跟随所在函数")
                } else {
                    app.lang.text("Follow called function", "改为跟随调用名称")
                },
                "icons/follow.svg",
            ));
            if app.graph.inferred.contains(&true) {
                out.push(hint(
                    app.lang.text("Local results prefer unsaved text. Select a file for ambiguous definitions. Unresolved names lead to call sites. Build flags, function pointers and macros can affect results.", "离线分析优先使用未保存内容。多处定义可选文件，缺少定义时跳到调用点。条件编译、函数指针和复杂宏可能影响结果。"),
                ));
            }
        }
        if app.graph.clipped {
            out.push(hint(app.lang.text(
                "More results available. Open a function to explore it.",
                "结果已截断。打开目标函数可继续探索。",
            )));
        }
    } else if app.preview.is_none()
        && app.reader.ambiguous.is_none()
        && (app.panel == Panel::Graph || app.inspector.is_none() && !app.show_branches)
    {
        let msg = match app.active {
            Some((id, _, _)) if app.docs.contains_key(&id) => {
                app.lang.text("Choose a function body or a macro name in the editor.", "请在编辑器中选中函数体内的位置或宏名。")
            }
            _ => {
                app.lang.text("Open a workspace folder and a local Rust, C or C++ file up to 2 MiB.", "请在 Winc 中打开工程文件夹，再打开 Rust、C 或 C++ 文件。支持 2 MiB 以内的本地源码。")
            }
        };
        out.push(json!({
            "type":"box","id":"empty-graph","style":"card","gap":6,"children":[
                json!({"type":"heading","text":app.lang.text("Select a function or macro", "从一个函数开始")}),
                hint(msg),
                hint(app.lang.text(
                    "Ctrl+Alt+G or Ctrl+F9 opens this panel. Ctrl+Alt+D jumps to a definition. Ctrl+Alt+B toggles a cursor bookmark.",
                    "Ctrl+Alt+G 或 Ctrl+F9 打开面板，Ctrl+Alt+D 跳转定义，Ctrl+Alt+B 收藏或移除光标处书签。"
                ))
            ]
        }));
    }
}

fn detail_content(app: &App, out: &mut Vec<Value>, needs_setup: bool) {
    if app.show_help {
        out.push(hint(app.lang.text("Exact names are case sensitive. Try Contains for motor init, or use Init(, #macro, @type, $var or ?^Read. Use ↑ ↓ and Enter in the search box. File outline follows edits while open. Auto preview follows the cursor without moving a locked graph.","工程符号默认精确匹配并区分大小写。选「包含」可搜 motor init。也可用 Init(、#宏、@类型、$变量 或 ?^Read。搜索框内用上下键预览，按回车打开。文件大纲跟随当前编辑器，自动预览保留已锁定的调用图。")));
    }
    if app.show_help && is_native(app) {
        let l = app.lang;
        out.push(section(vec![
            json!({"type":"heading", "text":l.text("Inspect a macro","查看宏与条件编译")}),
            hint(l.text("1. Include the header folder in the index. Place the cursor on a macro name at its use site and refresh.",
                "1. 将头文件所在目录加入索引。把光标放在宏调用处的名称上，再点击刷新。")),
            hint(l.text("2. Read the definition and expansion. Select the eye to compare duplicate names. Click a path or press Ctrl+Alt+D to jump.",
                "2. 对照定义和展开预览。同名时点眼睛逐个比较，点路径或按 Ctrl+Alt+D 跳转。")),
            hint(l.text("3. Open Defines and enter BOARD=2; -UDEBUG. In #if branches, ✓ means active, − inactive and ? unknown.",
                "3. 在宏配置里输入 BOARD=2; -UDEBUG。打开 #if 分支，✓ 表示有效，− 表示无效，? 表示条件未知。")),
            hint(l.text("Select A, B or C and link the graph to hide inactive calls. Verify with your compiler.",
                "选择 A、B 或 C 配置并联动调用图，可隐藏无效调用。最终结果请以编译器为准。"))
        ]));
    }
    if app.show_help && !needs_setup {
        out.push(hint(app.index.status()));
    }
    if app.show_help
        && let Some(path) = &app.index.root
    {
        out.push(hint(app.lang.text("Use Ctrl+Alt+D in C/C++ to switch between declaration and definition. Rebuild the index after source changes.", "在 C/C++ 中按 Ctrl+Alt+D 切换函数声明与定义。源码变动后按需重建索引。")));
        out.push(hint(localized!(
            app.lang,
            "Workspace {}",
            "索引根目录 {}",
            path.display()
        )));
        out.push(hint(
            app.lang.text("Only the main workspace is indexed. Unreadable files, non-UTF-8 files and files over 2 MiB are skipped.", "仅扫描主工作区。超过 2 MiB、非 UTF-8 或无法读取的文件会跳过。"),
        ));
    }
    if app.panel == Panel::Details
        && !app.show_trail
        && app.inspector.is_none()
        && app.preview.is_none()
        && app.reader.ambiguous.is_none()
        && !app.show_branches
        && !app.show_help
        && !app.show_marks
        && !app.show_bookmarks
    {
        out.push(hint(app.lang.text(
            "Open History or refresh on a macro name to inspect it here.",
            "点击时钟查看阅读路径，或将光标放在宏名上并点击刷新。",
        )));
    }
    if app.show_trail {
        let mut tools = vec![json!({"type":"text","spans":[
            {"text":app.lang.text("History","阅读路径"),"bold":true},
            {"text":localized!(app.lang,"   {}","   {}",app.trail.items.len()),"dim":true}
        ]})];
        if !app.trail.items.is_empty() {
            tools.push(icon(
                "reset",
                app.lang.text("Clear history", "清空历史"),
                "winc:delete",
            ));
        }
        out.push(row(tools));
        if app.project.failed {
            out.push(hint(app.lang.text(
                "Cannot read or save project preferences.",
                "无法读取或保存本工程的配置。",
            )));
        }
        if !app.trail.items.is_empty() {
            out.push(json!({"type":"tree","id":"trail","items":trail(app,None,0),
                "selected":app.trail.current.map(|i|i.to_string())}));
        }
    }
    if app.show_bookmarks {
        out.push(bookmarks_panel(app));
    }
    if app.show_marks && app.subscribed {
        let mut marks = vec![row(vec![
            icon(
                "mark",
                app.lang.text("Mark symbol", "标记光标处"),
                "winc:add",
            ),
            icon(
                "clear",
                app.lang.text("Clear marks", "清空标记"),
                "winc:clean",
            ),
        ])];
        for (i, word) in app.marks.iter().enumerate() {
            if !word.is_empty() {
                marks.push(
                    json!({"type":"button","id":format!("remove{i}"),"style":"chip","dismiss":true,
                "text":format!("{}   {word}",i+1),"tooltip":app.lang.text("Remove this mark", "点击取消此标记")}),
                );
            }
        }
        marks.push(hint(app.lang.text(
            "Ctrl+Alt+M  ·  Up to four highlights in theme colors",
            "Ctrl+Alt+M  ·  最多 4 个同名高亮，颜色跟随主题",
        )));
        out.push(section(marks));
    }
}

fn relative_location(app: &App, place: &Place) -> String {
    let path = app
        .index
        .root
        .as_ref()
        .and_then(|root| std::path::Path::new(&place.path).strip_prefix(root).ok())
        .and_then(|path| path.to_str())
        .unwrap_or_else(|| place.file());
    format!(
        "{}  L{}:{}",
        path.replace('\\', "/"),
        place.line,
        place.column
    )
}

fn bookmark_line(app: &App, place: &Place) -> Option<String> {
    by_path(&app.docs, &place.path).and_then(|doc| {
        (place.line > 0 && place.line <= doc.lines.len())
            .then(|| doc.line(place.line).trim().to_owned())
            .filter(|line| !line.is_empty())
    })
}

fn bookmark_is_stale(app: &App, bookmark: &crate::app::Bookmark) -> bool {
    let Some(doc) = by_path(&app.docs, &bookmark.place.path) else {
        return false;
    };
    if bookmark.place.line == 0 || bookmark.place.line > doc.lines.len() {
        return true;
    }
    if bookmark.anchor.is_empty() {
        return false;
    }
    let current: String = doc
        .line(bookmark.place.line)
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(240)
        .collect();
    current != bookmark.anchor
}

fn bookmarks_panel(app: &App) -> Value {
    let l = app.lang;
    let width = if app.width == 0 { 640 } else { app.width };
    // Card padding, page inset and the compact edit/delete icons.
    let units = (width.saturating_sub(92) / 8).max(16);
    let count = app.project.bookmarks.len();
    let target = app.bookmark_target.as_ref();
    let existing = target.and_then(|t| app.project.bookmarks.iter().position(|b| b.place.same(t)));
    let busy = app.bookmark_busy();
    let mut children = Vec::new();

    let mut header = vec![json!({"type":"text","spans":[
        {"text":l.text("Bookmarks","书签"),"bold":true},
        {"text":format!("   {count}"),"fg":"ansi:cyan","bold":true}
    ]})];
    header.push(icon(
        "bookmark-refresh",
        l.text("Read current cursor", "重新读取当前光标"),
        "winc:refresh",
    ));
    header.push(icon(
        "bookmark-export",
        l.text("Export bookmarks", "导出书签"),
        "winc:export",
    ));
    header.push(icon(
        "bookmark-import",
        l.text("Import bookmarks", "导入书签"),
        "winc:upload",
    ));
    if count > 0 {
        header.push(icon(
            "clear-bookmarks",
            l.text("Clear bookmarks", "清空全部书签"),
            "winc:delete",
        ));
    }
    children.push(row(header));
    children.push(json!({
        "type":"input",
        "id":"bookmark-search",
        "value":app.bookmark_query,
        "placeholder":l.text("Filter symbol, note or file…", "筛选符号、备注或文件…"),
        "keys":["escape"]
    }));

    let mut current = vec![];
    let mut current_header = vec![json!({"type":"text","spans":[
        {"text":l.text("CURSOR TARGET","当前光标"),"dim":true,"bold":true}
    ]})];
    if busy {
        current_header.push(hint(l.text("Reading…", "读取中…")));
    } else if existing.is_some() {
        current_header.push(json!({"type":"text","spans":[
            {"text":l.text("Bookmarked","已收藏"),"fg":"ansi:green","bold":true}
        ]}));
    }
    current.push(row(current_header));
    if let Some(place) = target {
        let location = fit(&relative_location(app, place), units.max(10));
        let name = fit(
            &place.name,
            units.saturating_sub(text_units(&location) + 3).max(8),
        );
        current.push(json!({"type":"text","spans":[
            {"text":name,"bold":true,"fg":"ansi:cyan"},
            {"text":format!("   {}", location),"dim":true}
        ]}));
        if let Some(line) = bookmark_line(app, place) {
            current.push(json!({"type":"text","mono":true,"muted":true,"text":fit(&line, units)}));
        }
    } else if !busy {
        current.push(hint(l.text(
            "Open a source file and place the cursor on a line.",
            "打开源码文件并将光标放到目标位置。",
        )));
    }
    current.push(json!({
        "type":"input",
        "id":"bookmark-note",
        "value":app.bookmark_draft,
        "placeholder":if existing.is_some() {
            l.text("Note for this bookmark (optional)", "这个书签的备注（可选）")
        } else {
            l.text("Add a note for this location (optional)", "为这个位置添加备注（可选）")
        },
        "keys":["enter"]
    }));
    let mut actions = vec![json!({
        "type":"button",
        "id":"bookmark-save",
        "text":if existing.is_some() {
            l.text("Update bookmark", "更新书签")
        } else {
            l.text("Bookmark cursor", "收藏光标位置")
        },
        "icon":"icons/bookmark.svg",
        "primary":true,
        "tooltip":l.text(
            "Save the exact cursor line and column with this note. Ctrl+Alt+B toggles a bookmark at the cursor.",
            "按当前光标所在行列保存书签和备注。Ctrl+Alt+B 可快速收藏或移除光标处书签。"
        )
    })];
    if existing.is_some() {
        actions.push(json!({
            "type":"button",
            "id":"bookmark-remove",
            "text":l.text("Remove","移除"),
            "icon":"winc:delete",
            "subtle":true,
            "tooltip":l.text(
                "Remove the bookmark at the current cursor.",
                "移除当前光标位置的书签。"
            )
        }));
    }
    current.push(strip(actions));
    children.push(json!({
        "type":"box","style":"surface","gap":5,"children":current
    }));

    if app.project.bookmarks.is_empty() {
        children.push(hint(l.text(
            "No bookmarks yet. Place the cursor on a source line and choose Bookmark cursor.",
            "还没有书签。把光标放到源码行上，再点「收藏光标位置」。",
        )));
    } else {
        let query = app.bookmark_query.trim().to_lowercase();
        let mut groups: std::collections::BTreeMap<String, Vec<usize>> =
            std::collections::BTreeMap::new();
        for (i, bookmark) in app.project.bookmarks.iter().enumerate() {
            if !query.is_empty() {
                let haystack = format!(
                    "{} {} {}",
                    bookmark.place.name,
                    bookmark.note,
                    relative_location(app, &bookmark.place)
                )
                .to_lowercase();
                if !query.split_whitespace().all(|term| haystack.contains(term)) {
                    continue;
                }
            }
            let file = relative_location(app, &bookmark.place)
                .split("  L")
                .next()
                .unwrap_or_default()
                .to_owned();
            groups.entry(file).or_default().push(i);
        }
        if groups.is_empty() {
            children.push(hint(l.text(
                "No bookmarks match this filter.",
                "没有匹配当前筛选条件的书签。",
            )));
        }
        for (file, indices) in groups {
            children.push(json!({"type":"text","spans":[
                {"text":fit(&file, units.max(10)),"bold":true},
                {"text":format!("   {}", indices.len()),"dim":true}
            ]}));
            let mut list = Vec::new();
            for i in indices {
                let bookmark = &app.project.bookmarks[i];
                let place = &bookmark.place;
                let is_target = target.is_some_and(|t| t.same(place));
                let location = fit(&relative_location(app, place), units.max(10));
                let name = fit(&place.name, units.max(10));
                let open = format!("bookmark-open-{i}");
                let edit = format!("bookmark-edit-{i}");
                let delete = format!("bookmark-delete-{i}");
                let mut spans = vec![json!({
                    "text":name,"bold":true,"fg":"ansi:cyan","link":open
                })];
                if is_target {
                    spans.push(json!({
                        "text":l.text("   Current","   当前"),"fg":"ansi:green","bold":true
                    }));
                } else if bookmark.moved {
                    spans.push(json!({
                        "text":l.text("   Moved","   已重定位"),"fg":"ansi:yellow","bold":true
                    }));
                } else if bookmark_is_stale(app, bookmark) {
                    spans.push(json!({
                        "text":l.text("   Changed","   行已变化"),"fg":"ansi:yellow","bold":true
                    }));
                }
                let mut card = vec![row(vec![
                    json!({"type":"text","spans":spans}),
                    icon(&open, l.text("Open location", "打开位置"), "winc:open"),
                    icon(&edit, l.text("Edit note", "编辑备注"), "winc:edit"),
                    icon(
                        &delete,
                        l.text("Delete bookmark", "删除书签"),
                        "winc:delete",
                    ),
                ])];
                card.push(json!({"type":"text","spans":[
                    {"text":location,"dim":true}
                ]}));
                if let Some(line) = bookmark_line(app, place) {
                    card.push(json!({
                        "type":"text","mono":true,"muted":true,"text":fit(&line, units)
                    }));
                }
                if app.bookmark_edit == Some(i) {
                    card.push(json!({
                        "type":"input",
                        "id":"bookmark-edit-text",
                        "value":app.bookmark_edit_draft,
                        "placeholder":l.text("Write a note for this bookmark…", "给这个书签写一条备注…"),
                        "keys":["enter"]
                    }));
                    card.push(strip(vec![
                        json!({
                            "type":"button","id":"bookmark-edit-save",
                            "text":l.text("Save note","保存备注"),
                            "icon":"winc:save","primary":true
                        }),
                        json!({
                            "type":"button","id":"bookmark-edit-cancel",
                            "text":l.text("Cancel","取消"),"subtle":true
                        }),
                    ]));
                } else if bookmark.note.is_empty() {
                    card.push(json!({"type":"text","spans":[{
                        "text":l.text("+ Add a note…","+ 添加备注…"),
                        "dim":true,"italic":true,"link":edit
                    }]}));
                } else {
                    card.push(json!({"type":"text","spans":[
                        {"text":l.text("NOTE  ","备注  "),"dim":true,"bold":true},
                        {
                            "text":fit(&bookmark.note, units.saturating_sub(6).max(8)),
                            "italic":true,
                            "link":edit
                        }
                    ]}));
                }
                list.push(json!({
                    "type":"box",
                    "style":if is_target { "card" } else { "surface" },
                    "selected":is_target,
                    "gap":3,
                    "children":card
                }));
            }
            children.push(json!({"type":"box","gap":5,"children":list}));
        }
    }
    children.push(hint(l.text(
        "Ctrl+Alt+B  ·  Bookmark or remove at the cursor. Anchors follow nearby edits; notes stay with this workspace.",
        "Ctrl+Alt+B  ·  收藏或移除光标处书签。源码编辑后会按上下文重定位；备注随当前工作区保存。",
    )));
    json!({
        "type":"box","id":"bookmarks-panel","style":"card","gap":8,"children":children
    })
}

fn preview_limit(app: &App) -> usize {
    let available = if app.height == 0 { 720 } else { app.height };
    let limit = (available * 9 / 20).clamp(246, 478);
    let lines = app
        .preview
        .as_ref()
        .map_or(0, |v| v.snippet.lines().count());
    limit.min(172 + lines * 24)
}

fn kind_label(l: crate::locale::Lang, kind: &str) -> &'static str {
    match kind {
        "function" => l.text("Function", "函数"),
        "declaration" => l.text("Prototype", "函数声明"),
        "macro" => l.text("Macro", "宏"),
        "type" => l.text("Type", "类型"),
        "variable" => l.text("Global variable", "全局变量"),
        "constant" => l.text("Constant", "常量"),
        "member" => l.text("Member", "成员"),
        "local" => l.text("Local variable", "局部变量"),
        "file" => l.text("File", "文件"),
        _ => l.text("Symbol", "符号"),
    }
}

fn preview(app: &App, out: &mut Vec<Value>) {
    if let Some(choices) = &app.reader.ambiguous {
        let l = app.lang;
        let width = if app.width == 0 { 640 } else { app.width };
        let n = choices.targets.len();
        let title = fit(&choices.name, (width / 9).saturating_sub(16).max(8));
        let mut header = vec![json!({"type":"text","spans":[{"text":title,"bold":true},
            {"text":localized!(l,"   {n} matches","   {n} 处候选"),"fg":"ansi:cyan"}]})];
        if app.preview.is_none() {
            header.push(icon(
                "close",
                l.text("Dismiss", "关闭候选"),
                "icons/close.svg",
            ));
        }
        let items:Vec<_>=choices.targets.iter().take(crate::index::browse::PAGE).enumerate().map(|(i,(p,_))|{
            let relative=app.index.root.as_ref().and_then(|root|std::path::Path::new(&p.path).strip_prefix(root).ok()).and_then(|s|s.to_str()).unwrap_or(&p.path);
            json!({"id":format!("{}-{i}",choices.stamp),"text":fit(relative,(width/8).saturating_sub(13).max(10)),"detail":format!("L{}:{}",p.line,p.column),
                "tooltip":format!("{}:{}:{}",p.path,p.line,p.column),"file":p.file()})
        }).collect();
        let mut card = vec![
            strip(header),
            hint(l.text(
                "Choose a file to preview without jumping.",
                "点选文件对照预览，编辑器保持原位。",
            )),
            json!({"type":"box","maxHeight":96,"id":format!("preview-list-{}",choices.stamp),"children":[
                {"type":"tree","id":"preview-choices","items":items,"selected":choices.selected.map(|i|format!("{}-{i}",choices.stamp))}]}),
        ];
        if n > crate::index::browse::PAGE {
            card.push(hint(l.text(
                "First 100 shown. Use Project symbols for more.",
                "仅列前 100 项，更多位置可在工程符号中查找。",
            )));
        }
        out.push(json!({"type":"box","style":"surface","gap":6,"children":card}));
    }
    let Some(view) = &app.preview else { return };
    let p = &view.hit.place;
    let l = app.lang;
    let width = if app.width == 0 { 640 } else { app.width };
    let sites = app.preview_sites();
    let controls_width = if sites.is_some() { 350 } else { 215 };
    let wide = width >= 420 && text_units(&p.name) * 11 + controls_width <= width;
    let title = json!({"type":"heading","id":"preview-symbol","text":p.name});
    let mut items = vec![];
    let mut controls = vec![];
    if wide {
        controls.push(title);
    } else {
        items.push(title);
    }
    let line = view.snippet.lines().nth(p.line.saturating_sub(view.start));
    let tip = format!(
        "{}:{}:{}\n{}",
        p.path,
        p.line,
        p.column,
        line.unwrap_or_default().trim()
    );
    let mut open = action("open", l.text("Open source", "打开源码"), "winc:open", &tip);
    open["compact"] = json!(width < 300 || wide && width < 560);
    let mut references = reference_button(app, true);
    if let Some((i, current)) = sites {
        let node = &app.graph.nodes[i];
        let n = node.sites.len();
        let next = current.map_or(0, |pos| pos + 1);
        let (label, dest) = if let Some(site) = node.sites.get(next) {
            let label = if n == 1 {
                l.text("Call site", "调用点").to_owned()
            } else {
                localized!(l, "Call {}/{}", "调用 {}/{}", next + 1, n)
            };
            (label, site)
        } else {
            (l.text("Definition", "回到定义").to_owned(), &node.hit.place)
        };
        let mut switch = action(
            &format!("preview-site-{}", app.preview_id),
            &label,
            "icons/next.svg",
            &format!(
                "{} · {}:{}:{}",
                node.hit.place.name, dest.path, dest.line, dest.column
            ),
        );
        switch["compact"] = json!(false);
        controls.push(switch);
        references["compact"] = json!(width < 480);
        references["subtle"] = json!(true);
        open["compact"] = json!(width < 580);
    }
    controls.extend([
        references,
        open,
        icon(
            "close",
            l.text("Hide preview", "收起预览"),
            "icons/close.svg",
        ),
    ]);
    if wide {
        items.push(strip(std::mem::take(&mut controls)));
    }
    let kind = if let Some((i, Some(at))) = sites {
        let n = app.graph.nodes[i].sites.len();
        localized!(l, "Call site {}/{}", "调用点 {}/{}", at + 1, n)
    } else {
        kind_label(l, view.kind).to_owned()
    };
    let mut meta = vec![json!({"text":kind,"fg":"ansi:cyan","bold":true})];
    let ty = app.reader.ty.as_ref();
    if let Some((name, target)) = ty {
        meta.push(json!({"text":"   /   ","dim":true}));
        let mut ty_span = json!({"text":name,"bold":true});
        if target.is_some() {
            ty_span["link"] = json!("preview-type");
        }
        meta.push(ty_span);
    }
    let file = fit(p.file(), (width / 8).saturating_sub(14).max(8));
    let location = format!("{file}  ·  L{}:{}", p.line, p.column);
    let joined = text_units(&kind)
        + ty.map_or(0, |(name, _)| text_units(name) + 6)
        + text_units(&location)
        + 8;
    if joined * 8 <= width {
        meta.push(json!({"text":format!("    {location}"),"dim":true}));
    }
    items.push(json!({"type":"text","id":if ty.is_some_and(|(_,t)| t.is_some()) {"preview-type"} else {"preview-meta"},"spans":meta}));
    if joined * 8 > width {
        items.push(hint(location));
    }
    if !wide {
        items.push(strip(controls));
    }
    if !view.snippet.is_empty() {
        items.push(json!({"type":"separator"}));
        let digits = (view.start + view.snippet.lines().count().saturating_sub(1))
            .to_string()
            .len()
            .max(2);
        let ty = ty.map(|(name, _)| name.as_str());
        let lines: Vec<Value> = view
            .snippet
            .lines()
            .enumerate()
            .map(|(i, line)| {
                let number = view.start + i;
                let target = number == p.line;
                let mut spans = vec![
                    json!({"text":format!("{number:>digits$}  "),"dim":!target,"bold":target}),
                ];
                let at = view.target_byte.filter(|_| target).and_then(|offset| {
                    let prefix = line.get(..offset)?;
                    Some(offset + 3 * prefix.matches('\t').count())
                });
                spans.extend(source_line::spans(
                    &line.replace('\t', "    "),
                    &p.name,
                    ty,
                    at,
                ));
                let row = json!({"type":"text","mono":true,"spans":spans});
                // Identical insets keep the gutter aligned even on the highlighted line.
                json!({"type":"box","style":"flush","selected":target,"children":[row]})
            })
            .collect();
        let mut source = json!({"type":"box","id":format!("preview-lines-{}",app.preview_id),"gap":0,"children":lines});
        if app.reader.visible() || app.panel == Panel::Graph {
            let header = if wide { 116 } else { 166 };
            let rows = (preview_limit(app).saturating_sub(header).div_ceil(24)).max(5);
            source["maxHeight"] = json!(rows * 24);
        }
        items.push(source);
    }
    items.push(hint(&view.info));
    let id = if app.panel == Panel::Graph || app.reader.visible() {
        "graph-peek"
    } else {
        "preview-card"
    };
    out.push(json!({"type":"box","id":id,"style":"card","gap":6,"children":items}));
}

fn preprocessor(app: &App, out: &mut Vec<Value>) {
    let lang = app.lang;
    if let Some(view) = &app.inspector {
        let mut items = vec![];
        if view.sites.len() > 1 {
            items.push(hint(lang.text(
                "Multiple definitions · Select one to inspect it.",
                "有多个宏定义，请选择对应文件查看。",
            )));
            for (i, p) in view
                .sites
                .iter()
                .enumerate()
                .skip(app.macro_page * 5)
                .take(5)
            {
                let path = app
                    .index
                    .root
                    .as_ref()
                    .and_then(|r| std::path::Path::new(&p.path).strip_prefix(r).ok())
                    .and_then(|p| p.to_str())
                    .unwrap_or(&p.path);
                items.push(row(vec![
                    tool(&format!("macroview-{}-{i}",app.inspector_epoch),lang.text("View","查看"), "winc:preview",path, !view.raw.is_empty()&&i==view.selected),
                    json!({"type":"link","id":format!("macrodef-{}-{i}",app.inspector_epoch),"text":format!("{path}:{}",p.line)})
                ]));
            }
            if view.sites.len() > 5 {
                items.push(row(vec![
                    icon(
                        "macro-prev",
                        lang.text("Previous", "上一页"),
                        "icons/prev.svg",
                    ),
                    hint(format!(
                        "{}/{}",
                        app.macro_page + 1,
                        view.sites.len().div_ceil(5)
                    )),
                    icon("macro-next", lang.text("Next", "下一页"), "icons/next.svg"),
                ]));
            }
        } else {
            let p = &view.sites[0];
            items.push(json!({"type":"link","id":format!("macrodef-{}-0",app.inspector_epoch),"text":format!("{}  ·  {}:{}",p.name,p.file(),p.line)}));
        }
        if !view.raw.is_empty() {
            items.push(json!({"type":"code","text":view.raw,"language":"c"}));
            if let Some(result) = &view.expanded {
                items.push(hint(lang.text("Expansion preview", "展开预览")));
                if result.is_empty() {
                    items.push(hint(lang.text("Empty replacement", "替换为空")));
                } else {
                    items.push(json!({"type":"code","text":result,"language":"c"}));
                }
            }
        }
        if view.partial {
            items.push(hint(lang.text("Incomplete preview. Check ambiguous names, recursion, size limits or a stale index.","预览不完整，请检查重名、递归、长度限制或索引是否过期。")));
        }
        out.push(json!({"type":"box","id":"macro","style":"flush","gap":4,"maxHeight":240,"children":items}));
    }
    let Some((id, _, _)) = app.inspected_at else {
        return;
    };
    let Some(d) = app.docs.get(&id).filter(|d| d.lang != "rust") else {
        return;
    };
    if app.tint && app.painted.is_none() {
        out.push(hint(lang.text(
            "Select Refresh graph to apply colors to the current document version.",
            "点击刷新图以更新当前版本的灰显。",
        )));
    }
    if !app.show_branches {
        return;
    }
    let Some(b) = &app.branches else {
        return;
    };
    let mut profiles:Vec<_>=["A","B","C"].iter().enumerate().map(|(i,n)|json!({"type":"button","id":(["profile-a","profile-b","profile-c"][i]),"text":if app.profiles.selected==i{format!("✓ {n}")}else{(*n).to_owned()},"subtle":app.profiles.selected!=i,"tooltip":format!("{}  {}",n,app.profiles.values[i]).chars().take(450).collect::<String>()})).collect();
    profiles.push(tool(
        "profile-link",
        lang.text("Apply to call graph", "联动调用图"),
        "icons/graph.svg",
        lang.text("Keep unknown branches visible.", "保留无法确定的分支。"),
        app.profiles.linked,
    ));
    out.push(strip(profiles));
    if !app.defines.is_empty() {
        out.push(hint(&app.defines));
    }
    if b.guards.is_empty() {
        out.push(hint(lang.text(
            "No conditional directives in this file.",
            "此文件无条件编译指令。",
        )));
        return;
    }
    if b.malformed {
        out.push(hint(lang.text(
            "Unbalanced directives · No lines dimmed",
            "条件指令不匹配，已停用灰显",
        )));
    }
    out.push(hint(lang.text(
        "✓ Active   − Inactive   ? Unknown · Set -UNAME to mark a symbol undefined.",
        "✓ 有效   − 无效   ? 未知 · 可用 -UNAME 明确未定义。",
    )));
    out.push(row(vec![
        icon(
            "branch-prev",
            lang.text("Previous condition", "上一条条件"),
            "icons/prev.svg",
        ),
        icon(
            "branch-next",
            lang.text("Next condition", "下一条条件"),
            "icons/next.svg",
        ),
        icon(
            "lines-prev",
            lang.text("Previous 12 lines", "上翻 12 行"),
            "icons/up.svg",
        ),
        icon(
            "lines-next",
            lang.text("Next 12 lines", "下翻 12 行"),
            "icons/down.svg",
        ),
    ]));
    let from = app.branch_line.saturating_sub(1);
    let mut items = Vec::new();
    for (i, state) in b.lines.iter().enumerate().skip(from).take(12) {
        use crate::preproc::State;
        let line = i + 1;
        let tag = match state {
            State::On => "✓",
            State::Off => "−",
            State::Unknown => "?",
        };
        let s = d.line(line);
        let mut short = s.chars().take(140).collect::<String>();
        if short.len() < s.len() {
            short.push('…');
        }
        items.push(row(vec![json!({"type":"link","text":format!("L{line}"),"id":format!("branchline-{}-{line}",app.inspector_epoch)}),
            json!({"type":"text","muted":*state==State::Off,"mono":true,"text":format!("{tag} {short}")})]));
    }
    out.push(json!({"type":"box","id":"branches-view","style":"flush","maxHeight":270,"gap":3,"children":items}));
}

fn report(app: &App) -> Vec<Value> {
    use crate::index::references::Access::*;
    let r = &app.research;
    let l = app.lang;
    let count = r.result.rows.len();
    let visible = r.visible();
    let mut out = vec![];
    let width = if app.width == 0 { 640 } else { app.width };
    let controls = if visible > 32 { 100 } else { 40 };
    let title = fit(&r.title, width.saturating_sub(controls).max(120) / 10);
    let mut buttons = vec![json!({"type":"heading","text":title})];
    if r.page > 0 {
        buttons.push(icon(
            "report-prev",
            l.text("Previous", "上一页"),
            "icons/prev.svg",
        ));
    }
    if (r.page + 1) * 32 < visible {
        buttons.push(icon(
            "report-next",
            l.text("Next", "下一页"),
            "icons/next.svg",
        ));
    }
    buttons.push(icon(
        "report-close",
        l.text("Close", "关闭"),
        "icons/close.svg",
    ));
    out.push(strip(buttons));
    if r.due.is_some() {
        out.push(hint(l.text("Searching…", "正在查找…")));
        return out;
    }
    let files = r.result.examined;
    if r.sites {
        let mut meta = vec![
            json!({"text":l.text("Call sites","调用明细"),"bold":true,"fg":"ansi:cyan"}),
            json!({"text":localized!(l,"    {count} sites · source order","    {count} 处 · 按源码顺序")}),
        ];
        if count > 32 {
            meta.push(
                json!({"text":format!("    {} / {}",r.page+1,count.div_ceil(32)),"dim":true}),
            );
        }
        out.push(json!({"type":"text","spans":meta}));
    } else if r.callbacks {
        out.push(hint(localized!(
            l,
            "{files} files · static callback candidates",
            "已检查 {files} 个文件 · 静态回调候选"
        )));
        out.push(hint(l.text(
            "Candidates are inferred from assignments, registrations and interface tables. Verify the runtime path.",
            "候选来自函数指针赋值、回调注册和接口表，请结合运行时路径确认。",
        )));
    } else if r.path {
        out.push(hint(localized!(
            l,
            "{files} functions · inferred static paths",
            "已检查 {files} 个函数 · 静态推测路径"
        )));
        if count == 0 {
            out.push(hint(l.text("No reachable match", "未找到可达结果")));
        }
    } else {
        let locations = if visible == count {
            count.to_string()
        } else {
            format!("{visible} / {count}")
        };
        let summary = match l {
            crate::locale::Lang::Zh => format!("{locations} 处位置   ·   已检查 {files} 个文件"),
            crate::locale::Lang::En => {
                let unit = if count == 1 { "location" } else { "locations" };
                let scope = if files == 1 { "file" } else { "files" };
                format!("{locations} {unit}   ·   {files} {scope} checked")
            }
        };
        let mut meta = vec![
            json!({"text":l.text("References", "变量读写"), "fg":"ansi:cyan","bold":true}),
            json!({"text":format!("    {summary}")}),
        ];
        if visible > 32 {
            meta.push(
                json!({"text":format!("    {} / {}",r.page+1,visible.div_ceil(32)),"dim":true}),
            );
        }
        out.push(json!({"type":"text","spans":meta}));
        let filters = [
            (RefFilter::All, "report-all", "All", "全部"),
            (RefFilter::Read, "report-read", "Read", "读取"),
            (RefFilter::Write, "report-write", "Write", "写入"),
            (RefFilter::Both, "report-both", "Read + write", "读写"),
            (
                RefFilter::Definition,
                "report-definition",
                "Definition",
                "定义",
            ),
            (RefFilter::Ambiguous, "report-candidate", "Check", "待确认"),
        ];
        let buttons: Vec<Value> = filters
            .iter()
            .map(|&(filter, id, en, zh)| {
                let n = r.count(filter);
                let active = r.filter == filter;
                let mark = if active { "✓ " } else { "" };
                json!({"type":"button","id":id,"text":format!("{mark}{} {n}",l.text(en, zh)),
                      "subtle":!active,"disabled":n == 0 && !active})
            })
            .collect();
        let cols = match app.width {
            1..=270 => 2,
            271..=465 => 3,
            _ => 6,
        };
        out.push(section(
            buttons.chunks(cols).map(|b| strip(b.to_vec())).collect(),
        ));
    }
    if r.result.partial && r.sites {
        out.push(hint(l.text("Some sites or source lines are unavailable. Refresh the local graph. Limit 1,024 sites.","部分位置或源码不可用，可刷新本地调用图。最多列出 1024 处。")));
    } else if r.result.partial {
        out.push(hint(l.text(
            "Partial results · check scope, index or result limit",
            "结果不完整，请检查范围、索引或数量上限",
        )));
    }
    let page = r
        .result
        .rows
        .iter()
        .enumerate()
        .filter(|(_, row)| r.shows(row.access))
        .skip(r.page * 32)
        .take(32);
    if r.path {
        let items: Vec<_> = page.map(|(i,row)| {
            let p = &row.place;
            let label = match row.access {
                Step(n) => n.to_string(),
                _ => l.text("Entry?", "可能入口").to_owned(),
            };
            let detail = row.site.as_ref().map_or_else(
                || p.detail(),
                |site| localized!(
                    l,
                    "{}  ·  call L{}:{}",
                    "{}  ·  调用 L{}:{}",
                    p.detail(),
                    site.line,
                    site.column
                ),
            );
            json!({"id":i.to_string(),"text":format!("{label}  ·  {}",p.name),"detail":detail,"tooltip":format!("{}:{}:{}",p.path,p.line,p.column)})
        }).collect();
        if !items.is_empty() {
            out.push(json!({"type":"tree","id":"report-tree","items":items}));
        }
    } else if visible == 0 {
        out.push(hint(if r.sites {
            l.text(
                "No direct call sites under the current filters.",
                "当前筛选下没有直接调用位置。",
            )
        } else {
            l.text("No locations in this category.", "该分类下没有位置。")
        }));
    } else {
        let mut groups = vec![];
        let mut current: Option<&str> = None;
        let mut items = vec![];
        for (i, row) in page {
            let p = &row.place;
            if current != Some(p.path.as_str()) {
                if !items.is_empty() {
                    groups.push(json!({"type":"box","style":"surface","gap":6,"children":items}));
                    items.clear();
                }
                current = Some(&p.path);
                let file = app
                    .index
                    .root
                    .as_ref()
                    .and_then(|root| std::path::Path::new(&p.path).strip_prefix(root).ok())
                    .and_then(|v| v.to_str())
                    .unwrap_or(&p.path);
                items.push(json!({"type":"text","spans":[{"text":file,"bold":true}]}));
                items.push(json!({"type":"separator"}));
            }
            let (label, color) = if r.callbacks {
                (l.text("Candidate", "推测候选"), "ansi:yellow")
            } else {
                match row.access {
                    Call => (l.text("Call", "调用"), "ansi:cyan"),
                    Macro => (l.text("Macro", "宏"), "ansi:magenta"),
                    Unresolved => (l.text("Check", "待确认"), "ansi:yellow"),
                    Definition => (l.text("Definition", "定义"), "ansi:cyan"),
                    Read => (l.text("Read", "读取"), "ansi:blue"),
                    Write => (l.text("Write", "写入"), "ansi:yellow"),
                    Both => (l.text("Read + write", "读写"), "ansi:magenta"),
                    _ => (l.text("Check", "待确认"), "ansi:red"),
                }
            };
            let mut meta = vec![json!({"text":label,"fg":color,"bold":true})];
            if r.sites {
                meta.push(json!({"text":format!("    {}",fit(&p.name,(width/8).saturating_sub(19).max(8))),"bold":true}));
            }
            let function = row.function.as_ref();
            if let Some(function) = function {
                meta.push(
                    json!({"text":format!("    {}()", function.name),"fg":"ansi:cyan","bold":true}),
                );
            }
            if let Some(site) = &row.site {
                meta.push(json!({"text":format!("    {} · L{}:{}", l.text("call site", "调用点"), site.line, site.column),"dim":true}));
            }
            if r.callbacks && !row.evidence.is_empty() {
                meta.push(json!({"text":format!("    {}", row.evidence),"dim":true}));
            }
            meta.push(json!({"text":format!("    L{}:{}",p.line,p.column),"dim":true}));
            let code = source_line::spans(&row.excerpt, &p.name, None, None);
            let mut children = vec![
                json!({"type":"text","spans":meta}),
                json!({"type":"text","mono":true,"spans":code}),
            ];
            if function.is_some() {
                children.push(json!({"type":"box","direction":"row","gap":4,"children":[
                    {"type":"button","id":format!("reference-function-{}-{i}", r.stamp),"text":l.text("Function graph", "函数调用图"),"subtle":true},
                    {"type":"button","id":format!("reference-entry-{}-{i}", r.stamp),"text":l.text("Entry chain", "入口链"),"subtle":true}
                ]}));
            }
            items.push(
                json!({"type":"box","id":format!("reference-{}-{i}", r.stamp),
                "click":true,"style":"flush","gap":2,"children":children}),
            );
        }
        groups.push(json!({"type":"box","style":"surface","gap":6,"children":items}));
        let height = if app.height == 0 { 720 } else { app.height };
        let reserve = if app.width < 466 { 210 } else { 150 };
        let key = format!("report-page-{}-{:?}-{}", r.stamp, r.filter, r.page);
        let list = json!({"type":"box","id":key,"maxHeight":height.saturating_sub(reserve).max(160),
            "gap":10,"children":groups});
        out.push(json!({"type":"box","id":"report-tree","children":[list]}));
    }
    if out.len() > 1 {
        let body = std::mem::take(&mut out);
        out.push(json!({
            "type":"box","id":"report-card","style":"card","gap":6,"children":body
        }));
    }
    out
}
