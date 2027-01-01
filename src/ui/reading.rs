//! Native panel surfaces for flow, saved sessions and local context.
use super::*;
use crate::index::references::Access;
fn title(text: &str, close: &str, app: &App) -> Value {
    row(vec![
        json!({"type":"heading","text":text}),
        icon(close, app.lang.text("Close", "关闭"), "icons/close.svg"),
    ])
}
fn switch(id: &str, label: &str, active: bool) -> Value {
    let mark = if active { "✓ " } else { "" };
    json!({"type":"button","id":id,"text":format!("{mark}{label}"),"subtle":!active})
}
pub(super) fn flow(app: &App, mut out: Vec<Value>) -> Vec<Value> {
    let r = &app.research;
    let l = app.lang;
    let width = panel_width(app);
    let mut head =
        vec![json!({"text":l.text("Data flow","变量数据流"),"bold":true,"fg":"ansi:cyan"})];
    head.push(
        json!({"text":localized!(l,"   {} files","   {} 个文件",r.result.examined),"dim":true}),
    );
    let mut controls = vec![json!({"type":"text","spans":head})];
    if r.previous.is_some() {
        controls.push(json!({"type":"button","id":"flow-back","text":l.text("Back","上一步"),"icon":"icons/back.svg","subtle":true}));
    }
    out.push(row(controls));
    if r.depth > 0 {
        let mut path: Vec<_> = std::iter::successors(Some(r), |prev| prev.previous.as_deref())
            .map(|item| fit(&item.title, 24))
            .collect();
        path.reverse();
        out.push(hint(format!("{} / 8   ·   {}", r.depth, path.join(" → "))));
    }
    let mut buttons = vec![];
    for (id, filter, name) in [
        ("report-all", RefFilter::All, l.text("All", "全部")),
        ("report-write", RefFilter::Write, l.text("Sources", "来源")),
        ("report-read", RefFilter::Read, l.text("Uses", "去向")),
        (
            "report-candidate",
            RefFilter::Ambiguous,
            l.text("Check", "待确认"),
        ),
    ] {
        let n = r.count(filter)
            + if matches!(filter, RefFilter::Write | RefFilter::Read) {
                r.count(RefFilter::Both)
            } else {
                0
            };
        buttons.push(switch(id, &format!("{name} {n}"), filter == r.filter));
    }
    toolbar(app, buttons, &mut out);
    out.push(hint(l.text(
        "Static dependencies · # = argument position. Check aliases at the source.",
        "静态依赖 · # 表示参数序号。指针别名需结合源码确认。",
    )));
    if r.result.partial {
        out.push(hint(l.text(
            "Partial results · check the index and file scope.",
            "结果不完整，请核对索引和文件范围。",
        )));
    }
    if r.depth >= 8 {
        out.push(hint(l.text(
            "Eight steps reached. Go back to explore another path.",
            "已追踪 8 步，请返回上一步查看其他路径。",
        )));
    }
    let mut rows = vec![];
    for (i, row) in r
        .result
        .rows
        .iter()
        .enumerate()
        .filter(|(_, x)| r.shows(x.access))
        .skip(r.page * 32)
        .take(32)
    {
        let Some(edge) = &row.flow else { continue };
        let (dir, color) = match row.access {
            Access::Write => (l.text("From", "来源"), "ansi:cyan"),
            Access::Read => (l.text("To", "去向"), "ansi:blue"),
            Access::Both => (l.text("Update", "更新"), "ansi:magenta"),
            _ => (l.text("Check", "待确认"), "ansi:yellow"),
        };
        let p = &row.place;
        let where_ = format!("{} · L{}:{}", p.file(), p.line, p.column);
        let mut children = vec![
            json!({"type":"text","spans":[{"text":format!("{dir}   "),"bold":true,"fg":color},{"text":edge.detail,"bold":true}]}),
            json!({"type":"text","mono":true,"spans":source_line::spans(&row.excerpt,&p.name,None,None)}),
            json!({"type":"text","spans":[{"text":where_,"link":format!("reference-{}-{i}",r.stamp)}],"tooltip":p.path}),
        ];
        if let Some((next, _)) = &edge.next
            && row.access != Access::Candidate
            && r.depth < 8
        {
            let name = fit(&next.name, (width / 8).saturating_sub(16).max(6));
            children.push(strip(vec![json!({"type":"button","id":format!("flow-next-{}-{i}",r.stamp),"icon":"icons/next.svg","text":localized!(l,"Trace {name}","追踪 {name}"),"subtle":true})]));
        }
        rows.push(json!({"type":"box","id":format!("reference-{}-{i}",r.stamp),"click":true,"style":"surface","children":children,"gap":5}));
    }
    if rows.is_empty() {
        out.push(hint(l.text(
            "No matching value transfers. Select a C/C++ variable or change the filter.",
            "未找到匹配的数据传递，请选择 C/C++ 变量或切换筛选。",
        )));
    } else {
        out.push(json!({"type":"box","id":"flow-results","children":[
            {"type":"box","id":format!("flow-list-{}-{:?}-{}",r.stamp,r.filter,r.page),"maxHeight":app.height.saturating_sub(260).max(235),"children":rows,"gap":8}
        ]}));
    }
    out
}
pub(super) fn scenes(app: &App, mut out: Vec<Value>) -> Vec<Value> {
    let l = app.lang;
    out.push(title(
        l.text("Reading sessions", "阅读现场"),
        "scene-close",
        app,
    ));
    out.push(strip(vec![json!({"type":"button","id":"scene-save","text":l.text("Save session","保存当前现场"),"icon":"icons/bookmark.svg","disabled":app.loading||app.graph.center.is_none()})]));
    out.push(hint(l.text(
        "Resume the graph, filters and macro profile. Bookmarks keep their latest notes.",
        "恢复调用图、筛选和宏配置。书签与备注保留最新修改。",
    )));
    if app.scenes.items.is_empty() {
        out.push(hint(l.text(
            "Select a function in Calls before saving a session.",
            "先在调用页选中函数，再保存阅读现场。",
        )));
    }
    for (i, s) in app.scenes.items.iter().enumerate() {
        let mut body = vec![
            json!({"type":"text","spans":[{"text":s.name,"bold":true}]}),
            json!({"type":"text","spans":[{"text":s.center.name,"bold":true,"fg":"ansi:cyan"},{"text":format!("   {}",s.center.detail()),"dim":true}]}),
        ];
        let state = if s.locked {
            l.text("Locked", "锁定")
        } else {
            l.text("Follow", "跟随")
        };
        let mode = if s.trace {
            l.text("Trace", "逐层追踪")
        } else if s.list {
            l.text("List", "列表")
        } else {
            l.text("Graph", "关系图")
        };
        let profile = ["A", "B", "C"][s.profile];
        let n = s
            .bookmarks
            .iter()
            .filter(|p| app.project.bookmarks.iter().any(|b| b.place.same(p)))
            .count();
        body.push(hint(localized!(
            l,
            "{mode} · {state} · {profile} · {n} bookmarks",
            "{mode} · {state} · {profile} · {n} 个书签"
        )));
        if n > 0 {
            let opened = app.scenes.details == Some(i);
            body.push(strip(vec![switch(
                &format!("scene-details-{i}"),
                l.text("Bookmarks", "关联书签"),
                opened,
            )]));
            if opened {
                let notes:Vec<_>=app.project.bookmarks.iter().enumerate()
                    .filter(|(_,b)|s.bookmarks.iter().any(|p|p.same(&b.place)))
                    .map(|(j,b)|json!({"type":"text","spans":[{"link":format!("bookmark-open-{j}"),"text":format!("{} · {}  {}", b.place.file(), b.place.line, if b.note.is_empty(){&b.place.name}else{&b.note})}]})).collect();
                body.push(json!({"type":"box","id":format!("scene-notes-{i}"),"maxHeight":170,"children":notes}));
            }
        }
        if app.scenes.replacing == Some(i) {
            body.push(hint(localized!(
                l,
                "Resuming restores the saved flags in {profile}.",
                "恢复将用保存的宏替换配置 {profile}。"
            )));
            body.push(strip(vec![json!({"type":"button","id":"scene-cancel","text":l.text("Cancel","取消")}),
                json!({"type":"button","id":format!("scene-confirm-{i}"),"text":l.text("Restore flags","确认恢复宏")})]));
        } else if app.scenes.removing == Some(i) {
            body.push(hint(l.text(
                "Remove this session? Bookmarks are kept.",
                "移除此现场？不会删除书签。",
            )));
            body.push(strip(vec![json!({"type":"button","id":"scene-cancel","text":l.text("Cancel","取消")}),
                json!({"type":"button","id":format!("scene-delete-{i}"),"text":l.text("Remove","确认移除"),"subtle":true})]));
        } else {
            body.push(strip(vec![json!({"type":"button","id":format!("scene-resume-{i}"),"text":l.text("Resume","继续阅读"),"icon":"icons/restore.svg"}),
                icon(&format!("scene-remove-{i}"),l.text("Remove session","移除现场"),"winc:delete")]));
        }
        out.push(json!({"type":"box","style":"surface","gap":6,"children":body}));
    }
    out
}
pub(super) fn context(app: &App, mut out: Vec<Value>) -> Vec<Value> {
    let l = app.lang;
    let c = &app.context;
    out.push(title(
        l.text("AI context", "AI 上下文"),
        "context-close",
        app,
    ));
    if let Some(p) = &app.graph.center {
        out.push(json!({"type":"text","spans":[{"text":p.name,"bold":true,"fg":"ansi:cyan"},{"text":format!("   {}",p.detail()),"dim":true}]}));
    } else {
        out.push(hint(l.text("Select a function first.", "请先选择函数。")));
        return out;
    }
    out.push(hint(l.text(
        "Includes the center function. Choose more from the expanded graph.",
        "已包含中心函数，可从当前展开的调用图补充源码。",
    )));
    let labels = [
        l.text("Callers", "上游"),
        l.text("Callees", "下游"),
        l.text("Types", "类型"),
        l.text("Globals", "全局变量"),
        l.text("Macros", "宏配置"),
        l.text("File notes", "同文件备注"),
    ];
    let buttons = labels
        .iter()
        .enumerate()
        .map(|(i, name)| switch(&format!("context-option-{i}"), name, c.include[i]))
        .collect();
    toolbar(app, buttons, &mut out);
    out.push(json!({"type":"input","id":"context-prompt","placeholder":l.text("Question (optional)","想请 AI 分析什么？（可选）"),"value":c.prompt}));
    let depth = localized!(l, "Depth · {}", "层数 · {}", c.depth);
    let button = if c.busy {
        json!({"type":"button","id":"context-cancel","text":l.text("Cancel","取消")})
    } else {
        json!({"type":"button","id":"context-build","text":if c.count>0{l.text("Refresh","重新生成")}else{l.text("Preview","生成预览")},"primary":c.count==0})
    };
    out.push(strip(vec![
        json!({"type":"button","id":"context-depth","text":depth,"subtle":true}),
        button,
    ]));
    if c.busy {
        out.push(hint(l.text("Collecting source…", "正在整理源码…")));
    } else if c.count > 0 {
        let changed = app.epoch != c.epoch || app.graph.center != c.center;
        let stats = localized!(
            l,
            "{} snippets · {} chars",
            "{} 段 · {} 字符",
            c.count,
            c.text.chars().count()
        );
        out.push(hint(stats));
        if c.skipped > 0 {
            out.push(hint(localized!(
                l,
                "{} omitted or shortened · check preview",
                "{} 项省略或截短，请核对预览",
                c.skipped
            )));
        }
        if changed {
            out.push(hint(l.text(
                "Graph changed, refresh first.",
                "调用图已变化，请重新生成。",
            )));
        }
        let label = if c.copied == Some(true) {
            l.text("✓ Copied", "✓ 已复制")
        } else {
            l.text("Copy for AI", "复制给 AI")
        };
        out.push(strip(vec![json!({"type":"button","id":format!("context-copy-{}",c.stamp),"primary":true,"disabled":changed,"text":label})]));
        if c.copied == Some(false) {
            out.push(hint(l.text(
                "Clipboard unavailable. Retry or select text below.",
                "剪贴板不可用，可重试或选中下方文本复制。",
            )));
        }
        let preview: Vec<_> = c
            .text
            .split_inclusive('\n')
            .collect::<Vec<_>>()
            .chunks(48)
            .map(|v| json!({"type":"text","text":v.concat(),"mono":true}))
            .collect();
        out.push(json!({"type":"box","id":format!("context-text-{}",c.stamp),"style":"surface","gap":0,"maxHeight":app.height.saturating_sub(455).max(200),"children":preview}));
    } else if c.skipped > 0 {
        out.push(hint(l.text(
            "Source unavailable or moved. Refresh the graph.",
            "未能读取中心函数或定义已移动，请刷新调用图。",
        )));
    }
    out.push(hint(l.text(
        "Local only · Review sensitive code before sharing. Limit 24 KiB.",
        "仅本地整理，分享前请检查敏感内容。上限 24 KiB。",
    )));
    out
}
