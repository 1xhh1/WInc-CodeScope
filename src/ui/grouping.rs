use super::*;

pub(super) fn options(app: &App, out: &mut Vec<Value>) {
    let l = app.lang;
    let f = &app.options;
    let mut controls = vec![];
    for (mode, cmd) in [
        (GroupBy::None, "none"),
        (GroupBy::Directory, "dir"),
        (GroupBy::File, "file"),
        (GroupBy::Prefix, "prefix"),
    ] {
        let label = mode.label(l);
        let selected = f.group_by == mode;
        let text = if selected {
            format!("✓ {label}")
        } else {
            label.to_owned()
        };
        controls.push(json!({"type":"button","id":format!("graph-group-{cmd}"),"text":text,"subtle":!selected,
            "tooltip":l.text("Group direct neighbours. Keep branches and call sites.","按直连函数分组，保留已有的分支和调用点。")}));
    }
    toolbar(app, controls, out);
    if f.group_by == GroupBy::Prefix {
        out.push(json!({"type":"input","id":"graph-prefixes","value":f.prefixes,
            "placeholder":l.text("Prefixes · Can_, CanIf_, Os_","前缀 · Can_, CanIf_, Os_"),
            "keys":["enter"],"tooltip":l.text("Comma-separated, longest prefix first. Leave blank to split at the first underscore.","用逗号分隔，优先匹配最长前缀。留空按首个下划线分组。按回车生效。")}));
    }
}

pub(super) fn status(app: &App, out: &mut Vec<Value>) {
    let l = app.lang;
    let label = app.options.group_by.label(l);
    let title = localized!(l, "By {label}", "按{label}分组");
    let button = |open: bool| {
        json!({"type":"button","subtle":true,"id":if open {"groups-open"}else{"groups-close"},
        "text":if open {l.text("Open","展开")}else{l.text("Fold","收起")},
        "tooltip":if open {l.text("Open all groups","展开所有分组，保留调用层级")}else{l.text("Fold all groups","收起所有分组，保留调用层级")}})
    };
    // A native text cell reserves a minimum width. A shortcut sized to its
    // label keeps the close control on the same row in a narrow dock.
    let status = if panel_width(app) < 300 {
        json!({"type":"button","id":"group-options","text":title,"subtle":true,
               "icon":"icons/filter-on.svg","tooltip":l.text("Change grouping","更改分组方式")})
    } else {
        json!({"type":"text","spans":[{"text":title,"bold":true,"fg":"ansi:cyan"}]})
    };
    out.push(strip(vec![
        status,
        button(true),
        button(false),
        icon(
            if app.options.visible {
                "groups-exit"
            } else {
                "graph-group-none"
            },
            l.text("Leave grouping", "退出分组"),
            "icons/close.svg",
        ),
    ]));
}

pub(super) fn list(app: &App, dir: Direction, items: &mut Vec<Value>) {
    let data = app.grouped(dir);
    let range = branch_group(app, dir, data.rows.len(), items);
    for i in range.clone() {
        if i == range.start || matches!(data.rows[i], GroupRow::Header(_)) {
            let n = data.location(i);
            let g = &data.groups[n];
            let name = fit(&g.name, (panel_width(app).saturating_sub(104) / 9).max(8));
            let marker = if g.open { "▾" } else { "▸" };
            items.push(json!({"type":"button","id":data.id(app,dir,n),
                "text":format!("{marker}  {name}   ·   {}",g.count),"tooltip":data.tip(app,n),"subtle":!g.open}));
        }
        if let GroupRow::Node(n) = data.rows[i] {
            branches(app, &[n], items);
        }
    }
}
